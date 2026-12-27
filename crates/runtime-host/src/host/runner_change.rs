// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #501 E1 (`contracts/runtime-interface.md`, "Changing one instance while the Runtime
//! runs", "The external runners"): the apply of an `ApplyInstanceChange` (`dry_run` false) whose
//! file differs from the configuration in use in the section `external_runners` alone. The programs
//! an external step may run on this machine are added, removed or replaced without a restart. Nothing
//! else of the Runtime is touched but the pairs that waited for a runner (below): no instance is
//! paused or held, no run is stopped or waited for, no device is reached, and the policy's lock is not
//! taken to make the change (External runners R3: an evaluation reads the section once, as its cycle
//! starts, and the change wakes one that reads it anew).
//!
//! - **Why the configuration in effect is all there is to replace.** A run reads its runners from it
//!   at each use (`HostShared::external_runners_in_effect`: the question before any of its layers,
//!   the tag of an external step's start, the step itself), and nothing keeps a copy of the section
//!   from one use to the next. A step that runs a program holds its own copy of that runner's entry
//!   and its files open, so a change never reaches a program that runs.
//! - **The command** is the add's (`instance_add.rs`): the client's command record and
//!   `command.received` first, a refusal `command.rejected` alone, a completed apply ended by
//!   `command.validated`. The file is read by the add's own read; this change goes on here.
//! - **Everything that may refuse, before anything is written.** Under the configuration's gate,
//!   held to the end, the dry run's checks (`check_over_candidate`), then every configuration fact
//!   the apply records, built and checked as the ledger takes it (`candidate_invalid`, the record's
//!   refusal its cause). Last, a runner in use (External runners R2: `HostShared::runners_in_use`; an
//!   application uses the runner of a kind that is attached to it, and no other): a registered run of
//!   the application a runner is attached to, one that is prepared and waits for its turn too, whose
//!   main package names that runner's kind refuses the change that removes or replaces it, its
//!   application or its folder changed included (`external_runner_in_use`, `aliases` those
//!   applications, `keys` those runners), nothing waited for and no run stopped. A runner added, and
//!   one no such run names, is changed whatever runs: one application's run holds back no change of
//!   another's copy, though both are of one kind.
//! - **A copy whose processes may still run is in use too** (External runners R2). A run that ended
//!   is no use of its runner, but for one whose program's process tree could not be confirmed empty,
//!   in either form: what is left of it may still run from the copy's folder, and a program an
//!   application is given does not run twice from one. So that application's fence marks the copy
//!   (`HostShared::fence_unconfirmed_tree`), and until the fence is lifted the copy is not attached
//!   to another application, not given another folder and not removed: the same refusal, caused by
//!   the application's fence (`instance_resources_fenced`). The mark is the fence's, in memory: it is
//!   there before the run leaves the run table, it ends with the fence, and no restart keeps either.
//! - **No run falls between the look and the change.** A run notes the runners its package names
//!   (`HostShared::note_run_runners`) once that package is prepared and before it reads any runner,
//!   under `runner_change_gate`, which this apply holds from its look at the runs until the file's
//!   configuration is in effect. So a run that names a changed runner either noted it before the
//!   look, and the change is refused, or notes it after the change, and every read it makes is of
//!   the new section: a removed runner ends it `external_runner_unknown` at its first question,
//!   where a runner that was never registered ends it, before any of its layers, with nothing
//!   started and nothing lent; a replaced one is the new one throughout. Without the gate such a run
//!   could read the entry of before and use it after: its program would reach the device once its
//!   removal was answered, and a step whose runner is replaced between its start's tag and its own
//!   read would be recorded with the `device_access` of an entry it did not run. A run whose package
//!   names no runner never takes the gate, so a change holds up no other run; one that does waits
//!   for the look, the few records below and the configuration's move at most. That wait has no
//!   bound of its own: each record waits its turn at `fact_write_gate`, as every record of that run
//!   does too, and then for the ledger's writer (`ledger_observer.writer_reply_timeout_ms`, past
//!   which the apply fails).
//! - **The records**, those a start of the file writes: `config.subsystems`, `config.selection` and
//!   `config.parameters.top_level`. Then memory: the configuration over the file in effect in one
//!   move, and the daemon's reader takes the file as the configuration in use. No record kind is new.
//!   From the first record on a failure is the Runtime's own (fatal): it stops, and its next start
//!   reads the same file, which was in place before the apply was asked, and reaches the state the
//!   apply would have left, whichever of the records was written.
//! - **The pairs that waited for a runner** (External runners E4; `contracts/policy-suspension.md`, "A
//!   pair whose runs keep failing", *Released by its external runner*). A run whose package names a
//!   runner that is not registered, or whose files are not the registered ones, ends for want of it,
//!   and its pair waits longer each time and may be set aside for its window. Once the change is in
//!   effect, and before it is answered, the pairs that wait so over a runner the file registers, new
//!   or with another entry as a run reads it, are released (`failure_pairs.rs`,
//!   `HostShared::release_pairs_of_runners`), so the evaluation this change wakes may dispatch them. A
//!   removal releases nothing: only the runners the file has are looked at. External runners R2: only
//!   the pairs of the application that runner is attached to, over its kind, so a copy attached to
//!   one application lets go nothing of another's, and one attached to none nothing. A pair its own
//!   rule paused over such a failure stays paused: the answer names it when the request asks
//!   (`paused_tasks`, by the same application and kind), for a person to lift. Neither is recorded,
//!   as no release of a pair is; both memories are read after the configuration's gate is let go.
//!   Since 0.12.195 a released pair whose failures in a row were all for want of that runner starts
//!   from nothing, and a run that found the runner not registered, settled once it is, sets no wait
//!   (`HostShared::runner_registered_since`). One that found a file of it not the registered one sets
//!   its pair's wait as any failure does, settled after the release too: its record does not say which
//!   entry it read.
//! - **Lock order**: `instance_change_gate` -> the configuration's gate -> `runner_change_gate` ->
//!   each of these, let go before the next is taken: the registered set, the contained runs and then
//!   the fences (the look; External runners R2: in that order, since a run marks its fence before it
//!   leaves the run table); for each record the Runtime's facts, then `fact_write_gate` with what
//!   every append takes under it (the ledger's writer, the Runtime's facts, the instance fact store,
//!   the counters of the written record); the configuration in effect; and, as its readers are told,
//!   the scheduler and the registered set (the configuration's checks), the recovery ladder's section
//!   and the stability counter. A run takes `runner_change_gate` holding nothing else, so no path takes the
//!   two the other way round. External runners E4: the pairs' lock and then the policy's, each alone,
//!   under `instance_change_gate` only, as an addition takes the policy's (External runners R2: the
//!   registered set's before them, alone too).

use super::instance_change::instance_change;
use super::resource_fence::resource_fence_error;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::InstanceChange;
use actingcommand_runtime_config::{
    ConfigFailure, EXTERNAL_RUNNERS, EffectiveConfig, ExternalRunner,
};

impl HostShared {
    /// Workflow #501 E1 (module documentation): notes on the control of a run the external runners
    /// its main package `prepared` names, before the run reads any of them, in order with a change
    /// of the runners. A package that names none takes no lock. The gate's lock that failed is the
    /// Runtime's, as every lock the instances share.
    pub(super) fn note_run_runners(
        &self,
        control: &ContainedRunControl,
        prepared: &PreparedContainedTask,
    ) -> RuntimeHostResult<()> {
        let runners = prepared
            .external_steps()
            .into_iter()
            .map(|(_, runner)| runner)
            .collect::<BTreeSet<_>>();
        if runners.is_empty() {
            return Ok(());
        }
        let _gate = lock(&self.runner_change_gate, HostLocation::BeginContainedRun)?;
        control.note_external_runners(runners);
        Ok(())
    }

    /// Workflow #501 E1 (module documentation): the apply of a change of the external runners, on
    /// the file the apply read (`applied`), under the command's `links` and the instance change gate
    /// the caller holds. A refusal is Denied `instance_change_refused` with its `command.rejected`
    /// and changes nothing; a completed apply answers the change (`dry_run` false) with
    /// `command.validated` as its terminal, and, External runners E4, the tasks a pause still holds
    /// over a runner it registered when `with_paused_tasks`.
    pub(super) fn apply_external_runners(
        &self,
        links: EventLinksDraft,
        applied: AppliedConfiguration,
        config_sha256: &str,
        with_paused_tasks: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let AppliedConfiguration {
            candidate, host, ..
        } = applied;
        // Held to the end: no instruction commits between the checks and the configuration in
        // effect over the file.
        let config_gate = lock(
            &self.config_override_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let checked = match self.check_over_candidate(&candidate, None)? {
            Ok(checked) => checked,
            Err(refused) => {
                drop(config_gate);
                return Err(self.refuse_instance_change(links, refused));
            }
        };
        let facts = Self::applied_config_facts(
            &candidate.manifest,
            host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Some(cause) = facts.refusal() {
            drop(config_gate);
            return Err(self.refuse_instance_change(
                links,
                InstanceChangeRefusal::new(InstanceChangeProblem::CandidateInvalid)
                    .caused_by(cause),
            ));
        }
        // Both sections passed the whole-section check, so one that does not read now is the
        // Runtime's own failure, never the file's.
        let unread = |failure: ConfigFailure| {
            RuntimeHostError::fatal(
                failure.failure_code(),
                HostLocation::ApplyInstanceChange,
                RuntimeErrorCode::RuntimeHalted,
            )
            .with_outcome_values(|outcome| failure.with_values(outcome))
        };
        // The runners the file removes or replaces, and (External runners E4) those it registers, new
        // or with another entry: External runners R2: which application may use which kind by them.
        let gone = runners_not_in(&checked.current, &checked.over).map_err(unread)?;
        let registered =
            attachments(&runners_not_in(&checked.over, &checked.current).map_err(unread)?);
        // The last refusal; held until the file's section is in effect (module documentation).
        let runner_gate = lock(&self.runner_change_gate, HostLocation::ApplyInstanceChange)?;
        if let Some(refused) = self.runners_in_use(&gone)? {
            drop(runner_gate);
            drop(config_gate);
            return Err(self.refuse_instance_change(links, refused));
        }
        #[cfg(test)]
        self.run_runner_change_hook_for_test()?;
        // From here on every failure is the Runtime's own.
        self.record_applied_config(facts, &checked.notes)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        self.take_applied_config_of_no_instance(checked.over)?;
        drop(runner_gate);
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::InEffect)?;
        let adopted = self
            .instance_reassembler
            .as_ref()
            .is_some_and(|reassembler| reassembler.adopt(config_sha256));
        if !adopted {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Adopted)?;
        drop(config_gate);
        // External runners E4 (module documentation): before the answer and the wake below.
        self.release_pairs_of_runners(&registered)?;
        let paused_tasks = if with_paused_tasks {
            lock(self.policy()?, HostLocation::ApplyInstanceChange)?
                .pauses_over_runners(&registered)
        } else {
            Vec::new()
        };
        let event = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::validated(
                EventAction::RuntimeAction,
                EffectDisposition::Performed,
                AuditInput::new(),
            ),
        )?;
        // A runner is there again or anew: the policy driver evaluates once more.
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::InstanceChangeApplied {
                change: InstanceChange {
                    paused_tasks,
                    ..instance_change(candidate, false)
                },
            },
            failure_outcome: None,
        })
    }

    /// The refusal of a change that removes or replaces the runners `gone` while one of them is in
    /// use (module documentation): `external_runner_in_use` with the applications that use one
    /// (`aliases`) and the runners they use (`keys`, by their entries), each in order and once;
    /// `None` when none is. External runners R2: each is asked of the application it is attached to
    /// alone, by the kind its packages name it by: a registered run of that application whose main
    /// package names the kind, or a fence of it that holds the copy, whose
    /// `instance_resources_fenced` is then the refusal's cause; a runner attached to no application
    /// is used by nothing. The caller holds `runner_change_gate`, under which every run notes its
    /// runners.
    fn runners_in_use(
        &self,
        gone: &[ExternalRunner],
    ) -> RuntimeHostResult<Option<InstanceChangeRefusal>> {
        let at = HostLocation::ApplyInstanceChange;
        // An application whose run is registered is in the registered set: a removal is refused
        // while one is, and a removal, which takes its fence with it, leaves no runner attached to
        // it; both hold the instance change gate.
        let mut attached = Vec::new();
        {
            let registered = lock(&self.registered_instances, at)?;
            for runner in gone {
                let Some(alias) = runner.instance.as_deref() else {
                    continue;
                };
                for (instance_id, instance) in registered.iter() {
                    if instance.instance_alias == alias {
                        attached.push((*instance_id, alias, runner));
                    }
                }
            }
        }
        if attached.is_empty() {
            return Ok(None);
        }
        let mut aliases = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for control in lock(&self.contained_runs, at)?.values() {
            for (instance_id, alias, runner) in &attached {
                if control.instance_id == *instance_id
                    && control.names_external_runner(&runner.kind)
                {
                    aliases.insert((*alias).to_owned());
                    keys.insert(format!("{EXTERNAL_RUNNERS}.{}", runner.id));
                }
            }
        }
        // After the runs: a run marks its fence before it leaves the run table.
        let mut fenced = None;
        for (instance_id, alias, runner) in &attached {
            if self.fence_holds_runner(*instance_id, &runner.kind)? {
                fenced.get_or_insert(*instance_id);
                aliases.insert((*alias).to_owned());
                keys.insert(format!("{EXTERNAL_RUNNERS}.{}", runner.id));
            }
        }
        if keys.is_empty() {
            return Ok(None);
        }
        let refused = InstanceChangeRefusal::new(InstanceChangeProblem::ExternalRunnerInUse)
            .with_aliases(aliases)
            .with_keys(keys);
        Ok(Some(match fenced {
            Some(instance_id) => refused.caused_by(
                resource_fence_error(instance_id, RuntimeErrorCode::BackendOperationFailed)
                    .outcome(),
            ),
            None => refused,
        }))
    }
}

/// The runners of `config` that `other` has not, or has with another entry as a run reads it (a
/// member written out at its default is the same entry; External runners E3: so is one that differs in
/// what a person is shown alone, `label` and `describe`, which no run reads), in identifier order. Of
/// the configuration in effect against the one over the file: the runners the file removes or
/// replaces; the other way round (External runners E4), those it registers, new or with another entry.
fn runners_not_in(
    config: &EffectiveConfig,
    other: &EffectiveConfig,
) -> Result<Vec<ExternalRunner>, ConfigFailure> {
    let others = other.external_runners()?;
    Ok(config
        .external_runners()?
        .runners()
        .iter()
        .filter(|runner| others.get(&runner.id).map(as_run) != Some(as_run(runner)))
        .cloned()
        .collect())
}

/// External runners R2: what each of `runners` that is attached to an application gives it: the
/// application's alias and the kind its packages name.
fn attachments(runners: &[ExternalRunner]) -> BTreeSet<(String, String)> {
    runners
        .iter()
        .filter_map(|runner| Some((runner.instance.clone()?, runner.kind.clone())))
        .collect()
}

/// External runners E3: `runner` as a run reads it, without what a person is shown.
fn as_run(runner: &ExternalRunner) -> ExternalRunner {
    ExternalRunner {
        label: None,
        describe: None,
        ..runner.clone()
    }
}

/// Workflow #501 E1, tests only.
#[cfg(test)]
impl HostShared {
    /// Runs the hook armed for the next change of the external runners, once
    /// (`RuntimeHost::run_after_runner_look_for_test`).
    fn run_runner_change_hook_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.runner_change_hook_for_test,
            HostLocation::ApplyInstanceChange,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// The apply that records configuration facts stops after the one it recorded now, the
    /// `recorded`th from 1, when a test armed it (`ApplyStep::Recorded`).
    pub(super) fn stop_after_config_fact_for_test(
        &self,
        recorded: &mut usize,
    ) -> RuntimeHostResult<()> {
        *recorded += 1;
        self.stop_apply_after_for_test(ApplyStep::Recorded(*recorded))
    }
}

/// Workflow #501 E1, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// `hook` runs once in the next change of the external runners, after its look at the runs and
    /// before its first record, the change holding `runner_change_gate`.
    pub(crate) fn run_after_runner_look_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::ApplyInstanceChange;
        *lock(&self.shared_ref(at)?.runner_change_hook_for_test, at)? = Some(hook);
        Ok(())
    }

    /// Whether a run could note its runners now: `runner_change_gate` is free.
    pub(crate) fn runner_change_gate_free_for_test(&self) -> RuntimeHostResult<bool> {
        Ok(self
            .shared_ref(HostLocation::ApplyInstanceChange)?
            .runner_change_gate
            .try_lock()
            .is_ok())
    }

    /// Of the contained runs of `instance_alias` in the run table: whether one has its package
    /// prepared, the last thing a run notes before the runners its package names, and whether one
    /// has noted `runner` among those.
    pub(crate) fn runner_note_of_run_for_test(
        &self,
        instance_alias: &str,
        runner: &str,
    ) -> RuntimeHostResult<(bool, bool)> {
        let at = HostLocation::ApplyInstanceChange;
        let shared = self.shared_ref(at)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let (mut prepared, mut noted) = (false, false);
        for control in lock(&shared.contained_runs, at)?.values() {
            if control.instance_id == instance_id {
                prepared |= control.package_load().is_some();
                noted |= control.names_external_runner(runner);
            }
        }
        Ok((prepared, noted))
    }

    /// The external runners in effect, as a run reads them.
    pub(crate) fn external_runners_for_test(
        &self,
    ) -> RuntimeHostResult<actingcommand_runtime_config::ExternalRunners> {
        self.shared_ref(HostLocation::ApplyInstanceChange)?
            .external_runners_in_effect()
    }
}
