// SPDX-License-Identifier: AGPL-3.0-only

//! The operation journal (Workflow #421 INST-1, `contracts/install-cli.md`, "Documents"):
//! `install\operations\op-<ms>.json` (`actingcommand.install-operation.v1`) rewritten before
//! each step starts and after it ends, and `install\current.json`, written before the first step
//! and renamed `current.json.finished-<ms>` at the end. A root has at most one unfinished
//! operation; every other mutating command refuses while it is.

use super::files;
use super::host::{Host, Installer};
use super::state::{self, Current, CurrentState, InstallState, KindLocation, OperationKind, Paths};
use crate::codes::{ActingctlCode, InstallLocation, InstallRefusal};
use actingcommand_contract::outcome::{Detail, Outcome, OutcomeEnvelope};
use actingcommand_lab_ops::initiator::Initiator;
// Workflow #434 LAB-4: the operation id's form (`op-<unix_ms>`) moved to `crates/watchdog` with
// `current.json`, which watchdog row 7a″ reads; `operation_ms` is named here as before. C3 fix
// round 1 (M1): so did the journal's schema, which row 7a″ reads for an unfinished placement.
pub(crate) use actingcommand_watchdog::install_state::operation_ms;
use actingcommand_watchdog::install_state::{OPERATION_PREFIX, OPERATION_SCHEMA};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// The kind of a journalled step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepKind {
    Extract,
    CopyBuild,
    VerifyTree,
    PlaceBuild,
    RecordState,
    LedgerVerify,
    StageFile,
    SwapFile,
    // Workflow #421 INST-2 (`contracts/install-cli.md`, "Steps"): the hold with what it
    // deferred, the formal close, the installer's start, the post-start checks, the release of
    // the hold with the hand-back of the deferred work, and an automatic rollback's reversal of
    // the operation's file steps.
    Pause,
    Close,
    Start,
    PostCheck,
    ReleaseHold,
    ReverseFiles,
    // Workflow #434 LAB-3 (the step INST-4 planned, contracts/install-cli.md, "Steps"): one item
    // of the rescue module's `place` (a pack, a table, a root file, or a root file set aside),
    // each `.part` → `.old-<ms>` → in place, as `swap_file` per item.
    PackItem,
    // Workflow #453 S4 (contracts/install-cli.md, "Fresh root", "Steps"): the rescue module's
    // `new`: the first configuration written beside the live file as a part, checked by the new
    // live build's check-config and renamed into place; the state root's folder created, empty;
    // fix round 1 (the coordinator's ruling after the review of `vision place`): the root's
    // default vision root `<root>\vision` created, empty, when the template names no root of its
    // own.
    WriteConfig,
    CreateStateRoot,
    CreateVisionRoot,
    // Workflow #453 S9: one file of the rescue module's `vision place`, copied from the folder a
    // person gave to `.part`, a file in its place kept as `.old-<ms>`, the part renamed in, each
    // checked against the manifest's pin.
    VisionFile,
    // Since 0.12.205 (`vision place --provider`): the `vision` section written into a configuration
    // that has none, after the files: a part checked by the live build's check-config and renamed
    // over the live file, whose version from before is copied aside first. Older readers refuse
    // this journal at load, before they can move a file of it.
    VisionConfig,
    // Workflow #513 B1-2: the running Runtime asked to apply the instance the rescue module's
    // `instance add` swapped in (`ApplyInstanceChange`), then checked (`super::instance_change`).
    ApplyChange,
    // A guarded binding has no configuration swap. Older readers reject this journal
    // at load, before they can execute any of its file steps.
    ApplyBinding,
    // A named group, including one member, is never a single-application
    // authorization. A reader that only knows apply_binding must also stop.
    ApplyGroupBinding,
    // A hot-only addition/removal carries its owner and registration guard from
    // opening. Older readers reject the journal before any file or hold step.
    GuardInstance,
    // #503 INST-KEEP: the last step of an update that succeeded, journalled when it is reached:
    // the kept builds and the renamed program files beyond their limits removed, the listing of
    // kept builds aligned with their folders (`super::keep`).
    Prune,
    // External runners L3: the unpacked and checked files of one version of a runner's host moved,
    // whole, into the version's new folder of the root (`super::runner_host`).
    PlaceHost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepState {
    Planned,
    Started,
    Done,
    Undone,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    pub(crate) n: usize,
    pub(crate) kind: StepKind,
    /// What the step changes: a program or installer file relative to the root with `/`
    /// separators (`release stage` reads its own steps' back); the absolute path, in its ordinary
    /// spelling, of a game root's item (`pack_item`) and (Workflow #453 S9) of a vision root's
    /// file (`vision_file`), which may lie outside the root; for a step that changes no file of its
    /// own, the part it acts on (`runtime`, or the vision root of a `vision place`'s
    /// `post_check`).
    pub(crate) target: String,
    /// What the step is to do, by kind.
    pub(crate) intent: Value,
    pub(crate) state: StepState,
    pub(crate) evidence: Option<Value>,
}

/// The stop facts of an operation that stopped the Runtime (INST-2) or read the ledger head.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct S0 {
    pub(crate) head: Option<u64>,
    pub(crate) epoch: Option<String>,
    pub(crate) pauses: Option<Value>,
    pub(crate) instructions: Option<Value>,
}

/// What an undo restores: the live build and the state before the operation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Previous {
    pub(crate) live: Option<String>,
    pub(crate) state: Option<InstallState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UndoRecord {
    pub(crate) started_at_unix_ms: u64,
    pub(crate) finished_at_unix_ms: Option<u64>,
    /// Workflow #434 LAB-3 (contracts/lab-two-entries.md §4.3, §5): who undid the operation, when
    /// the Lab's rescue module did; absent for `actingctl install undo`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) initiator: Option<Initiator>,
    /// Workflow #463 S3-18: of the undo of a `pack_place` operation, the packages it makes enter
    /// and leave scheduling, as computed before its first step; absent for the undo of any other
    /// kind, and in a record an earlier build wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) schedule_changes: Option<UndoSchedule>,
}

/// Workflow #463 S3-18: what the undo of a `pack_place` operation makes enter and leave its game's
/// scheduling (`crate::install::place::undone`): the sorted package ids it lets enter (or take a
/// role again), `enters`, and those that leave, `leaves`; both `None` (`null`) when the game root
/// as the undo leaves it could not be read, so that neither is known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UndoSchedule {
    pub(crate) enters: Option<Vec<String>>,
    pub(crate) leaves: Option<Vec<String>>,
}

/// Workflow #421 INST-2 (#421 deploy design §4, decision 74 A): the automatic rollback of a
/// composite update, between the new start and the resume: why it began (the failed checks, or
/// the start's own code), the build it rolled back to, and when the operation's file steps were
/// reversed (from then on the previous build is live again).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RollbackRecord {
    pub(crate) started_at_unix_ms: u64,
    pub(crate) to: String,
    pub(crate) failed: Vec<String>,
    pub(crate) reversed_at_unix_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Journal {
    pub(crate) schema_version: String,
    pub(crate) operation_id: String,
    pub(crate) kind: OperationKind,
    pub(crate) root: String,
    pub(crate) installer: Installer,
    /// Workflow #434 LAB-3 (contracts/lab-two-entries.md §4.3): the initiator of an operation the
    /// Lab's rescue module began, written before the first step; absent for `actingctl install`,
    /// whose revision-1 journal is unchanged. Its presence is the operation's face
    /// ([`super::Face::of`]): a resumed operation keeps the rules it began with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) initiator: Option<Initiator>,
    /// Workflow #434 LAB-3 (§5): `true` when the rescue module's update or rollback passes a
    /// one-way ledger edge, which `--accept-ledger-one-way` acknowledged before; absent otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) one_way: bool,
    pub(crate) inputs: Value,
    pub(crate) plan_id: Option<String>,
    pub(crate) plan: Option<Value>,
    pub(crate) guards: Vec<Value>,
    pub(crate) acknowledged: Vec<String>,
    pub(crate) s0: Option<S0>,
    pub(crate) previous: Previous,
    pub(crate) steps: Vec<Step>,
    pub(crate) undo: Option<UndoRecord>,
    /// Workflow #421 INST-2: an automatic rollback, absent when none began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) rollback: Option<RollbackRecord>,
    pub(crate) result: Option<Value>,
    pub(crate) finished_at_unix_ms: Option<u64>,
}

impl Journal {
    /// Whether the operation ended (its result recorded).
    pub(crate) fn finished(&self) -> bool {
        self.finished_at_unix_ms.is_some()
    }
}

/// What a new operation records before its first step.
pub(crate) struct Opening {
    pub(crate) kind: OperationKind,
    /// Workflow #434 LAB-3: the face's initiator ([`super::Face::initiator`]).
    pub(crate) initiator: Option<Initiator>,
    /// Workflow #434 LAB-3: a one-way ledger edge the rescue module passed.
    pub(crate) one_way: bool,
    pub(crate) inputs: Value,
    pub(crate) plan_id: Option<String>,
    pub(crate) plan: Option<Value>,
    pub(crate) acknowledged: Vec<String>,
    pub(crate) s0: Option<S0>,
    pub(crate) previous: Previous,
}

/// One planned step: its kind, the path it changes (relative to the root, `/` separators) and
/// its intent.
pub(crate) type PlannedStep = (StepKind, String, Value);

/// An operation in progress.
pub(crate) struct Operation<'h> {
    host: &'h dyn Host,
    paths: Paths,
    journal: Journal,
    ms: u64,
}

/// `op-<ms>`.
pub(crate) fn operation_id(ms: u64) -> String {
    format!("{OPERATION_PREFIX}{ms}")
}

/// The refusal `operation_unfinished` of the command `operation` for the operation
/// `current.json` names, or the root's install state refusal when it cannot be read; `Ok` when no
/// operation is unfinished.
pub(crate) fn refuse_unfinished(operation: InstallLocation, paths: &Paths) -> Result<(), Outcome> {
    match state::read_current(paths) {
        CurrentState::None => Ok(()),
        CurrentState::Unfinished(current) if operation_ms(&current.operation_id).is_some() => Err(
            super::refusal(operation, InstallRefusal::OperationUnfinished)
                .install_operation_id(current.operation_id),
        ),
        CurrentState::Unfinished(_) => Err(state_invalid(operation, paths.current(), None)),
        CurrentState::Unreadable(cause) => {
            Err(state_invalid(operation, paths.current(), Some(cause)))
        }
    }
}

/// The refusal `state_invalid` of the command `operation` for an install file that is not what
/// this build writes, with its failure when there is one.
pub(crate) fn state_invalid(
    operation: InstallLocation,
    path: PathBuf,
    cause: Option<Outcome>,
) -> Outcome {
    let refusal = super::refusal(operation, InstallRefusal::StateInvalid).path(path);
    match cause {
        Some(cause) => refusal.caused_by(cause),
        None => refusal,
    }
}

/// An outcome as the journal keeps it: its full envelope.
fn envelope(outcome: &Outcome) -> Result<Value, Outcome> {
    serde_json::to_value(outcome.envelope(Detail::Full))
        .map_err(|error| files::json_failure(&error))
}

impl<'h> Operation<'h> {
    /// Opens a new operation: refuses while another is unfinished, writes the journal with every
    /// step `steps` plans for the operation's milliseconds, then `current.json` (created only when
    /// absent).
    pub(crate) fn open(
        host: &'h dyn Host,
        paths: &Paths,
        opening: Opening,
        steps: impl FnOnce(u64) -> Vec<PlannedStep>,
    ) -> Result<Self, Outcome> {
        let command = opening.kind.location();
        refuse_unfinished(command, paths)?;
        files::create_dir_all(&paths.operations())?;
        let mut ms = host.now_unix_ms();
        while paths.journal(&operation_id(ms)).exists() {
            ms += 1;
        }
        let id = operation_id(ms);
        let steps = steps(ms)
            .into_iter()
            .enumerate()
            .map(|(index, (kind, target, intent))| Step {
                n: index + 1,
                kind,
                target,
                intent,
                state: StepState::Planned,
                evidence: None,
            })
            .collect();
        let journal = Journal {
            schema_version: OPERATION_SCHEMA.to_owned(),
            operation_id: id.clone(),
            kind: opening.kind,
            root: paths.plain.clone(),
            installer: host.installer(),
            initiator: opening.initiator,
            one_way: opening.one_way,
            inputs: opening.inputs,
            plan_id: opening.plan_id,
            plan: opening.plan,
            guards: Vec::new(),
            acknowledged: opening.acknowledged,
            s0: opening.s0,
            previous: opening.previous,
            steps,
            undo: None,
            rollback: None,
            result: None,
            finished_at_unix_ms: None,
        };
        let mut operation = Self {
            host,
            paths: paths.clone(),
            journal,
            ms,
        };
        operation.write()?;
        let current = Current {
            operation_id: id,
            kind: opening.kind,
            started_at_unix_ms: ms,
        };
        let bytes =
            serde_json::to_vec_pretty(&current).map_err(|error| files::json_failure(&error))?;
        if !files::create_new(&paths.current(), &bytes)? {
            // Another installer opened an operation between the check and here.
            let refusal = match refuse_unfinished(command, paths) {
                Err(refusal) => refusal,
                Ok(()) => state_invalid(command, paths.current(), None),
            };
            operation.journal.result = Some(envelope(&refusal)?);
            operation.journal.finished_at_unix_ms = Some(host.now_unix_ms());
            operation.write()?;
            return Err(refusal);
        }
        Ok(operation)
    }

    /// The journal of `operation_id`, for `resume` and `undo`; a journal that cannot be used is
    /// the refusal `state_invalid` of `command`, the command that loads it.
    pub(crate) fn load(
        host: &'h dyn Host,
        paths: &Paths,
        operation_id: &str,
        command: InstallLocation,
    ) -> Result<Self, Outcome> {
        let ms = operation_ms(operation_id)
            .ok_or_else(|| state_invalid(command, paths.journal(operation_id), None))?;
        let path = paths.journal(operation_id);
        let journal: Journal = files::read_json(&path)
            .map_err(|cause| state_invalid(command, path.clone(), Some(cause)))?;
        // A config edit and a private binding swap cannot be one transaction.
        // Refuse mixed markers on both the initial read and the locked re-read.
        if journal.schema_version != OPERATION_SCHEMA
            || journal.operation_id != operation_id
            || (super::instance_binding::is_binding(&journal)
                && super::instance_hot::guarded(&journal))
        {
            return Err(state_invalid(command, path, None));
        }
        Ok(Self {
            host,
            paths: paths.clone(),
            journal,
            ms,
        })
    }

    pub(crate) fn id(&self) -> &str {
        &self.journal.operation_id
    }

    /// The operation's own Unix milliseconds: the `<ms>` of the names it keeps.
    pub(crate) fn ms(&self) -> u64 {
        self.ms
    }

    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }

    pub(crate) fn paths(&self) -> &Paths {
        &self.paths
    }

    pub(crate) fn host(&self) -> &'h dyn Host {
        self.host
    }

    /// Step `n`'s intent as its type.
    pub(crate) fn intent<T: DeserializeOwned>(&self, n: usize) -> Result<T, Outcome> {
        let step = &self.journal.steps[n - 1];
        serde_json::from_value(step.intent.clone()).map_err(|error| {
            state_invalid(
                self.journal.kind.location(),
                self.paths.journal(self.id()),
                Some(files::json_failure(&error)),
            )
        })
    }

    /// Records step `n` started.
    pub(crate) fn start(&mut self, n: usize) -> Result<(), Outcome> {
        self.journal.steps[n - 1].state = StepState::Started;
        self.write()
    }

    /// The hot-only guard owns the ids of the pause, apply and hand-back.
    /// Persist the send boundary and the corresponding ids in one v1 write.
    /// A failed write must not be revived by a later first-error checkpoint.
    pub(super) fn record_instance_request(
        &mut self,
        guard: usize,
        start: Option<usize>,
        evidence: Value,
    ) -> Result<(), Outcome> {
        let previous = self.journal.steps[guard - 1].evidence.replace(evidence);
        let prior_state = start.map(|n| {
            let state = &mut self.journal.steps[n - 1].state;
            (n, std::mem::replace(state, StepState::Started))
        });
        if let Err(cause) = self.write() {
            self.journal.steps[guard - 1].evidence = previous;
            if let Some((n, state)) = prior_state {
                self.journal.steps[n - 1].state = state;
            }
            return Err(cause);
        }
        Ok(())
    }

    /// Records step `n` done with its evidence, then lets the host stop the operation there (a
    /// crash in a test).
    pub(crate) fn done(&mut self, n: usize, evidence: Option<Value>) -> Result<(), Outcome> {
        let step = &mut self.journal.steps[n - 1];
        step.state = StepState::Done;
        step.evidence = evidence;
        self.write()?;
        self.host.after_step(&self.journal.operation_id, n)
    }

    /// Workflow #454: records step `n` done with its evidence for the write that ends the
    /// operation ([`finish`](Self::finish)), not before it: a step whose finding ends the operation
    /// refused (a failed post-start check) is closed in the same write as the result, so that a
    /// crash before the end leaves it `started`, for `resume` to run again.
    pub(crate) fn close_with_end(&mut self, n: usize, evidence: Value) {
        let step = &mut self.journal.steps[n - 1];
        step.state = StepState::Done;
        step.evidence = Some(evidence);
    }

    /// Since 0.12.205: records step `n` undone with its evidence for the write that ends the
    /// operation, as [`close_with_end`](Self::close_with_end) records one done: the step whose
    /// finding had the operation take back what it did, so that a crash before the end leaves it
    /// `started`, for `resume` to go on with.
    pub(crate) fn undone_with_end(&mut self, n: usize, evidence: Value) {
        let step = &mut self.journal.steps[n - 1];
        step.state = StepState::Undone;
        step.evidence = Some(evidence);
    }

    /// Workflow #479 INST-H: records step `n` started again with `evidence`: a swap of a
    /// `config_replace` put back as it was before the operation once the swap after it failed,
    /// which `resume` swaps again and `undo` sets the part of aside.
    pub(crate) fn started_again(&mut self, n: usize, evidence: Value) -> Result<(), Outcome> {
        let step = &mut self.journal.steps[n - 1];
        step.state = StepState::Started;
        step.evidence = Some(evidence);
        self.write()
    }

    /// Records step `n` undone (its part abandoned, its change reversed) with its evidence.
    pub(crate) fn undone(&mut self, n: usize, evidence: Option<Value>) -> Result<(), Outcome> {
        let step = &mut self.journal.steps[n - 1];
        step.state = StepState::Undone;
        step.evidence = evidence;
        self.write()
    }

    /// Workflow #421 INST-2: records step `n`'s evidence so far (a start's progress samples)
    /// without changing its state.
    pub(crate) fn progress(&mut self, n: usize, evidence: Value) -> Result<(), Outcome> {
        self.journal.steps[n - 1].evidence = Some(evidence);
        self.write()
    }

    /// Workflow #421 INST-2: records the guards the command evaluated and the acknowledgments
    /// it was given (`--ack-guard`).
    pub(crate) fn record_guards(
        &mut self,
        guards: Vec<Value>,
        acknowledged: &[String],
    ) -> Result<(), Outcome> {
        self.journal.guards = guards;
        for id in acknowledged {
            let named = format!("guard:{id}");
            if !self.journal.acknowledged.contains(&named) {
                self.journal.acknowledged.push(named);
            }
        }
        self.write()
    }

    /// Workflow #434 LAB-3: one more member of the operation's inputs, known only once it is
    /// open (`config replace`'s kept file, named by the operation's own milliseconds).
    pub(crate) fn set_input(&mut self, member: &str, value: Value) -> Result<(), Outcome> {
        if let Value::Object(inputs) = &mut self.journal.inputs {
            inputs.insert(member.to_owned(), value);
        }
        self.write()
    }

    /// Workflow #434 LAB-3 (contracts/lab-two-entries.md §6): one more guard row the operation
    /// evaluated on its way (a start's `memory` in the rescue module), kept with the others.
    pub(crate) fn add_guard(&mut self, guard: Value) -> Result<(), Outcome> {
        self.journal.guards.push(guard);
        self.write()
    }

    /// Workflow #421 INST-2: records the ledger head of S0, read once the Runtime stopped.
    pub(crate) fn record_s0_head(&mut self, head: u64) -> Result<(), Outcome> {
        let s0 = self.journal.s0.get_or_insert(S0 {
            head: None,
            epoch: None,
            pauses: None,
            instructions: None,
        });
        s0.head = Some(head);
        self.write()
    }

    /// INST-2 fix round 1 (review S2 L5): records S0's pauses and run-time instructions as the
    /// close read them, just before `request-shutdown`: what another party changed during the
    /// drains is what the start must restore.
    pub(crate) fn record_s0_reads(
        &mut self,
        pauses: Value,
        instructions: Value,
    ) -> Result<(), Outcome> {
        let s0 = self.journal.s0.get_or_insert(S0 {
            head: None,
            epoch: None,
            pauses: None,
            instructions: None,
        });
        s0.pauses = Some(pauses);
        s0.instructions = Some(instructions);
        self.write()
    }

    /// Workflow #513 B1-4 fix round 1: records S0's run-time instructions alone, as a changed entry's
    /// apply reads them just before it is sent: what its check after the apply compares. What S0
    /// holds of a hold's start stays as it is.
    pub(crate) fn record_s0_instructions(&mut self, instructions: Value) -> Result<(), Outcome> {
        let s0 = self.journal.s0.get_or_insert(S0 {
            head: None,
            epoch: None,
            pauses: None,
            instructions: None,
        });
        s0.instructions = Some(instructions);
        self.write()
    }

    /// Workflow #421 INST-2: every step from `from` on that has not begun is done without
    /// running, its evidence `{"skipped": why}` (the planned steps an automatic rollback
    /// replaces).
    pub(crate) fn skip_planned(&mut self, from: usize, why: &str) -> Result<(), Outcome> {
        for step in self.journal.steps.iter_mut().skip(from.saturating_sub(1)) {
            if step.state == StepState::Planned {
                step.state = StepState::Done;
                step.evidence = Some(serde_json::json!({"skipped": why}));
            }
        }
        self.write()
    }

    /// Workflow #421 INST-2: plans more steps after the planned ones (an automatic rollback's).
    pub(crate) fn append_steps(&mut self, steps: Vec<PlannedStep>) -> Result<(), Outcome> {
        let first = self.journal.steps.len() + 1;
        for (index, (kind, target, intent)) in steps.into_iter().enumerate() {
            self.journal.steps.push(Step {
                n: first + index,
                kind,
                target,
                intent,
                state: StepState::Planned,
                evidence: None,
            });
        }
        self.write()
    }

    /// Workflow #421 INST-2: records the automatic rollback as it stands.
    pub(crate) fn record_rollback(&mut self, rollback: RollbackRecord) -> Result<(), Outcome> {
        self.journal.rollback = Some(rollback);
        self.write()
    }

    /// Starts an undo: `current.json` names the operation again when it had ended (refused
    /// while another operation is unfinished), and the journal records the undo's start, with its
    /// `initiator` when the rescue module undoes it (Workflow #434 LAB-3). The undo's own
    /// milliseconds name what it moves aside.
    pub(crate) fn begin_undo(&mut self, initiator: Option<Initiator>) -> Result<u64, Outcome> {
        self.begin_undo_with(initiator, None)
    }

    /// Workflow #463 S3-18: [`Self::begin_undo`], the record it writes carrying `schedule_changes`
    /// (the undo of a `pack_place` operation). An undo already under way keeps the record it has.
    pub(crate) fn begin_undo_with(
        &mut self,
        initiator: Option<Initiator>,
        schedule_changes: Option<UndoSchedule>,
    ) -> Result<u64, Outcome> {
        if let Some(undo) = &self.journal.undo {
            return Ok(undo.started_at_unix_ms);
        }
        if self.journal.finished() {
            refuse_unfinished(InstallLocation::Undo, &self.paths)?;
            let current = Current {
                operation_id: self.journal.operation_id.clone(),
                kind: self.journal.kind,
                started_at_unix_ms: self.ms,
            };
            let bytes =
                serde_json::to_vec_pretty(&current).map_err(|error| files::json_failure(&error))?;
            if !files::create_new(&self.paths.current(), &bytes)? {
                refuse_unfinished(InstallLocation::Undo, &self.paths)?;
                return Err(state_invalid(
                    InstallLocation::Undo,
                    self.paths.current(),
                    None,
                ));
            }
        }
        let now = self.host.now_unix_ms();
        self.journal.undo = Some(UndoRecord {
            started_at_unix_ms: now,
            finished_at_unix_ms: None,
            initiator,
            schedule_changes,
        });
        self.write()?;
        Ok(now)
    }

    /// External runners E3: takes back an undo that began, put its files back as they were before it
    /// and is refused: its record goes, and `current.json` is retired again when the operation had
    /// ended, so that the operation stands as it did (one that had not ended stays unfinished).
    pub(crate) fn withdraw_undo(&mut self) -> Result<(), Outcome> {
        self.journal.undo = None;
        self.write()?;
        if self.journal.finished() {
            retire_current(&self.paths, self.host.now_unix_ms())?;
        }
        Ok(())
    }

    /// Ends an undo: the journal records it (and `result` when the operation had none), and
    /// `current.json` is renamed `current.json.finished-<ms>`. A failure on the way is
    /// `install_operation_interrupted`: `current.json` stays, and `resume` finishes the rename.
    pub(crate) fn finish_undo(mut self, result: &Outcome) -> Result<(), Outcome> {
        let now = self.host.now_unix_ms();
        if let Some(undo) = self.journal.undo.as_mut() {
            undo.finished_at_unix_ms = Some(now);
        }
        if self.journal.result.is_none() {
            self.journal.result = Some(envelope(result).map_err(|cause| self.interrupted(cause))?);
        }
        self.journal.finished_at_unix_ms.get_or_insert(now);
        self.end(now)
    }

    /// Records the operation's result and ends it: `current.json` renamed
    /// `current.json.finished-<ms>`. A failure on the way is `install_operation_interrupted`:
    /// `current.json` stays, and `resume` finishes the rename (review S1 F5).
    pub(crate) fn finish(mut self, result: &Outcome) -> Result<(), Outcome> {
        let now = self.host.now_unix_ms();
        self.journal.result = Some(envelope(result).map_err(|cause| self.interrupted(cause))?);
        self.journal.finished_at_unix_ms = Some(now);
        self.end(now)
    }

    /// The end recorded in the journal, then `current.json` retired; a failure is
    /// `install_operation_interrupted`.
    fn end(mut self, now: u64) -> Result<(), Outcome> {
        self.write().map_err(|cause| self.interrupted(cause))?;
        self.host
            .before_retire(&self.journal.operation_id)
            .map_err(|cause| self.interrupted(cause))?;
        retire_current(&self.paths, now).map_err(|cause| self.interrupted(cause))
    }

    /// Whether the operation has ended in its journal (its own end, or its undo's) while
    /// `current.json` may still name it: what a crash between the journal's last write and the
    /// rename of `current.json` leaves (review S1 F5).
    pub(crate) fn ended(&self) -> bool {
        match &self.journal.undo {
            Some(undo) => undo.finished_at_unix_ms.is_some(),
            None => self.journal.finished(),
        }
    }

    /// `resume` of an operation that has [`ended`](Self::ended): `current.json` renamed
    /// `current.json.finished-<ms>`, and the outcome the operation ended with (its journalled
    /// result; `install_command_done` of `install undo` for an undo). A failure is
    /// `install_operation_interrupted`.
    pub(crate) fn retire_ended(self) -> Result<Outcome, Outcome> {
        // A guarded undo can have returned its file and pause but failed
        // the reconnect self-check. Preserve its own recorded outcome.
        let ended = match &self.journal.undo {
            Some(_)
                if !self
                    .journal
                    .steps
                    .iter()
                    .any(|step| step.kind == StepKind::GuardInstance) =>
            {
                super::done(InstallLocation::Undo)
                    .install_operation_id(self.id())
                    .installation_changed(true)
            }
            _ => {
                let result = self.journal.result.clone().ok_or_else(|| {
                    state_invalid(InstallLocation::Resume, self.paths.journal(self.id()), None)
                })?;
                serde_json::from_value::<OutcomeEnvelope>(result)
                    .map_err(|error| {
                        state_invalid(
                            InstallLocation::Resume,
                            self.paths.journal(self.id()),
                            Some(files::json_failure(&error)),
                        )
                    })?
                    .into_outcome()
            }
        };
        let now = self.host.now_unix_ms();
        retire_current(&self.paths, now).map_err(|cause| self.interrupted(cause))?;
        Ok(ended)
    }

    /// `install_operation_interrupted`: a step failed after the operation changed the disk; the
    /// journal and `current.json` stay for `resume` and `undo`. `operation` is the journalled
    /// command.
    pub(crate) fn interrupted(&self, cause: Outcome) -> Outcome {
        Outcome::new(ActingctlCode::InstallOperationInterrupted)
            .operation(self.journal.kind.location())
            .install_operation_id(self.id())
            .caused_by(cause)
    }

    fn write(&mut self) -> Result<(), Outcome> {
        files::write_json_atomic(
            &self.paths.journal(&self.journal.operation_id),
            &self.journal,
        )
    }
}

/// `current.json` renamed `current.json.finished-<ms>`, `<ms>` the first free one from `now`.
fn retire_current(paths: &Paths, now: u64) -> Result<(), Outcome> {
    let current = paths.current();
    if !current.exists() {
        return Ok(());
    }
    let mut ms = now;
    loop {
        let finished = files::with_suffix(&current, &format!(".finished-{ms}"));
        if !finished.exists() {
            return files::rename(&current, &finished);
        }
        ms += 1;
    }
}

/// The ids of every journalled operation of the root, oldest first.
pub(crate) fn operation_ids(paths: &Paths) -> Result<Vec<String>, Outcome> {
    let directory = paths.operations();
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(files::os_failure(
                &directory,
                &error,
                actingcommand_contract::outcome::IoOp::ReadDir,
            ));
        }
    };
    let mut operations = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| {
            files::os_failure(
                &directory,
                &error,
                actingcommand_contract::outcome::IoOp::ReadDir,
            )
        })?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(operation_id) = name.strip_suffix(".json")
            && let Some(ms) = operation_ms(operation_id)
        {
            operations.push((ms, operation_id.to_owned()));
        }
    }
    operations.sort();
    Ok(operations.into_iter().map(|(_, id)| id).collect())
}
