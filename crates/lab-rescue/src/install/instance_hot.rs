// SPDX-License-Identifier: AGPL-3.0-only

//! Opt-in add/remove of a single ungrouped emulator. The installer owns the same
//! config_replace, stage, swap, backup, and current marker as ordinary instance edits.
//! GuardInstance makes older Labs reject the whole journal. A recovered operation can
//! check an answered apply or return an unsent/refused one; it can never send it. An apply
//! whose reply was lost is looked up by its ids. Once the owner it went to is gone ([`Under`])
//! nothing can take it any more: a later owner's selection and the file must name the same
//! version. With no Runtime a recorded success stays, and so does a removal that was sent and not
//! refused, since its Runtime may have dropped the application's pause already, and a change another
//! Runtime ran on since; any other goes back to the file from before. A configuration that is neither
//! version is another change's: it stays, and the operation ends superseded.

use super::config_swap::{self, ADDED_INPUT, REMOVED_INPUT};
use super::host::Host;
use super::instance_binding::{Proof, SettledBy};
use super::instance_change::{self, HOT_ONLY};
use super::journal::{self, Journal, Operation, StepKind, StepState};
use super::lock::WriterLock;
use super::manifest::{self, Half};
use super::plan::{self, Loaded};
use super::state::{self, CurrentState, OperationKind, Paths};
use super::update::SwapIntent;
use super::{Answer, Face, external_runner, files, instance_add, instance_remove, launch};
use crate::cli_line;
use crate::codes::{ArgumentProblem, InstallCaveat, InstallLocation, InstallRefusal};
use crate::watchdog::observe::Starts;
use actingcommand_contract::outcome::{
    Category, CauseRelation, Detail, IoOp, Outcome, OutcomeEnvelope,
};
use actingcommand_contract::{
    CorrelationId, FactScalar, INSTANCE_ADDED_PAUSE_REASON, InstanceChange, InstanceChangeKind,
    RequestId, SchedulingPauseReason, SchedulingResumeSelfCheck, TerminalEvent,
    validate_instance_alias,
};
use actingcommand_lab_ops::core_reads::Params;
use actingcommand_lab_ops::diagnose::same_directory;
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_runtime_client::InstallInstanceWrite;
use actingcommand_watchdog::install_state::owes_only_its_end;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const GUARD: usize = 1;
const STAGE: usize = 2;
const SWAP: usize = 3;
const APPLY: usize = 4;
const BEFORE: &str = "hot_before";
const CONFIG: &str = "actingd.config.json";
/// What the answer of an operation that ended without its change, its own owner gone, says of the
/// pause nobody could hand back or compare.
const WITHOUT_CHANGE_NOTE: &str = "the configuration from before the operation is in place. The Runtime \
                                   it was asked of is gone, and with it the proof of what that one did to \
                                   the application's pause: look at the application and its pause once a \
                                   Runtime runs; next.resume ends a pause this operation left";
/// What the answer of a removal nobody answered, kept with no Runtime running, says of itself.
const KEPT_NOTE: &str = "no Runtime ran to say whether the removal took effect, and the one it was \
                         asked of may have dropped the application's pause already, which no file brings \
                         back: the configuration without the application stays, which the next start reads";
/// What the answer of a sent removal another change overtook says beside
/// [`SettledBy::SUPERSEDED_NOTE`].
const PAUSE_NOTE: &str = "The Runtime the removal was asked of may have dropped the application's pause \
                          already, which no file brings back: where that file names the application, look at \
                          its pause before it runs";

/// Who answers for an unfinished operation now. A state root has one owner at a time, so another
/// epoch, or none, proves the owner the requests went to gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Under {
    Original,
    Later,
    /// No Runtime runs, which the writer lock held keeps so for the watchdog's start.
    Stopped,
}

/// Which version of the configuration a file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Version {
    Before,
    Candidate,
    /// Neither: another change's.
    Theirs,
}

pub(crate) fn requested(params: Params<'_>) -> Result<bool, Outcome> {
    match params.get(HOT_ONLY) {
        None => Ok(false),
        Some(Value::Bool(yes)) => Ok(*yes),
        Some(_) => Err(cli_line::usage_invalid(
            Some("--hot-only"),
            ArgumentProblem::WrongType,
        )),
    }
}

pub(crate) fn guarded(log: &Journal) -> bool {
    log.steps
        .iter()
        .any(|step| step.kind == StepKind::GuardInstance)
        || [ADDED_INPUT, REMOVED_INPUT].iter().any(|key| {
            log.inputs.get(*key).is_some_and(|record| {
                record.get(HOT_ONLY).is_some() || record.get(BEFORE).is_some()
            })
        })
}

pub(crate) enum Edit<'a> {
    Add(&'a instance_add::Asked),
    Remove(&'a instance_remove::Asked),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Owner {
    pub epoch: String,
    pub pid: u32,
    pub started: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pause {
    pub reason: SchedulingPauseReason,
    pub revision: u64,
    pub deadline: Option<u64>,
    pub released: bool,
}

#[derive(Serialize)]
pub(crate) struct Member {
    pub id: String,
    pub pause: Option<Pause>,
}

pub(crate) struct View {
    pub owner: Owner,
    pub instances: BTreeMap<String, Member>,
    pub global: Option<Pause>,
    pub pause_rows: Option<BTreeSet<String>>,
    pub selection: String,
    pub selected_at: u64,
    pub version: u64,
    pub overrides_at: Option<u64>,
    pub instructions: Vec<Value>,
}

/// The peer comparison deliberately excludes dynamic lease/queue counts. No
/// unrelated application needs to drain or wait for this transaction.
impl View {
    fn peers(&self, alias: &str) -> Result<String, Outcome> {
        let others = self
            .instances
            .iter()
            .filter(|(name, _)| name.as_str() != alias)
            .collect::<Vec<_>>();
        digest(&(&self.global, others))
    }

    /// The host drops precisely the removed instance's settings. Hash every
    /// field of the retained rows, including their original bases and stamps.
    fn after_removal(&self, id: &str) -> Result<Option<String>, Outcome> {
        let mut kept = Vec::new();
        let mut seen = BTreeSet::new();
        for row in &self.instructions {
            let key = row
                .get(actingcommand_runtime_config::OVERRIDE_CONFIG_KEY)
                .ok_or_else(changed)?;
            let FactScalar::String(key) =
                serde_json::from_value(key.clone()).map_err(|error| files::json_failure(&error))?
            else {
                return Err(changed());
            };
            let (_, target) = actingcommand_runtime_config::find_row(&key).ok_or_else(changed)?;
            if target != Some(id) {
                kept.push(row);
            }
            if !seen.insert(key) {
                return Err(changed());
            }
        }
        if kept.len() == self.instructions.len() {
            return Ok(None);
        }
        if self.overrides_at.is_none() {
            return Err(changed());
        }
        digest(&kept).map(Some)
    }
}

fn digest(value: &impl Serialize) -> Result<String, Outcome> {
    let bytes = serde_json::to_vec(value).map_err(|error| files::json_failure(&error))?;
    Ok(files::sha256_bytes(&bytes))
}

fn changed() -> Outcome {
    super::refusal(
        InstallLocation::ConfigReplace,
        InstallRefusal::ConfigBaseChanged,
    )
}

fn unresolved() -> Outcome {
    super::refusal(
        InstallLocation::ConfigReplace,
        InstallRefusal::OperationUnfinished,
    )
}

fn observe(
    host: &dyn Host,
    paths: &Paths,
    loaded: &Loaded,
    command: InstallLocation,
) -> Result<View, Outcome> {
    let manifest = manifest::read_manifest(&paths.root.join(Half::Runtime.dir()))?;
    if manifest
        .speaks()
        .and_then(|ranges| ranges.get("runtime-client").copied())
        .is_none_or(|[_, max]| max < instance_change::APPLY_REVISION)
    {
        return Err(super::refusal(command, InstallRefusal::InterfaceEdge).count(1_u32));
    }
    if loaded
        .state
        .live
        .as_ref()
        .is_none_or(|build| build.commit != manifest.commit_sha)
    {
        return Err(changed());
    }
    let view = host.runtime().hot_view(&paths.root, &loaded.state_root)?;
    let expected = format!("{}\\runtime\\{}", paths.plain, super::programs::DAEMON);
    let images = host.processes_under(&paths.root).map_err(|cause| {
        super::refusal(command, InstallRefusal::ProcessesUnreadable)
            .joined(CauseRelation::CausedBy, cause)
    })?;
    if !images
        .iter()
        .any(|image| image.pid == view.owner.pid && image.path.eq_ignore_ascii_case(&expected))
        || view.owner.epoch.is_empty()
        || view.owner.pid == 0
        || view.owner.started == 0
        || view.selected_at == 0
        || view.overrides_at == Some(0)
    {
        return Err(changed());
    }
    Ok(view)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Guard {
    owner: Owner,
    peers: String,
    pause: Option<Pause>,
    selected_at: u64,
    version: u64,
    overrides_at: Option<u64>,
    instructions: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after_removal: Option<String>,
    state_root: String,
    alias: String,
    id: String,
    remove: bool,
    original: String,
    candidate: String,
}

impl Guard {
    fn command(&self) -> InstallLocation {
        if self.remove {
            instance_remove::REMOVE
        } else {
            instance_add::ADD
        }
    }

    fn input(&self) -> &'static str {
        if self.remove {
            REMOVED_INPUT
        } else {
            ADDED_INPUT
        }
    }

    fn kind(&self) -> InstanceChangeKind {
        if self.remove {
            InstanceChangeKind::Remove
        } else {
            InstanceChangeKind::Add
        }
    }

    fn check(&self, view: &View, applied: bool, own_pause: Option<u64>) -> Result<(), Outcome> {
        if self.peers != view.peers(&self.alias)? {
            return Err(changed());
        }
        self.check_own(view, applied, own_pause)
    }

    /// The same but for the other applications: their pauses are other people's to change.
    fn check_own(&self, view: &View, applied: bool, own_pause: Option<u64>) -> Result<(), Outcome> {
        let instructions = digest(&view.instructions)?;
        let same_settings = match (&self.after_removal, self.remove && applied) {
            (Some(retained), true) => {
                instructions == *retained
                    && matches!(
                        (self.overrides_at, view.overrides_at),
                        (Some(before), Some(after)) if after > before
                    )
            }
            _ => instructions == self.instructions && self.overrides_at == view.overrides_at,
        };
        if self.owner != view.owner || !same_settings {
            return Err(changed());
        }
        let target = view.instances.get(&self.alias);
        if applied {
            let yes = if self.remove {
                target.is_none()
                    && view
                        .pause_rows
                        .as_ref()
                        .is_some_and(|rows| !rows.contains(&self.alias))
            } else {
                target.is_some_and(|member| {
                    member.id == self.id
                        && member.pause.as_ref().is_some_and(|pause| {
                            pause.reason.as_str() == INSTANCE_ADDED_PAUSE_REASON
                                && pause.released
                                && pause.deadline.is_none()
                        })
                }) && view
                    .pause_rows
                    .as_ref()
                    .is_some_and(|rows| rows.contains(&self.alias))
            };
            if !yes || view.selection != self.candidate || view.selected_at <= self.selected_at {
                return Err(
                    super::refusal(self.command(), InstallRefusal::PostCheckFailed)
                        .alias(self.alias.clone())
                        .count(1_u32),
                );
            }
        } else {
            if view.selection != self.original
                || view.selected_at != self.selected_at
                || view.version != self.version
                || target.map(|row| row.id.as_str()) != self.remove.then_some(&self.id[..])
            {
                return Err(changed());
            }
            let expected = match own_pause {
                Some(revision) => Some(Pause {
                    reason: instance_remove::pause_reason()?,
                    revision,
                    deadline: None,
                    released: true,
                }),
                None => None,
            };
            let actual = target.and_then(|member| member.pause.as_ref());
            if actual != expected.as_ref().or(self.pause.as_ref())
                || (actual.is_some()
                    && view
                        .pause_rows
                        .as_ref()
                        .is_none_or(|rows| !rows.contains(&self.alias)))
            {
                return Err(super::refusal(self.command(), InstallRefusal::HoldNotOwned)
                    .alias(self.alias.clone()));
            }
        }
        Ok(())
    }
}

fn require_file(path: &Path, expected: &str) -> Result<(), Outcome> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| files::os_failure(path, &error, IoOp::Read))?;
    if !metadata.is_file() {
        return Err(changed().path(path));
    }
    let (sha, _) =
        files::sha256_file(path).map_err(|error| files::os_failure(path, &error, IoOp::Read))?;
    if sha != expected {
        return Err(changed().path(path));
    }
    Ok(())
}

fn absent(path: &Path) -> Result<bool, Outcome> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(files::os_failure(path, &error, IoOp::Read)),
    }
}

/// Workflow #453 P3 fix round 1: the end of a command refused with `refusal` before anything was opened:
/// the refusal alone, or, when the recognition package the command took by itself is its cause, with
/// what `said` says of that package (`instance_add::DEFAULT_PACKAGE`). Words only, no `next`: whether to
/// restart the Runtime after all is for whoever asked for `--hot-only` to decide.
fn refused_saying(refusal: Outcome, said: Option<Value>) -> Result<Answer, Outcome> {
    match said {
        Some(said) => Answer::new(refusal).with(instance_add::DEFAULT_PACKAGE, said),
        None => Err(refusal),
    }
}

/// The first load only supplies the wait. Re-read the installation under its
/// writer, then hold the same lock through check-config, dry run and delivery.
pub(crate) fn change(
    host: &dyn Host,
    paths: &Paths,
    first: &Loaded,
    state_root: &Path,
    initiator: Initiator,
    edit: Edit<'_>,
) -> Result<Answer, Outcome> {
    let (command, alias, remove) = match edit {
        Edit::Add(asked) => {
            if !matches!(asked.device, instance_add::DeviceAsked::Emulator(_)) {
                return Err(
                    super::refusal(instance_add::ADD, InstallRefusal::InstanceInvalid)
                        .alias(asked.alias.clone()),
                );
            }
            (instance_add::ADD, &asked.alias, false)
        }
        Edit::Remove(asked) => (instance_remove::REMOVE, &asked.alias, true),
    };
    let _writer = WriterLock::take(paths, first.settings.lock_wait_ms, command)?;
    journal::refuse_unfinished(command, paths)?;
    let loaded = plan::load(paths, command)?;
    if loaded.config_sha256 != first.config_sha256
        || !same_directory(state_root, &loaded.state_root)
    {
        return Err(changed());
    }
    let view = observe(host, paths, &loaded, command)?;
    if view.selection != loaded.config_sha256 {
        return Err(changed());
    }
    let invalid = || super::refusal(command, InstallRefusal::InstanceInvalid).alias(alias.clone());
    let entries = loaded
        .config
        .get("instances")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if entries.len() != view.instances.len()
        || entries.iter().any(|entry| {
            let member = entry["alias"]
                .as_str()
                .and_then(|name| view.instances.get(name));
            member.is_none_or(|member| entry["instance_id"].as_str() != Some(member.id.as_str()))
        })
    {
        return Err(changed());
    }
    let previous = view.instances.get(alias);
    let pause = previous.and_then(|member| member.pause.clone());
    if pause
        .as_ref()
        .is_some_and(|pause| !pause.released || pause.deadline.is_some())
    {
        return Err(invalid());
    }
    // Workflow #453 P3: what the answer of an instance added notes (`instance_add::Added::notes`).
    let mut notes = Vec::new();
    // Fix round 1: and the packages the command took by itself, of which a refusal below may be.
    let mut packages: Option<instance_add::DefaultPackages> = None;
    let (mut record, bytes, id) = match edit {
        Edit::Add(asked) => {
            let composed = instance_add::compose_starting_paused(host, paths, &loaded, asked)?;
            notes = composed.added.notes();
            packages = composed.added.default_packages.clone();
            (
                composed.added.value(),
                composed.bytes,
                composed.added.instance_id,
            )
        }
        Edit::Remove(asked) => {
            let entry = entries
                .iter()
                .find(|entry| entry["alias"].as_str() == Some(alias.as_str()))
                .ok_or_else(invalid)?;
            if !instance_add::emulator_entry(entry)
                || !entry[actingcommand_runtime_config::DEVICE_GROUP].is_null()
                || (entry["instance_index"].as_u64().is_none()
                    && entry["instance_name"].as_str().is_none_or(str::is_empty))
                || !external_runner::attached_to(&loaded.config, alias).is_empty()
            {
                return Err(invalid());
            }
            let composed = instance_remove::compose(paths, &loaded, asked)?;
            (
                composed.removed.value(),
                composed.bytes,
                composed.removed.instance_id,
            )
        }
    };
    let after_removal = if remove {
        view.after_removal(&id)?
    } else {
        None
    };
    let part = instance_add::stage(host, paths, &bytes)?;
    let sha = files::sha256_bytes(&bytes);
    let checked = config_swap::candidate(
        host,
        paths,
        &loaded,
        command,
        &paths.root.join(&part),
        Some(&sha),
        None,
    );
    let candidate = match checked {
        Ok(candidate) => candidate,
        Err(refusal) => {
            let said = packages
                .as_ref()
                .and_then(|packages| packages.refused_by_check(alias, &refusal));
            return refused_saying(refusal, said);
        }
    };
    let guard = Guard {
        peers: view.peers(alias)?,
        pause,
        owner: view.owner,
        selected_at: view.selected_at,
        version: view.version,
        overrides_at: view.overrides_at,
        instructions: digest(&view.instructions)?,
        after_removal,
        state_root: files::plain(&loaded.state_root),
        alias: alias.clone(),
        id,
        remove,
        original: loaded.config_sha256.clone(),
        candidate: format!("sha256:{sha}"),
    };
    let dry = match instance_change::dry_run(
        host,
        &loaded,
        &candidate,
        &part,
        &record,
        guard.kind(),
        command,
    )? {
        instance_change::DryRun::Applies(change) => change,
        instance_change::DryRun::Restart(refused) => {
            let said = packages
                .as_ref()
                .and_then(|packages| packages.first_in_use(&refused, true));
            let refusal = super::refusal(command, InstallRefusal::ConfigRefusedByTarget)
                .joined(CauseRelation::CausedBy, refused);
            return refused_saying(refusal, said);
        }
    };
    guard.check(&observe(host, paths, &loaded, command)?, false, None)?;
    config_swap::base_unchanged(paths, &candidate, command)?;
    require_file(&paths.root.join(&part), &sha)?;
    record[HOT_ONLY] = Value::Bool(true);
    record[BEFORE] = json!(guard);
    let staged = config_swap::Staged {
        part,
        input: Some(guard.input()),
        added: record,
        bindings: None,
        apply: true,
    };
    let operation = config_swap::open(
        host,
        paths,
        &loaded,
        &candidate,
        None,
        Some(initiator),
        Some(&staged),
    )?;
    let mut answer = transact(operation, &loaded, &guard, Under::Original, Action::Submit)?;
    let mut steps = vec![
        crate::rescue::step(
            "check_config",
            &super::done(InstallLocation::CheckConfig),
            json!({"file":files::plain(&candidate.path), "sha256":sha}),
        ),
        crate::rescue::step("dry_run", &super::done(command), json!(dry)),
    ];
    if let Some(pause) = answer.members.get("pause") {
        let done = super::done(command);
        let outcome = if pause["reply"].get("paused").is_some() {
            &done
        } else {
            &answer.outcome
        };
        steps.push(crate::rescue::step("pause", outcome, pause.clone()));
    }
    if let Some(apply) = answer.members.get("apply") {
        steps.push(crate::rescue::step("apply", &answer.outcome, apply.clone()));
    }
    if answer.members.contains_key("added") {
        answer.outcome = plan::with_notes(answer.outcome, &notes);
    }
    answer
        .members
        .insert("steps".to_owned(), Value::Array(steps));
    Ok(answer)
}

/// Successful holds and hand-backs carry the revision answered by their own
/// connection. An apply needs a command terminal in addition to its typed result.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub(crate) enum Reply {
    Paused {
        revision: u64,
    },
    Returned {
        revision: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        selfcheck: Option<SchedulingResumeSelfCheck>,
    },
    Applied {
        terminal: TerminalEvent,
        change: Box<InstanceChange>,
    },
    Denied {
        terminal: Option<TerminalEvent>,
        cause: OutcomeEnvelope,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    request_id: RequestId,
    correlation_id: CorrelationId,
    reply: Option<Reply>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pause: Option<Attempt>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    apply: Option<Attempt>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    hand_back: Option<Attempt>,
    returning: bool,
    first_error: Option<OutcomeEnvelope>,
    /// The terminal the ledger holds of an apply whose reply never came.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ledger: Option<Proof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settled_by: Option<SettledBy>,
    /// Why a later owner's ledger could not be read for that terminal: what that owner uses and the
    /// file decide without it. Or, with no Runtime, why nothing says whether another ran since: then
    /// none counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lookup_failed: Option<OutcomeEnvelope>,
    /// Of a removal that goes back: a start on the file without the application took the state root and
    /// was not ready, so it may have dropped the application's pause.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pause_at_risk: bool,
}

impl Progress {
    fn load(operation: &Operation<'_>) -> Result<Self, Outcome> {
        let step = operation
            .journal()
            .steps
            .first()
            .filter(|step| step.kind == StepKind::GuardInstance)
            .ok_or_else(unresolved)?;
        if step.state != StepState::Planned && step.evidence.is_none() {
            return Err(unresolved());
        }
        Ok(step
            .evidence
            .as_ref()
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|error| files::json_failure(&error))?
            .unwrap_or_default())
    }

    fn save(&self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        operation.progress(
            GUARD,
            serde_json::to_value(self).map_err(|error| files::json_failure(&error))?,
        )
    }

    fn own(&self) -> Result<Option<u64>, Outcome> {
        match self.pause.as_ref().map(|pause| &pause.reply) {
            None | Some(Some(Reply::Denied { .. })) => Ok(None),
            Some(Some(Reply::Paused { revision })) if *revision > 0 => Ok(Some(*revision)),
            _ => Err(unresolved()),
        }
    }

    fn attempt(&mut self, write: InstallInstanceWrite<'_>) -> &mut Option<Attempt> {
        match write {
            InstallInstanceWrite::Pause { .. } => &mut self.pause,
            InstallInstanceWrite::Apply { .. } => &mut self.apply,
            InstallInstanceWrite::Return { .. } => &mut self.hand_back,
        }
    }

    fn send(
        &mut self,
        operation: &mut Operation<'_>,
        loaded: &Loaded,
        owner: &Owner,
        write: InstallInstanceWrite<'_>,
    ) -> Result<(), Outcome> {
        if self.attempt(write).is_some() {
            return Err(unresolved());
        }
        let runtime = operation.host().runtime();
        let reply = runtime.hot_write(
            &loaded.state_root,
            owner,
            write,
            &mut |request_id, correlation_id| {
                if self.attempt(write).is_some() {
                    return Err(unresolved());
                }
                *self.attempt(write) = Some(Attempt {
                    request_id,
                    correlation_id,
                    reply: None,
                });
                // The step and ids become visible together, immediately before
                // the only frame. A connection failure never crosses this line.
                let start = match write {
                    InstallInstanceWrite::Pause { .. } => Some(GUARD),
                    InstallInstanceWrite::Apply { .. } => Some(APPLY),
                    InstallInstanceWrite::Return { .. } => None,
                };
                let saved = serde_json::to_value(&*self)
                    .map_err(|error| files::json_failure(&error))
                    .and_then(|evidence| operation.record_instance_request(GUARD, start, evidence));
                if saved.is_err() {
                    *self.attempt(write) = None;
                }
                saved
            },
        )?;
        self.attempt(write).as_mut().ok_or_else(unresolved)?.reply = Some(reply);
        self.save(operation)
    }

    fn error(&self) -> Option<Outcome> {
        self.first_error.clone().map(OutcomeEnvelope::into_outcome)
    }

    /// Whether the success of the apply is recorded: in its reply, or in the ledger once the reply
    /// was lost.
    fn succeeded(&self) -> bool {
        self.apply
            .as_ref()
            .is_some_and(|sent| match (&sent.reply, &self.ledger) {
                (Some(reply), _) => matches!(reply, Reply::Applied { .. }),
                (None, Some(proof)) => proof.rejected.is_none(),
                (None, None) => false,
            })
    }

    /// Whether a pause this operation asked for may still hold its target: one it was not refused
    /// and has no answer of its hand-back.
    fn may_hold(&self) -> bool {
        let refused = matches!(
            &self.pause,
            Some(Attempt {
                reply: Some(Reply::Denied { .. }),
                ..
            })
        );
        self.pause.is_some() && !refused && !self.returned()
    }

    /// Whether the hand-back of the operation's own pause was answered.
    fn returned(&self) -> bool {
        matches!(
            &self.hand_back,
            Some(Attempt {
                reply: Some(Reply::Returned { .. }),
                ..
            })
        )
    }

    fn return_failure(&self) -> Option<String> {
        match self.hand_back.as_ref()?.reply.as_ref()? {
            Reply::Returned {
                selfcheck: Some(check),
                ..
            } => instance_change::failure_of(check),
            _ => None,
        }
    }

    fn interrupted(&self, operation: &Operation<'_>, cause: Outcome) -> Answer {
        let mut outcome = operation
            .interrupted(unresolved())
            .joined(CauseRelation::Related, cause.clone());
        if let Some(first) = self.error()
            && first != cause
        {
            outcome = outcome.joined(CauseRelation::Related, first);
        }
        if let Some(Reply::Denied { cause: refusal, .. }) =
            self.apply.as_ref().and_then(|sent| sent.reply.as_ref())
            && refusal.outcome() != &cause
        {
            outcome = outcome.joined(CauseRelation::Related, refusal.clone().into_outcome());
        }
        self.pending(operation.id(), outcome)
    }

    fn pending(&self, id: &str, outcome: Outcome) -> Answer {
        let mut answer = self.answer(id, outcome);
        answer
            .members
            .insert("next".to_owned(), json!({"resume":["op","resume",id]}));
        answer
    }

    fn answer(&self, id: &str, outcome: Outcome) -> Answer {
        let mut answer = Answer::new(outcome);
        answer.members.insert("operation_id".to_owned(), json!(id));
        answer
            .members
            .insert(HOT_ONLY.to_owned(), Value::Bool(true));
        answer
            .members
            .insert("runtime_restarted".to_owned(), Value::Bool(false));
        for (name, sent) in [
            ("pause", &self.pause),
            ("apply", &self.apply),
            ("hand_back", &self.hand_back),
        ] {
            if let Some(attempt) = sent {
                answer.members.insert(name.to_owned(), json!(attempt));
            }
        }
        if let Some(settled_by) = self.settled_by {
            answer
                .members
                .insert(SettledBy::MEMBER.to_owned(), json!(settled_by));
        }
        if let Some(failed) = &self.lookup_failed {
            answer
                .members
                .insert(SettledBy::LOOKUP_FAILED.to_owned(), json!(failed));
        }
        answer
    }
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

pub(crate) fn recover(original: Operation<'_>, undo: Option<Face>) -> Result<Answer, Outcome> {
    let command = if undo.is_some() {
        InstallLocation::Undo
    } else {
        InstallLocation::Resume
    };
    let paths = original.paths();
    let invalid = || journal::state_invalid(command, paths.journal(original.id()), None);
    let prior = Progress::load(&original).map_err(|_| invalid())?;
    let lock = || {
        let first = plan::load(paths, command)?;
        let lock = WriterLock::take(paths, first.settings.lock_wait_ms, command)?;
        Ok((lock, plan::load(paths, command)?))
    };
    let (_lock, loaded) = match lock() {
        Ok(locked) => locked,
        Err(cause) => return Ok(prior.interrupted(&original, cause)),
    };
    let operation = Operation::load(original.host(), paths, original.id(), command)?;
    let log = operation.journal();
    let input = log
        .steps
        .first()
        .and_then(|step| step.intent["input"].as_str())
        .ok_or_else(invalid)?;
    let record = log.inputs.get(input).ok_or_else(invalid)?;
    let guard: Guard = serde_json::from_value(record[BEFORE].clone()).map_err(|_| invalid())?;
    if input != guard.input()
        || record[BEFORE] != json!(guard)
        || record[HOT_ONLY] != true
        || log.kind != OperationKind::ConfigReplace
        || log.root != paths.plain
        || log.initiator.is_none()
        || log.rollback.is_some()
        || log.s0.is_some()
        || !log.inputs["hold"].is_null()
        || record["alias"] != guard.alias
        || record["instance_id"] != guard.id
        || validate_instance_alias(&guard.alias).is_err()
        || log.inputs["config_sha256"] != guard.candidate
        || log.inputs["replaced_sha256"] != guard.original
        || log.steps.len() != APPLY
        || log
            .steps
            .iter()
            .zip([
                StepKind::GuardInstance,
                StepKind::StageFile,
                StepKind::SwapFile,
                StepKind::ApplyChange,
            ])
            .enumerate()
            .any(|(index, (step, kind))| step.n != index + 1 || step.kind != kind)
        || log.steps[APPLY - 1].intent["swap"] != SWAP
        || log.steps[APPLY - 1].intent["alias"] != guard.alias
        || log.steps[APPLY - 1].intent["instance_id"] != guard.id
        || log.steps[APPLY - 1].intent["config_sha256"] != guard.candidate
        || log.steps[APPLY - 1].intent["replaced_sha256"] != guard.original
        || log.steps[APPLY - 1]
            .intent
            .get("remove")
            .is_some_and(|remove| remove != true)
        || log.steps[APPLY - 1].intent.get("remove").is_some() != guard.remove
        || log.steps[APPLY - 1].intent.get("bindings_swap").is_some()
    {
        return Err(invalid());
    }
    if operation.ended() && undo.is_some() {
        // Whoever confirmed the change: its reply, the ledger or a later owner.
        let applied = log.steps[APPLY - 1]
            .evidence
            .as_ref()
            .is_some_and(|evidence| evidence["verified"] == true);
        if !applied {
            return Err(super::unusable("--operation"));
        }
        return Err(super::refusal(command, InstallRefusal::ChangeApplied)
            .install_operation_id(operation.id())
            .alias(guard.alias));
    }
    match state::read_current(paths) {
        CurrentState::Unfinished(current)
            if current.operation_id == operation.id()
                && current.kind == log.kind
                && current.started_at_unix_ms == operation.ms() => {}
        CurrentState::Unreadable(cause) => return Ok(prior.interrupted(&operation, cause)),
        _ => return Err(super::unusable("--operation")),
    }
    let action = match (undo, log.undo.is_some()) {
        (Some(face), _) => Action::Undo(face),
        (None, true) => Action::ResumeUndo(Face::of(log)),
        (None, false) => Action::Resume,
    };
    let under = match launch::answering_epoch(operation.host(), paths, &loaded.state_root, command)
    {
        Ok(Some(epoch)) if epoch == guard.owner.epoch => Under::Original,
        Ok(Some(_)) => Under::Later,
        Ok(None) => Under::Stopped,
        Err(cause) => return Ok(prior.interrupted(&operation, cause)),
    };
    transact(operation, &loaded, &guard, under, action)
}

struct Transaction<'a> {
    guard: &'a Guard,
    loaded: &'a Loaded,
    under: Under,
    swap: SwapIntent,
    progress: Progress,
}

impl Transaction<'_> {
    fn check(
        &self,
        operation: &Operation<'_>,
        applied: bool,
        own: Option<u64>,
    ) -> Result<(), Outcome> {
        let view = observe(
            operation.host(),
            operation.paths(),
            self.loaded,
            self.guard.command(),
        )?;
        self.guard.check(&view, applied, own)
    }

    /// The same of the way back, but for the other applications: their pauses are other people's to
    /// change, and none of them keeps a file from going back.
    fn check_back(&self, operation: &Operation<'_>, own: Option<u64>) -> Result<(), Outcome> {
        let view = observe(
            operation.host(),
            operation.paths(),
            self.loaded,
            self.guard.command(),
        )?;
        self.guard.check_own(&view, false, own)
    }

    fn check_backup(&self, paths: &Paths) -> Result<(), Outcome> {
        let backup = self.swap.old.as_ref().ok_or_else(changed)?;
        require_file(
            &paths.step(backup),
            self.swap.old_sha256.as_deref().ok_or_else(changed)?,
        )
    }

    fn installed(&self, paths: &Paths) -> Result<(), Outcome> {
        self.check_backup(paths)?;
        require_file(&paths.config(), &self.swap.sha256)?;
        if !absent(&paths.step(&self.swap.part))? {
            return Err(changed());
        }
        Ok(())
    }

    fn submit(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let guard = self.guard;
        let paths = operation.paths().clone();
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        let part = paths.step(&self.swap.part);
        let backup = paths.step(self.swap.old.as_deref().ok_or_else(changed)?);
        require_file(&part, &self.swap.sha256)?;
        require_file(&paths.config(), original)?;
        self.check(operation, false, None)?;
        if guard.remove && guard.pause.is_none() {
            self.progress.send(
                operation,
                self.loaded,
                &guard.owner,
                InstallInstanceWrite::Pause {
                    alias: &guard.alias,
                    drain_ms: self.loaded.settings.stop_drain_timeout_ms,
                },
            )?;
            if self.progress.own()?.is_none() {
                return Ok(());
            }
        }
        let own = self.progress.own()?;
        self.check(operation, false, own)?;
        operation.done(GUARD, Some(json!(self.progress)))?;
        operation.start(STAGE)?;
        require_file(&part, &self.swap.sha256)?;
        operation.done(STAGE, None)?;
        self.check(operation, false, own)?;
        operation.start(SWAP)?;
        // Keep the old bytes in the normal .prev file, then replace in one
        // rename: a crash never needs an unguarded start to get a readable root.
        require_file(&paths.config(), original)?;
        let bytes = files::read_all(&paths.config())?;
        if files::sha256_bytes(&bytes) != original || !files::create_new(&backup, &bytes)? {
            return Err(changed().path(&backup));
        }
        operation.host().between_renames(operation.id(), SWAP)?;
        self.check(operation, false, own)?;
        self.check_backup(&paths)?;
        require_file(&part, &self.swap.sha256)?;
        require_file(&paths.config(), original)?;
        files::rename(&part, &paths.config())?;
        self.installed(&paths)?;
        operation.done(SWAP, None)?;
        self.check(operation, false, own)?;
        self.installed(&paths)?;
        self.progress.send(
            operation,
            self.loaded,
            &guard.owner,
            InstallInstanceWrite::Apply {
                config_sha256: &guard.candidate,
            },
        )
    }

    fn applied(
        &self,
        operation: &Operation<'_>,
        change: &InstanceChange,
        terminal: TerminalEvent,
        peers: bool,
    ) -> Result<String, Outcome> {
        let guard = self.guard;
        let id = serde_json::to_value(change.instance_id)
            .map_err(|error| files::json_failure(&error))?;
        if change.dry_run
            || !change.is_well_formed()
            || change.kind != guard.kind()
            || change.config_sha256 != guard.candidate
            || change.instance_alias.as_deref() != Some(guard.alias.as_str())
            || id.as_str() != Some(guard.id.as_str())
            || !change.paused_tasks.is_empty()
            || change.device.is_some()
            || terminal.sequence == 0
        {
            return Err(unresolved());
        }
        self.adopted(operation, peers)
    }

    /// The change as the guard compares it with what the original owner uses, whether its reply
    /// came or the ledger holds its terminal, the other applications (`peers`) as they were too or
    /// not asked about; the digest an ended operation has to give again.
    fn adopted(&self, operation: &Operation<'_>, peers: bool) -> Result<String, Outcome> {
        let guard = self.guard;
        if self.progress.returning
            || self.progress.hand_back.is_some()
            || operation.journal().undo.is_some()
            || operation.journal().steps[SWAP - 1].state != StepState::Done
        {
            return Err(unresolved());
        }
        let view = observe(
            operation.host(),
            operation.paths(),
            self.loaded,
            guard.command(),
        )?;
        if peers {
            guard.check(&view, true, None)?;
        } else {
            guard.check_own(&view, true, None)?;
        }
        self.installed(operation.paths())?;
        digest(&(
            view.selected_at,
            view.version,
            view.overrides_at,
            view.instances.get(&guard.alias),
        ))
    }

    /// A recorded success compared with what the original owner uses: its reply, or the ledger's
    /// terminal.
    fn compared(&self, operation: &Operation<'_>, peers: bool) -> Result<String, Outcome> {
        match self
            .progress
            .apply
            .as_ref()
            .and_then(|sent| sent.reply.as_ref())
        {
            Some(Reply::Applied { change, terminal }) => {
                self.applied(operation, change, *terminal, peers)
            }
            _ => self.adopted(operation, peers),
        }
    }

    /// How a recorded success ends while the owner it came from answers. Run again, it no longer
    /// waits for the other applications to be as they were when the apply was sent: a pause of theirs
    /// changed since is no part of this change, and would keep it unfinished for good.
    fn in_effect(&mut self, operation: &Operation<'_>, action: Action) -> Result<End, Outcome> {
        let cause = match self.compared(operation, true) {
            Ok(post) => return Ok(End::Applied(Some(post))),
            Err(cause) => cause,
        };
        if !matches!(action, Action::Resume) || self.compared(operation, false).is_err() {
            return Err(cause);
        }
        self.progress.settled_by = Some(SettledBy::Answered);
        Ok(End::Applied(None))
    }

    /// Only a provably unsent request or a Denied receipt can come here. A
    /// return that started but lost its receipt is never sent a second time.
    fn restore(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let paths = operation.paths().clone();
        let part = paths.step(&self.swap.part);
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        let state = operation.journal().steps[SWAP - 1].state;
        let returned = match &self.progress.hand_back {
            None => false,
            Some(Attempt {
                reply: Some(Reply::Returned { .. }),
                ..
            }) => true,
            Some(_) => return Err(unresolved()),
        };
        let own = if returned { None } else { self.progress.own()? };
        self.check_back(operation, own)?;
        if config_swap::file_is(&paths.config(), Some(&self.swap.sha256)) {
            if returned || !matches!(state, StepState::Started | StepState::Done) {
                return Err(changed());
            }
            self.check_backup(&paths)?;
            if !self.progress.returning {
                self.installed(&paths)?;
                self.progress.returning = true;
                self.progress.save(operation)?;
            }
            if !absent(&part)? {
                require_file(&part, &self.swap.sha256)?;
            }
            self.check_back(operation, own)?;
            self.check_backup(&paths)?;
            require_file(&paths.config(), &self.swap.sha256)?;
            config_swap::put_back(operation, SWAP)?;
        } else if state == StepState::Done && !self.progress.returning {
            return Err(changed());
        }
        require_file(&paths.config(), original)?;
        require_file(&part, &self.swap.sha256)?;
        if matches!(state, StepState::Started | StepState::Done) {
            operation.undone(SWAP, Some(config_swap::put_back_record(false)))?;
            operation.host().after_undone(operation.id(), SWAP)?;
        }
        if let Some(revision) = own {
            self.check_back(operation, own)?;
            require_file(&paths.config(), original)?;
            self.progress.send(
                operation,
                self.loaded,
                &self.guard.owner,
                InstallInstanceWrite::Return {
                    alias: &self.guard.alias,
                    revision,
                },
            )?;
            match self
                .progress
                .hand_back
                .as_ref()
                .and_then(|call| call.reply.as_ref())
            {
                Some(Reply::Returned { .. }) => {}
                Some(Reply::Denied { cause, .. }) => return Err(cause.clone().into_outcome()),
                _ => return Err(unresolved()),
            }
        }
        self.check_back(operation, None)?;
        require_file(&paths.config(), original)
    }

    /// Keeps the terminal the ledger holds of an apply whose reply never came. None yet says
    /// nothing while the owner it was sent to answers: it can still be taken.
    fn look_up(&mut self, operation: &mut Operation<'_>) -> Result<(), Outcome> {
        let Some(Attempt {
            request_id,
            correlation_id,
            reply: None,
        }) = &self.progress.apply
        else {
            return Ok(());
        };
        if self.progress.ledger.is_some() {
            return Ok(());
        }
        let found = operation.host().runtime().hot_terminal(
            &self.loaded.state_root,
            *request_id,
            *correlation_id,
        )?;
        if let Some(found) = found {
            self.progress.ledger = Some(Proof::from_ledger(found));
            self.progress.save(operation)?;
        }
        Ok(())
    }

    /// The apply's refusal: in its reply, or in the ledger once the reply was lost.
    fn apply_refused(&self) -> Option<Outcome> {
        let reply = self.progress.apply.as_ref()?.reply.as_ref();
        let cause = match (reply, &self.progress.ledger) {
            (
                Some(Reply::Denied {
                    terminal: Some(terminal),
                    cause,
                }),
                _,
            ) if terminal.sequence != 0 => cause,
            (None, Some(proof)) => proof.rejected.as_ref()?,
            _ => return None,
        };
        Some(
            super::refusal(self.guard.command(), InstallRefusal::ConfigRefusedByTarget)
                .joined(CauseRelation::CausedBy, cause.clone().into_outcome()),
        )
    }

    fn pause_refused(&self) -> Option<Outcome> {
        match self.progress.pause.as_ref()?.reply.as_ref()? {
            Reply::Denied { cause, .. } => Some(
                super::refusal(self.guard.command(), InstallRefusal::RuntimeStopFailed)
                    .joined(CauseRelation::CausedBy, cause.clone().into_outcome()),
            ),
            _ => None,
        }
    }

    /// How an operation ends whose file from before is in place, once its own owner is gone.
    fn end_without_change(&self, operation: &Operation<'_>) -> End {
        if operation.journal().undo.is_some() {
            return End::Undone;
        }
        let refusal = self.apply_refused().or_else(|| self.pause_refused());
        End::Refused(refusal.unwrap_or_else(|| {
            let why = if self.under == Under::Stopped {
                super::refusal(self.guard.command(), InstallRefusal::RuntimeNotRunning)
                    .path(&self.loaded.state_root)
            } else {
                // A Runtime answers, and what it uses is the file from before.
                super::refusal(self.guard.command(), InstallRefusal::PostCheckFailed).count(1_u32)
            };
            why.alias(self.guard.alias.clone())
        }))
    }

    /// Which version the configuration in place is. One that cannot be read is no version.
    fn in_place(&self, paths: &Paths) -> Result<Version, Outcome> {
        let config = paths.config();
        let (sha, _) = files::sha256_file(&config)
            .map_err(|error| files::os_failure(&config, &error, IoOp::Read))?;
        Ok(if sha == self.swap.sha256 {
            Version::Candidate
        } else if self.swap.old_sha256.as_deref() == Some(sha.as_str()) {
            Version::Before
        } else {
            Version::Theirs
        })
    }

    /// Whether a later owner uses the candidate, when its selection, its registration of the
    /// target and the file say the same; `None` for another change's file that it uses. The stamps,
    /// the pauses and the other applications are its own: a person may have changed them since.
    fn in_use(&self, operation: &Operation<'_>) -> Result<Option<bool>, Outcome> {
        let guard = self.guard;
        let paths = operation.paths();
        let view = observe(operation.host(), paths, self.loaded, guard.command())?;
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        let applied = view.selection == guard.candidate;
        if !applied && view.selection != guard.original {
            let theirs = view.selection.strip_prefix("sha256:").ok_or_else(changed)?;
            require_file(&paths.config(), theirs)?;
            return Ok(None);
        }
        let file = if applied {
            self.swap.sha256.as_str()
        } else {
            original
        };
        require_file(&paths.config(), file)?;
        let target = view.instances.get(&guard.alias).map(|row| row.id.as_str());
        if target != (applied != guard.remove).then_some(guard.id.as_str()) {
            return Err(changed());
        }
        Ok(Some(applied))
    }

    /// What became of the starts made on the file in place since the Runtime the operation asked. What
    /// cannot be read says nothing of one: the failure is noted.
    fn starts_since(&mut self, operation: &Operation<'_>) -> Starts {
        let starts = launch::starts_since(
            operation.host(),
            operation.paths(),
            &self.loaded.state_root,
            &self.guard.owner.epoch,
        );
        self.progress.lookup_failed = starts
            .as_ref()
            .err()
            .map(|cause| cause.envelope(Detail::Codes));
        starts.unwrap_or(Starts::None)
    }

    /// No Runtime runs, so nothing can take the apply any more. A recorded success stays with its
    /// file. So does a removal once it was sent and not refused: a Runtime that takes an application
    /// out drops its pause, and the file from before would bring it back without one. And so does a
    /// change another Runtime ran on since, sent or not and whatever was answered: it may have been in
    /// effect for days. A start on it that failed before it was ready keeps nothing: the file may be
    /// why. But it may have dropped the pause of an application a removal took out of that file, before
    /// it failed: a removal that goes back after one says so. A file of neither version is another
    /// change's, and so is the one from before beside a change that stays. Anything else goes back; a
    /// return that began goes on.
    fn settle_stopped(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
    ) -> Result<End, Outcome> {
        let stays = if self.progress.succeeded() {
            Some(SettledBy::Answered)
        } else if self.guard.remove
            && self.progress.apply.is_some()
            && self.apply_refused().is_none()
        {
            Some(SettledBy::Kept)
        } else {
            None
        };
        match self.in_place(operation.paths())? {
            Version::Theirs => self.end_superseded(operation),
            Version::Before if stays.is_some() && !self.progress.returning => {
                self.end_superseded(operation)
            }
            Version::Before => self.give_back(operation, action),
            Version::Candidate => {
                if let Some(by) = stays {
                    return self.keep(operation, action, by);
                }
                let starts = self.starts_since(operation);
                if starts == Starts::Ready {
                    return self.keep(operation, action, SettledBy::LaterStart);
                }
                if self.guard.remove && starts == Starts::Unready && !self.progress.pause_at_risk {
                    // Recorded at once: a return cut off half way goes on without the file to ask of.
                    self.progress.pause_at_risk = true;
                    self.progress.save(operation)?;
                }
                self.give_back(operation, action)
            }
        }
    }

    /// The change stays, as `by` says it: its file is in place. What takes it back is the other change,
    /// never the file from before: an undo asked for now is refused, and the record of one that began
    /// before a Runtime used the file goes.
    fn keep(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
        by: SettledBy,
    ) -> Result<End, Outcome> {
        if matches!(action, Action::Undo(_)) {
            return Err(
                super::refusal(InstallLocation::Undo, InstallRefusal::ChangeApplied)
                    .alias(self.guard.alias.clone()),
            );
        }
        if operation.journal().undo.is_some() {
            operation.withdraw_undo()?;
        }
        if operation.journal().steps[SWAP - 1].state != StepState::Done {
            operation.done(SWAP, None)?;
        }
        self.progress.returning = false;
        self.progress.settled_by = Some(by);
        Ok(End::Applied(None))
    }

    /// Another change's configuration is in place, and nothing of this operation is on its way: that
    /// one stays, whoever put it there, and nothing is moved. An undo that began undid nothing.
    fn end_superseded(&mut self, operation: &mut Operation<'_>) -> Result<End, Outcome> {
        if operation.journal().undo.is_some() {
            operation.withdraw_undo()?;
        }
        self.progress.settled_by = Some(SettledBy::Superseded);
        let refusal = super::refusal(self.guard.command(), InstallRefusal::ConfigBaseChanged)
            .path(operation.paths().config())
            .alias(self.guard.alias.clone());
        Ok(End::Refused(refusal))
    }

    /// Nothing says whether the apply was taken, and no Runtime ran on its file since. The
    /// file from before goes back, never "applied" by its presence alone. The pause is left to whoever
    /// looks at the application: no Runtime is there to take it back from.
    fn give_back(&mut self, operation: &mut Operation<'_>, action: Action) -> Result<End, Outcome> {
        if let Some(face) = action.undo() {
            operation.begin_undo(face.initiator())?;
        }
        let paths = operation.paths().clone();
        let state = operation.journal().steps[SWAP - 1].state;
        let began = matches!(state, StepState::Started | StepState::Done);
        if config_swap::file_is(&paths.config(), Some(&self.swap.sha256)) {
            if !began {
                return Err(changed());
            }
            self.check_backup(&paths)?;
            if !self.progress.returning {
                // Recorded before the first rename: from here on no start takes the candidate.
                self.progress.returning = true;
                self.progress.save(operation)?;
            }
            config_swap::put_back(operation, SWAP)?;
        }
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        require_file(&paths.config(), original)?;
        if began {
            operation.undone(SWAP, Some(config_swap::put_back_record(false)))?;
            operation.host().after_undone(operation.id(), SWAP)?;
        }
        self.progress.settled_by = Some(SettledBy::Returned);
        Ok(self.end_without_change(operation))
    }

    /// Another owner answers, so nothing can take the apply any more. Its terminal is looked up
    /// and kept, and a ledger that cannot be read is noted: the operation ends only where what this
    /// owner uses and the file agree, and as they say, since a start takes the file whatever the
    /// apply was answered. Nothing is moved or sent.
    fn settle_later(
        &mut self,
        operation: &mut Operation<'_>,
        action: Action,
    ) -> Result<End, Outcome> {
        let found = self.look_up(operation);
        self.progress.lookup_failed = found.err().map(|cause| cause.envelope(Detail::Codes));
        if self.progress.lookup_failed.is_some() {
            self.progress.save(operation)?;
        }
        let Some(applied) = self.in_use(operation)? else {
            return self.end_superseded(operation);
        };
        if applied {
            return self.keep(operation, action, SettledBy::InUse);
        }
        if let Some(face) = action.undo() {
            operation.begin_undo(face.initiator())?;
        }
        let state = operation.journal().steps[SWAP - 1].state;
        if matches!(state, StepState::Started | StepState::Done) {
            operation.undone(SWAP, Some(config_swap::put_back_record(false)))?;
            operation.host().after_undone(operation.id(), SWAP)?;
        }
        self.progress.settled_by = Some(SettledBy::InUse);
        Ok(self.end_without_change(operation))
    }

    /// Whether the change of an operation that ended is in effect, compared again with the owner
    /// it was asked of.
    fn confirmed(&self, operation: &Operation<'_>, evidence: &Value) -> Result<bool, Outcome> {
        let own = self.progress.own()?;
        if self.progress.hand_back.is_some() && !self.progress.returned() {
            return Err(unresolved());
        }
        if self.progress.succeeded() {
            if evidence["post"] != self.compared(operation, true)? {
                return Err(changed());
            }
            return Ok(true);
        }
        if (self.progress.apply.is_some() && self.apply_refused().is_none())
            || (own.is_some() && self.progress.hand_back.is_none())
        {
            return Err(unresolved());
        }
        self.check_back(operation, None)?;
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        require_file(&operation.paths().config(), original)?;
        Ok(false)
    }

    /// The same of one that did not end by its own owner's checks, or whose own owner is gone. The end
    /// recorded stands: what is left is whether the file, and what the owner that answers uses, still
    /// are what it ended with.
    fn still(&self, operation: &Operation<'_>, evidence: &Value) -> Result<bool, Outcome> {
        let applied = evidence["verified"] == true;
        if self.under != Under::Stopped {
            if self.in_use(operation)? != Some(applied) {
                return Err(changed());
            }
            return Ok(applied);
        }
        let original = self.swap.old_sha256.as_deref().ok_or_else(changed)?;
        let file = if applied {
            self.swap.sha256.as_str()
        } else {
            original
        };
        require_file(&operation.paths().config(), file)?;
        Ok(applied)
    }

    fn run(&mut self, operation: &mut Operation<'_>, action: Action) -> Result<End, Outcome> {
        if matches!(action, Action::Submit) {
            self.submit(operation)?;
        }
        match self.under {
            Under::Original => {}
            Under::Later => return self.settle_later(operation, action),
            Under::Stopped => return self.settle_stopped(operation, action),
        }
        self.progress.own()?;
        self.look_up(operation)?;
        if self.progress.succeeded() {
            return self.in_effect(operation, action);
        }
        let unsent = self.progress.apply.is_none()
            && self.progress.ledger.is_none()
            && operation.journal().steps[APPLY - 1].state == StepState::Planned;
        let refusal = if unsent {
            self.pause_refused()
        } else {
            Some(self.apply_refused().ok_or_else(unresolved)?)
        };
        if let Some(face) = action.undo() {
            operation.begin_undo(face.initiator())?;
        }
        self.restore(operation)?;
        if operation.journal().undo.is_some() {
            return Ok(End::Undone);
        }
        Ok(End::Refused(refusal.unwrap_or_else(|| {
            super::refusal(self.guard.command(), InstallRefusal::GuardFailed)
        })))
    }
}

/// A command of this module again, its restriction kept.
fn hot_again(mut command: Value) -> Value {
    if let Value::Array(words) = &mut command {
        words.push(json!("--hot-only"));
    }
    command
}

enum End {
    /// With the digest of what the original owner uses; a later owner has none to compare.
    Applied(Option<String>),
    Refused(Outcome),
    Undone,
}

fn transact(
    mut operation: Operation<'_>,
    loaded: &Loaded,
    guard: &Guard,
    under: Under,
    action: Action,
) -> Result<Answer, Outcome> {
    let log = operation.journal();
    let id = operation.id().to_owned();
    let progress = Progress::load(&operation).map_err(|cause| operation.interrupted(cause))?;
    let swap: SwapIntent = operation.intent(SWAP)?;
    if swap.dst != CONFIG
        || swap.old != Some(format!("{CONFIG}.prev-{}", operation.ms()))
        || swap.old_sha256.as_deref().is_none_or(|old| {
            !files::is_sha256_hex(old) || guard.original != format!("sha256:{old}")
        })
        || !files::is_sha256_hex(&swap.sha256)
        || guard.candidate != format!("sha256:{}", swap.sha256)
        || guard.original == guard.candidate
        || !files::is_plain_relative(&swap.part)
        || swap
            .part
            .strip_prefix("actingd.config.json.new-")
            .and_then(|name| name.strip_suffix(".part"))
            .is_none_or(|ms| ms.parse::<u64>().is_err())
        || log.steps[STAGE - 1].target != swap.part
        || log.steps[SWAP - 1].target != CONFIG
        || guard.state_root != files::plain(&loaded.state_root)
        || log.previous.live.as_ref() != loaded.state.live.as_ref().map(|build| &build.commit)
    {
        return Ok(progress.interrupted(&operation, changed()));
    }
    let mut record = log.inputs[guard.input()].clone();
    record.as_object_mut().ok_or_else(changed)?.remove(BEFORE);
    let backup = files::plain(
        &operation
            .paths()
            .root
            .join(format!("{CONFIG}.prev-{}", operation.ms())),
    );
    let mut work = Transaction {
        guard,
        loaded,
        under,
        swap,
        progress,
    };
    let running = under != Under::Stopped;
    let complete = |progress: &Progress,
                    outcome: Outcome,
                    applied: bool|
     -> Result<Answer, Outcome> {
        // Another change's file may hold this one as well: neither yes nor no is said of it.
        let superseded = progress.settled_by == Some(SettledBy::Superseded);
        let mut answer = progress
            .answer(&id, outcome)
            .with("applied", (!superseded).then_some(applied))?;
        if let Some(cause) = progress.return_failure() {
            answer = answer
                .with("failed_checks", json!([instance_change::SELF_CHECK]))?
                .with(
                    "selfchecks_failed",
                    json!([{"alias":guard.alias,"cause":cause}]),
                )?;
        }
        if progress.apply.is_none() {
            answer = answer.with("not_submitted", true)?;
        }
        if applied {
            answer = answer
                .with("runtime_running", running)?
                .with("backup", &backup)?
                .with(if guard.remove { "removed" } else { "added" }, &record)?;
            if !running && progress.settled_by.is_some() {
                instance_change::next_form(&mut answer.members, "up", json!(["up"]));
            }
            answer = match progress.settled_by {
                Some(SettledBy::Kept) => answer.with("note", KEPT_NOTE)?,
                Some(SettledBy::LaterStart) => answer.with("note", SettledBy::LATER_START_NOTE)?,
                _ => answer,
            };
        } else if progress.settled_by.is_some() {
            // The command again only after a refusal: an undo asked for it back, and of a change
            // another overtook a person compares first.
            if !superseded && answer.outcome.category() > Category::Info {
                let (name, words) = if guard.remove {
                    instance_change::remove_again(&guard.alias)
                } else {
                    instance_change::added_again(&record)
                };
                instance_change::next_form(&mut answer.members, name, hot_again(words));
            }
            if progress.may_hold() {
                instance_change::next_form(
                    &mut answer.members,
                    "resume",
                    json!([["resume", guard.alias]]),
                );
            }
            let note = match (superseded, guard.remove && progress.apply.is_some()) {
                (false, _) => WITHOUT_CHANGE_NOTE.to_owned(),
                (true, false) => SettledBy::SUPERSEDED_NOTE.to_owned(),
                (true, true) => format!("{}. {PAUSE_NOTE}", SettledBy::SUPERSEDED_NOTE),
            };
            answer = answer
                .with("runtime_running", running)?
                .with("note", note)?;
        }
        Ok(answer)
    };
    if operation.ended() {
        // A stop between the journal's end and retiring current.json still
        // requires the recorded receipt and the same live state.
        let evidence = log.steps[APPLY - 1]
            .evidence
            .as_ref()
            .ok_or_else(unresolved)?;
        if log.steps[APPLY - 1].state != StepState::Done
            || log.result.is_none()
            || evidence["receipt"] != json!(work.progress.apply)
            || evidence["sent"] != work.progress.apply.is_some()
        {
            return Ok(work.progress.interrupted(&operation, unresolved()));
        }
        if work.progress.settled_by == Some(SettledBy::Superseded) {
            // Another change stands since: nothing of this one is left to compare.
            return complete(&work.progress, operation.retire_ended()?, false);
        }
        let read = if under == Under::Original && work.progress.settled_by.is_none() {
            work.confirmed(&operation, evidence)
        } else {
            work.still(&operation, evidence)
        };
        let applied = match read {
            Ok(applied) => applied,
            Err(cause) => return Ok(work.progress.interrupted(&operation, cause)),
        };
        if evidence["verified"] != applied || evidence["put_back"] != !applied {
            return Ok(work.progress.interrupted(&operation, unresolved()));
        }
        return complete(&work.progress, operation.retire_ended()?, applied);
    }
    // Only while the owner an apply went to answers can an undo cross one on its way.
    if under == Under::Original && action.undo().is_some() && work.progress.apply.is_some() {
        return Ok(work.progress.interrupted(&operation, unresolved()));
    }
    let end = match work.run(&mut operation, action) {
        Ok(end) => end,
        Err(mut cause) => {
            if work.progress.first_error.is_none() {
                work.progress.first_error = Some(cause.envelope(Detail::Full));
                if let Err(failed) = work.progress.save(&mut operation) {
                    cause = cause.joined(CauseRelation::Related, failed);
                }
            }
            let mut answer = work.progress.interrupted(&operation, cause);
            if under == Under::Original
                && matches!(action, Action::Resume)
                && owes_only_its_end(&operation.paths().root, &id)
            {
                SettledBy::restart_first(&mut answer.members, &id);
            }
            return Ok(answer);
        }
    };
    let post = match &end {
        End::Applied(digest) => digest.clone(),
        _ => None,
    };
    let applied = matches!(end, End::Applied(_));
    let superseded = work.progress.settled_by == Some(SettledBy::Superseded);
    let undo = matches!(end, End::Undone);
    // A successful hand-back proves the pause was lifted. A failed reconnect
    // is a separate failure, never grounds for issuing that hand-back again.
    let health = work
        .progress
        .return_failure()
        .map(|code| Outcome::relayed(&code));
    let health_failed = health.is_some();
    let outcome = match (end, health) {
        (End::Applied(_), _) => super::done(guard.command())
            .install_operation_id(id.clone())
            .installation_changed(true)
            .alias(guard.alias.clone()),
        (End::Undone, Some(cause)) => {
            let failure = super::refusal(InstallLocation::Undo, InstallRefusal::PostCheckFailed)
                .install_operation_id(id.clone())
                .alias(guard.alias.clone())
                .count(1_u32)
                .joined(CauseRelation::CausedBy, cause);
            match work.progress.error() {
                Some(first) => failure.joined(CauseRelation::Related, first),
                None => failure,
            }
        }
        (End::Undone, None) => super::done(InstallLocation::Undo)
            .install_operation_id(id.clone())
            .installation_changed(true),
        (End::Refused(cause), health) => {
            let mut failure = cause.install_operation_id(id.clone());
            if let Some(health) = health {
                let reconnect = super::refusal(guard.command(), InstallRefusal::PostCheckFailed)
                    .alias(guard.alias.clone())
                    .count(1_u32)
                    .joined(CauseRelation::CausedBy, health);
                failure = failure.joined(CauseRelation::Related, reconnect);
            }
            match work.progress.error() {
                Some(first) => failure.joined(CauseRelation::Related, first),
                None => failure,
            }
        }
    };
    let outcome = if work.progress.pause_at_risk && !applied {
        outcome.joined(
            CauseRelation::Note,
            super::caveat(guard.command(), InstallCaveat::PauseMayBeDropped)
                .names([guard.alias.clone()]),
        )
    } else {
        outcome
    };
    operation.close_with_end(GUARD, json!(work.progress));
    operation.close_with_end(
        APPLY,
        json!({
            "sent": work.progress.apply.is_some(),
            "verified": applied,
            "post": post,
            "put_back": !applied && !superseded,
            "receipt": work.progress.apply,
        }),
    );
    let finished = if undo {
        operation.finish_undo(&outcome)
    } else {
        operation.finish(&outcome)
    };
    if let Err(cause) = finished {
        let cause = if applied || (undo && !health_failed) {
            cause
        } else {
            cause.joined(CauseRelation::Related, outcome)
        };
        return Ok(work.progress.pending(&id, cause));
    }
    complete(&work.progress, outcome, applied)
}
