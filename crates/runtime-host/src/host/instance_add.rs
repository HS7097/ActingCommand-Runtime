// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #513 B1-1b (the coordinator's shape for changing instances while the Runtime runs):
//! the apply of an `ApplyInstanceChange` (`dry_run` false) of the one change this slice applies,
//! an emulator or fixture instance added to the configuration file, taken into the running
//! Runtime without a restart, without a global pause and without touching another instance.
//! Workflow #513 B1-H1 (the coordinator's rulings of 12-05): or a bound Android handset added; since
//! 0.12.197 a bound iOS one too, and a handset added to the handsets already on its device.
//!
//! - **The command.** An apply is a general instruction recorded as its class records one: the
//!   client's command record and `command.received` first; a refusal is `command.rejected`
//!   carrying it (Denied `instance_change_refused`) and nothing else; a completed apply ends with
//!   `command.validated`, its receipt's terminal.
//! - **Everything that may refuse, before anything else is written** (the coordinator's shape). An apply names
//!   no `part` (`candidate_name_invalid`): the daemon's reader reads the configuration file
//!   itself, as the start reads it, its sha256 the request's (`config_changed`), and judges it
//!   with the dry run's own steps; the host makes the dry run's own checks with the same function
//!   (`check_over_candidate`). The change must be one instance added (Workflow #513 B1-3a: or one
//!   removed, which goes on as `instance_remove.rs` says once the file is read; Workflow #513 B1-4: or
//!   one instance's entry changed in the members `instance_edit.rs` takes, as it says; hot slice 6: or
//!   one handset bound anew, as `instance_rebind.rs` says; Workflow #501
//!   E1: or the external runners alone, as `runner_change.rs` says; `unsupported_change`
//!   otherwise: another change, no change, a handset added that the
//!   private binding file binds no device to; Workflow #513 B1-H1) whose entry the first-start rule
//!   holds (`start_paused` true, its id not in `host.start_pause_applied`, no pause of its alias;
//!   `unsupported_change` naming the member otherwise), alone on its device or (since 0.12.197) a
//!   handset on the device of registered handsets whose key it does not move
//!   (`other_instances_affected`), within the monitor registry's bound (`candidate_invalid`).
//!   Then, for an entry bound by discovery, one run of the backend table's own discovery and the
//!   start's resolution of a deferred entry (`discovery_failed`, the discovery's or the start's
//!   refusal its cause); the instance built in the backend table without registering it; the
//!   start's settings of one instance resolved against it (its startup package, configured
//!   emulator start and stuck-recovery settings; a start's refusal of them is `candidate_invalid`);
//!   its recognition binding's marks read. Last, under the configuration's gate, which the apply
//!   holds to its end, the dry run's checks once more: their answer (the configuration over the
//!   file with the instruction values in effect restored) is what the apply takes into effect;
//!   and every record the apply writes is built and checked as the ledger takes it, nothing
//!   written (the coordinator's ruling): the held pauses and the applied rows one row more each
//!   within a record list's bound, each configuration fact, the instance's
//!   `runtime.instance_bound` (drafted and sanitized; refused, it is `discovery_failed` for an
//!   instance bound by discovery, whose name and version the discovery gave, `candidate_invalid`
//!   otherwise), and its seeds (each a valid observation, none of a key the applied file's
//!   policy facts declare for its scope); `candidate_invalid` otherwise, the record's refusal its
//!   cause. What only the fact store answers at its write (the instance's scope past its bound, a
//!   record of another snapshot active) is not checked before: a start of the file meets it at
//!   the same write.
//! - **A handset that joins others on their device** (since 0.12.197; `device_membership.rs`): the
//!   apply takes the device's admission guard first, without waiting, and keeps it until the instance is
//!   in; its last refusal is a device that is not free (`instance_not_quiet`, `aliases` the member that
//!   has it), and then the session a member alone until now kept is closed, the one step that reaches
//!   the device. The scheduler learns its device before the instance is registered, so its first claim
//!   already waits in the device's queue; the device's worker goes on as it is. From its registration on
//!   the members take turns by the rules of a group (`device_group.rs`).
//! - **The records**, the pause first, then memory, then completion: the instance's first-start
//!   pause `instance.added` at stage `released` (its `host.scheduling_pause` record, then its row
//!   of `host.start_pause_applied`), its `runtime.instance_bound`, the configuration facts of the
//!   file (`config.subsystems`, `config.selection`, the notes of its restored instruction values,
//!   `host.config_overrides` when its rows changed, each `config.parameters.<fact section>` that
//!   changed, the added instance's own among them). The pause comes first, so a Runtime that ends
//!   after any of them holds the instance at its next start; a start writes the same records in
//!   its own order (`runtime.instance_bound` and the seeds before the pause). No record kind is
//!   new. From the first record on, a failure
//!   is the Runtime's own (fatal): it stops, and the next start of the applied file reaches the
//!   state the apply would have left (the pause restored or held, the applied row recorded once).
//! - **Memory** (`admit_added_instance`), by the start's own step for one instance of each phase.
//!   Under the policy's lock, which every evaluation reads its inputs under, so an evaluation sees
//!   all of the instance or none of it (the coordinator's ruling): its policy instance facts and
//!   application update fact seeded first (they name it by its alias alone; a device instance's
//!   availability is left to the withholding below, as a start leaves it to its preparation),
//!   then the backend table's registration, the instance table's record and the registered set
//!   with the policy inputs replaced, the remedy table and its variable table marked to be built
//!   again over the new inputs, the configuration over the file in effect with the instance's
//!   restored backends, and its availability withheld (a device instance). Workflow #513 B1-H1
//!   fix round 1 (the coordinator's ruling 56): then, the policy's lock let go and nothing between,
//!   a bound Android handset joins the device-state machine as a start's handsets do
//!   (`device_state::add_handset`; the first one starts the sampler, whose first sample is one
//!   interval later; nothing reaches the device). Then a person's wait loaded, the monitor
//!   registry's alias, the instance's worker, its recognition binding (put into the bindings' map
//!   in one hold of its lock), the process images owned. It is paused, so it is not prepared: a
//!   person's resume reconnects and self-checks it. A game no instance ran before has its packages
//!   admitted once in the background, once a check of the scheduler workbench composes with the
//!   instance (until one does, or the Runtime stops).
//!   Then the daemon's reader takes the file as the configuration in use. Workflow #513 B1-H1
//!   (the coordinator's rulings 41 and 45 to 48): with the configuration's gate let go, the bound
//!   Android handset joins the device-link watch's machine, as a start's handsets do, paused like
//!   a handset a start holds (its link's restore leaves it alone until its resume;
//!   `device_link::add_handset`): the first handset opens the watch; with a watch running, one that
//!   lists it is started first and the running one stopped once it runs, and one that cannot start
//!   (or that the provider does not open) leaves the running one and only this handset
//!   `unwatched`; a watch restarting lists it at its restart, a failed one leaves it `unwatched`. A
//!   running watch whose stop cannot be confirmed, and a reader or a sampler that cannot start, are
//!   the Runtime's own failure (fatal), as at a start or a tick; the next start of the two files
//!   reaches the same state. Both joins are outside the policy's lock (the coordinator's ruling:
//!   what cannot be in it is written down): between the registration and the joins no evaluation
//!   dispatches the handset, which is paused at `released` with its availability withheld. A
//!   person's direct run on it, which reaches its start gate only after reading its package,
//!   recording its request and taking its lease, all after the registration, meets the
//!   device-state machine (the start gate, the keepalive) whether or not the watch has taken it in
//!   yet; until then the link machine holds nothing of it, as of a start's handset before the
//!   watch's first list. Then `command.validated` is
//!   recorded and the policy driver is woken. Only the added instance's resource package is
//!   admitted again; the reader reads every recognition binding's marks again for the row of
//!   `config.subsystems` the apply records, but no other instance's binding in memory is replaced
//!   (until the next start that row may say otherwise of another instance); no other instance's
//!   state is changed (the coordinator's shape).

use super::instance_change::{AskedBeside, CheckedCandidate, instance_change, is_sha256};
use super::runtime_config::AppliedConfigFacts;
use super::*;
use crate::codes::InstanceChangeProblem;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::{DEVICE_BINDING_MEMBER, DeviceSystem, InstanceChangeKind};
use actingcommand_runtime_config::RestoreNote;

/// Workflow #513 B1-1b, tests only: the steps of an apply after its first record, after each of
/// which a test can stop it as a Runtime that ends there.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApplyStep {
    /// The instance's pause recorded (`host.scheduling_pause`).
    Paused,
    /// Its row of `host.start_pause_applied` recorded.
    Applied,
    /// Its `runtime.instance_bound` recorded.
    Bound,
    /// The configuration facts recorded.
    Configured,
    /// Memory changed, before `command.validated` (Workflow #513 B1-H1 fix round 1: a bound
    /// Android handset in the device-state machine among it).
    Admitted,
    /// Workflow #513 B1-H1: a bound Android handset joined the device-link watch's machine (any
    /// other instance: nothing joined), before `command.validated`.
    Joined,
    /// Workflow #513 B1-3a (the coordinator's ruling 77): a removal's door closed (its device
    /// retired in the scheduler), before its session's close.
    DoorClosed,
    /// Workflow #513 B1-3a (`instance_remove.rs`): a removal's session closed (or it had none),
    /// before its first record. A removal stops at `Paused` after its pause rows without the
    /// instance are recorded, and at `Configured` after the configuration facts.
    Closed,
    /// Workflow #513 B1-3a: a removal's memory changed, before `command.validated`.
    Retired,
    /// Workflow #501 E1 (`runner_change.rs`): the configuration facts of a change of the external
    /// runners recorded up to and including the one of this place, from 1. Such a change stops at
    /// `Configured` after the last.
    Recorded(usize),
    /// Workflow #501 E1: the configuration over the file in effect, the reader still holding the one
    /// before it. Workflow #513 B1-4 (`instance_edit.rs`): and all the memory of a changed instance.
    InEffect,
    /// Workflow #501 E1: the reader took the file as the configuration in use, before
    /// `command.validated`.
    Adopted,
}

/// What an apply took before its first record (module documentation).
struct AddPlan {
    candidate: ReassembledCandidate,
    host: RuntimeHostConfig,
    alias: String,
    instance_id: InstanceId,
    /// Its device key: its own id, or (since 0.12.197) that of the handsets whose device it joins.
    device: InstanceId,
    staged: crate::StagedInstance,
    registered: RegisteredInstance,
    record: instance_table::InstanceRecord,
    binding: Option<crate::fact_refresh::FactRefreshBinding>,
    registry: Arc<dyn crate::InstanceRegistry>,
    /// The instance's configured policy row, when the policy holds one.
    seed: Option<InstanceSnapshot>,
    /// The instance's game, when no instance the Runtime runs plays it.
    new_game: Option<String>,
    /// Workflow #513 B1-H1: the device system of a bound handset; an Android one joins the
    /// device-link watch's machine and the device-state machine.
    handset: Option<DeviceSystem>,
}

fn refusal(problem: InstanceChangeProblem) -> InstanceChangeRefusal {
    InstanceChangeRefusal::new(problem)
}

/// The refusal or the plan of an apply; the outer error is the Runtime's own failure.
type Planned = Result<Result<AddPlan, InstanceChangeRefusal>, RequestFailure>;

/// The refusal of an apply's read of the configuration file, or what it read with the backend
/// table that takes the change; the outer error is the Runtime's own failure.
type ReadChange = Result<
    Result<(AppliedConfiguration, Arc<dyn crate::InstanceRegistry>), InstanceChangeRefusal>,
    RequestFailure,
>;

impl HostShared {
    /// Workflow #513 B1-1b (module documentation): an apply. A refusal is Denied
    /// `instance_change_refused` with its `command.rejected` and changes nothing; a completed apply
    /// answers the change (`dry_run` false) with `command.validated` as its terminal. Workflow
    /// #513 B1-3a: the file read, a removal goes on as `instance_remove.rs` says, under the same
    /// command and the same gate. External runners E4: of what is `asked` beside the change, the paused
    /// tasks only a change of the external runners answers (`runner_change.rs`), the device (since
    /// 0.12.200) only one that registers its instance anew (`instance_edit.rs`).
    pub(super) fn apply_instance_change_live(
        &self,
        original: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        config_sha256: &str,
        part: Option<&str>,
        asked: AskedBeside,
    ) -> Result<OperationSuccess, RequestFailure> {
        let links = self.append_scoped_client_command_intent(
            original,
            validated,
            None,
            EventAction::RuntimeAction,
            None,
        )?;
        let _gate = lock(
            &self.instance_change_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let (applied, registry) = match self.read_applied_change(config_sha256, part)? {
            Ok(read) => read,
            Err(refused) => return Err(self.refuse_instance_change(links, refused)),
        };
        if applied.candidate.kind == InstanceChangeKind::Remove {
            return self.apply_removed_instance(links, applied, registry, config_sha256);
        }
        // Hot slice 6: no entry changed, and one handset is bound anew.
        if applied.candidate.changes(DEVICE_BINDING_MEMBER) {
            return self.apply_rebound_handset(links, applied, registry, config_sha256);
        }
        // Workflow #513 B1-4: one instance's entry changed.
        if applied.candidate.kind == InstanceChangeKind::Change {
            return self.apply_changed_instance(
                links,
                applied,
                registry,
                config_sha256,
                asked.device,
            );
        }
        // Workflow #501 E1: a change of no instance, which no backend table takes part in.
        if applied.candidate.kind == InstanceChangeKind::ExternalRunners {
            return self.apply_external_runners(links, applied, config_sha256, asked.paused_tasks);
        }
        let plan = match self.plan_added_instance(applied, registry)? {
            Ok(plan) => plan,
            Err(refused) => return Err(self.refuse_instance_change(links, refused)),
        };
        // Since 0.12.197 (module documentation): the admission guard of the device a handset joins,
        // never waited for; none for an instance alone on its device. Let go, it pumps the device's
        // queue: what an application there asked meanwhile waits no tick.
        let device_guard = if plan.device == plan.instance_id {
            None
        } else {
            Some(self.instance_guard(plan.device)?)
        };
        let admission = match &device_guard {
            None => None,
            Some(guard) => {
                let Some(admission) = self.try_lock_admission(guard, plan.device)? else {
                    let members = self.members_on_device(plan.device)?;
                    let refused = super::instance_remove::not_quiet(&plan.alias)
                        .with_aliases(members.into_iter().map(|(_, alias)| alias));
                    return Err(self.refuse_instance_change(links, refused));
                };
                Some(admission)
            }
        };
        // Held to the end: no instruction commits between the checks and the configuration in
        // effect over the file.
        let config_gate = lock(
            &self.config_override_gate,
            HostLocation::ApplyInstanceChange,
        )?;
        let target = crate::failure_identity::identifier_text(&plan.instance_id);
        let checked = match self.check_over_candidate(&plan.candidate, Some(target.as_str()))? {
            Ok(checked) => checked,
            Err(refused) => {
                drop(config_gate);
                return Err(self.refuse_instance_change(links, refused));
            }
        };
        // Every record is built and checked as the ledger takes it; a file whose records a start
        // could not write is the start's refusal, judged before anything is written.
        let facts = Self::applied_config_facts(
            &plan.candidate.manifest,
            plan.host.config_selection.as_ref(),
            &checked.current,
            &checked.over,
        );
        if let Err(refused) = self.check_added_records(&plan, &facts)? {
            drop(config_gate);
            return Err(self.refuse_instance_change(links, refused));
        }
        // The last refusal, and the one step that may reach a device.
        if let Some(admission) = admission.as_ref()
            && let Some(refused) = self.free_device_to_join(&plan, &links, admission)?
        {
            drop(config_gate);
            return Err(self.refuse_instance_change(links, refused));
        }
        // From here on every failure is the Runtime's own.
        self.record_added_instance(&plan, facts, &checked.notes)?;
        let change = instance_change(plan.candidate.clone(), false);
        let handset = plan
            .handset
            .map(|system| (plan.instance_id, plan.alias.clone(), system));
        self.admit_added_instance(plan, checked)?;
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
        drop(config_gate);
        drop(admission);
        // Workflow #513 B1-H1: outside the configuration's gate and the policy's lock, as the
        // watch's reader takes the gates of the availability and of the facts.
        match handset {
            Some((instance_id, alias, DeviceSystem::Android)) => {
                self.join_added_handset(instance_id, &alias)?;
            }
            // The two facts a start records of an iOS handset, which no watch sees.
            Some((_, _, DeviceSystem::Ios)) => super::device_link::record_ios_handsets(self)?,
            None => {}
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Joined)?;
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
        // The instance set changed: the policy driver evaluates again.
        self.policy_wakes
            .raise_change(event.event_type(), PolicyTrigger::FactsChanged);
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::InstanceChangeApplied { change },
            failure_outcome: None,
        })
    }

    /// The refusal of an apply: its `command.rejected` carrying `refused`, Denied.
    pub(super) fn refuse_instance_change(
        &self,
        links: EventLinksDraft,
        refused: InstanceChangeRefusal,
    ) -> RequestFailure {
        self.refuse_settings(links, refused.error(), RuntimeReceiptState::Denied)
    }

    /// Whether every record the apply of `plan` writes is one the ledger takes, each built as the
    /// apply builds it and nothing written (the coordinator's ruling): the held pauses and the
    /// applied rows with one row more each, within a record list's bound; each configuration fact
    /// (`facts`); the instance's `runtime.instance_bound`, drafted and sanitized; and its seeds
    /// (`HostShared::refused_seed_of`). Otherwise `candidate_invalid` with the record's refusal as
    /// its cause (a start of the file would fail there), and `discovery_failed` for a
    /// `runtime.instance_bound` of an instance bound by discovery, whose name and version the
    /// discovery gave. A failure of the Runtime's own (a lock, an identifier it cannot issue) is
    /// the outer error.
    fn check_added_records(
        &self,
        plan: &AddPlan,
        facts: &AppliedConfigFacts,
    ) -> Result<Result<(), InstanceChangeRefusal>, RequestFailure> {
        let refused = |problem: InstanceChangeProblem, cause: Outcome| {
            Ok(Err(refusal(problem)
                .with_alias(plan.alias.as_str())
                .caused_by(cause)))
        };
        let invalid =
            |code: Code| refused(InstanceChangeProblem::CandidateInvalid, Outcome::new(code));
        let pauses = lock(&self.scheduling_pause, HostLocation::ApplyInstanceChange)?
            .persisted_rows()?
            .len();
        let applied = self.start_pause_applied_kept_rows()?;
        // Workflow #515 INSTANCE-FACTS (Fail Loud): the cause names the record and its rows with
        // the one more, against the bound.
        let (fact_key, rows) = if pauses >= applied {
            (super::scheduling_pause::SCHEDULING_PAUSE_FACT_KEY, pauses)
        } else {
            (super::start_pause::START_PAUSE_APPLIED_FACT_KEY, applied)
        };
        if rows >= actingcommand_contract::MAX_RUNTIME_FACT_RECORD_ROWS {
            return refused(
                InstanceChangeProblem::CandidateInvalid,
                Outcome::new(SanitizationCode::RuntimeFactRecordListTooLarge)
                    .fact_key(fact_key)
                    .count(rows.saturating_add(1))
                    .limit_count(actingcommand_contract::MAX_RUNTIME_FACT_RECORD_ROWS),
            );
        }
        // Workflow #515 CONFIG-PREFLIGHT: the dry run judges the same records with the same check.
        if let Some(cause) = facts.refusal() {
            return refused(InstanceChangeProblem::CandidateInvalid, cause);
        }
        if let Some(refused) = self.refused_binding_record(&plan.registered)? {
            return Ok(Err(refused));
        }
        if let Some(seed) = &plan.seed
            && let Some(code) = self.refused_seed_of(
                seed,
                plan.registered.device_self_checked(),
                plan.host.policy_inputs.as_ref(),
            )?
        {
            return invalid(code);
        }
        Ok(Ok(()))
    }

    /// The refusal of a change whose `runtime.instance_bound` of `registered`, as the change registers
    /// the instance, the ledger would not take, drafted and sanitized and nothing written:
    /// `discovery_failed` for an instance bound by discovery, whose name and version the discovery
    /// gave, `candidate_invalid` otherwise, the record's refusal its cause; `None` when it takes it.
    pub(super) fn refused_binding_record(
        &self,
        registered: &RegisteredInstance,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let Err(error) = super::lifecycle::instance_binding_draft(&self.events, registered) else {
            return Ok(None);
        };
        if !crate::events::is_sanitization_failure(&error) {
            return Err(error.into());
        }
        let discovered = registered
            .adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
            .is_some();
        let problem = if discovered {
            InstanceChangeProblem::DiscoveryFailed
        } else {
            InstanceChangeProblem::CandidateInvalid
        };
        Ok(Some(
            refusal(problem)
                .with_alias(registered.instance_alias.as_str())
                .caused_by(error.outcome()),
        ))
    }

    /// The instances the Runtime holds bound by discovery: alias, MuMu index and bound endpoint.
    fn discovered_places(&self) -> RuntimeHostResult<Vec<DiscoveredPlace>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .values()
        .filter_map(|instance| {
            let endpoint = instance.adb_endpoint.as_ref()?;
            let binding = endpoint.discovered_binding()?;
            Some((
                instance.instance_alias.clone(),
                binding.instance_index(),
                endpoint
                    .bound()
                    .map(|bound| (bound.host().to_owned(), bound.port())),
            ))
        })
        .collect())
    }

    /// An apply's read of the configuration file (module documentation), before anything that
    /// depends on the change's kind: a Runtime without the daemon's reader or a backend table
    /// that takes a change (`unsupported_change`), a `part` named (`candidate_name_invalid`), a
    /// hash out of form or not the file's (`config_changed`), and the reader's own refusals.
    /// Nothing is written.
    fn read_applied_change(&self, config_sha256: &str, part: Option<&str>) -> ReadChange {
        let (Some(reassembler), Some(registry)) = (
            self.instance_reassembler.as_ref(),
            self.instance_registry.get(),
        ) else {
            return Ok(Err(refusal(InstanceChangeProblem::UnsupportedChange)));
        };
        // An apply reads the configuration file itself, never a candidate.
        if part.is_some() {
            return Ok(Err(refusal(InstanceChangeProblem::CandidateNameInvalid)));
        }
        if !is_sha256(config_sha256) {
            return Ok(Err(refusal(InstanceChangeProblem::ConfigChanged)));
        }
        let discovered = self.discovered_places()?;
        let applied = match reassembler.reassemble_configuration(config_sha256, &discovered) {
            Ok(applied) => applied,
            Err(refused) => return Ok(Err(refused)),
        };
        if applied.candidate.config_sha256 != config_sha256 {
            return Ok(Err(refusal(InstanceChangeProblem::ConfigChanged)));
        }
        Ok(Ok((applied, Arc::clone(registry))))
    }

    /// Everything an apply that adds does before its first record (module documentation), on the
    /// file `applied` the apply read: every refusal, and what the records and memory take.
    /// Nothing is written.
    fn plan_added_instance(
        &self,
        applied: AppliedConfiguration,
        registry: Arc<dyn crate::InstanceRegistry>,
    ) -> Planned {
        let unsupported = || refusal(InstanceChangeProblem::UnsupportedChange);
        let AppliedConfiguration {
            candidate,
            host,
            added,
            ..
        } = applied;
        let (InstanceChangeKind::Add, Some((alias, instance_id)), Some(added)) =
            (candidate.kind, candidate.instance.clone(), added)
        else {
            return Ok(Err(match &candidate.instance {
                Some((alias, _)) => unsupported().with_alias(alias),
                None => unsupported(),
            }));
        };
        // The first-start rule holds the instance: its entry declares `start_paused`, the rule
        // has not been applied to its id, and no pause holds its alias.
        let held_by_rule = host.start_paused.contains(&instance_id)
            && !self.start_pause_applied_names(instance_id)?;
        if !held_by_rule {
            return Ok(Err(unsupported()
                .with_alias(&alias)
                .with_keys([format!("instances[{alias}].start_paused")])));
        }
        if lock(&self.scheduling_pause, HostLocation::ApplyInstanceChange)?
            .instance_state(&alias)
            .is_some()
        {
            return Ok(Err(unsupported().with_alias(&alias)));
        }
        {
            let registered = lock(
                &self.registered_instances,
                HostLocation::ApplyInstanceChange,
            )?;
            let cause = if registered.contains_key(&instance_id) {
                Some(HostCode::DuplicateInstanceId)
            } else if registered
                .values()
                .any(|instance| instance.instance_alias == alias)
            {
                Some(HostCode::DuplicateInstanceAlias)
            } else {
                None
            };
            if let Some(cause) = cause {
                return Ok(Err(refusal(InstanceChangeProblem::CandidateInvalid)
                    .with_alias(&alias)
                    .caused_by(Outcome::new(cause))));
            }
        }
        // Alone on its device, or (since 0.12.197) on the device of registered instances under the key
        // they have; that it and they are handsets is judged below, once it is resolved. A new id that
        // would key the device of others is an id to add it again under another one.
        let device = host
            .device_keys
            .get(&instance_id)
            .copied()
            .unwrap_or(instance_id);
        let rekeyed = {
            let registered = lock(
                &self.registered_instances,
                HostLocation::ApplyInstanceChange,
            )?;
            host.device_keys
                .iter()
                .filter(|(member, key)| **key == instance_id && **member != instance_id)
                .filter_map(|(member, _)| registered.get(member))
                .map(|instance| instance.instance_alias.clone())
                .collect::<Vec<_>>()
        };
        if !rekeyed.is_empty() {
            return Ok(Err(refusal(InstanceChangeProblem::OtherInstancesAffected)
                .with_alias(&alias)
                .with_keys([format!("instances[{alias}].instance_id")])
                .with_aliases(rekeyed)));
        }
        let not_joined =
            || refusal(InstanceChangeProblem::OtherInstancesAffected).with_alias(&alias);
        if device != instance_id && !self.keys_a_handsets_device(device)? {
            return Ok(Err(not_joined()));
        }
        if !lock(self.monitor_registry()?, HostLocation::ApplyInstanceChange)?
            .has_room_for_alias(&alias)
        {
            return Ok(Err(refusal(InstanceChangeProblem::CandidateInvalid)
                .with_alias(&alias)
                .caused_by(Outcome::new(
                    HostCode::InvalidMonitorInstanceRegistry,
                ))));
        }
        // The dry run's checks, before the discovery; they are made again under the gate.
        let target = crate::failure_identity::identifier_text(&instance_id);
        if let Err(refused) = self.check_over_candidate(&candidate, Some(target.as_str()))? {
            return Ok(Err(refused));
        }
        let spec = match resolved_registration(registry.as_ref(), &alias, instance_id, added) {
            Ok(spec) => spec,
            Err(refused) => return Ok(Err(refused)),
        };
        let discovered_at_unix_ms = self.clock.sample()?.unix_ms;
        let staged = match registry.stage_instance(spec) {
            Ok(staged) => staged,
            Err(error) => {
                return Ok(Err(refusal(InstanceChangeProblem::CandidateInvalid)
                    .with_alias(&alias)
                    .caused_by(error.outcome())));
            }
        };
        let registered =
            registered_instance_of(alias.clone(), staged.resolved(), discovered_at_unix_ms);
        // Workflow #513 B1-H1 (the coordinator's ruling 40): of the handsets only one the private
        // binding file binds to a device is added; one bound to none takes the restart
        // (`unsupported_change`).
        let handset = registered
            .bound_adb_endpoint()
            .and_then(ResolvedAdbEndpoint::handset);
        if handset.is_some_and(|handset| !handset.is_bound()) {
            return Ok(Err(unsupported().with_alias(&alias)));
        }
        let handset = handset.map(actingcommand_execution_kernel::HandsetEndpoint::system);
        if device != instance_id && handset.is_none() {
            return Ok(Err(not_joined()));
        }
        let record = match added_instance_record(&host, &registered) {
            Ok(record) => record,
            Err(error) => {
                return Ok(Err(refusal(InstanceChangeProblem::CandidateInvalid)
                    .with_alias(&alias)
                    .caused_by(error.outcome())));
            }
        };
        let binding = host
            .recognition_packages
            .get(&alias)
            .map(|path| crate::fact_refresh::read_binding(&alias, path));
        let seed = host.policy_inputs.as_ref().and_then(|inputs| {
            inputs
                .instance_seeds()
                .find(|instance| instance.instance_id == alias)
                .cloned()
        });
        let new_game = match &seed {
            Some(seed) => {
                let played = lock(&self.policy_inputs, HostLocation::ApplyInstanceChange)?
                    .as_ref()
                    .is_some_and(|inputs| {
                        inputs
                            .instance_identities()
                            .any(|identity| identity.game_id == seed.game_id)
                    });
                (!played).then(|| seed.game_id.clone())
            }
            None => None,
        };
        Ok(Ok(AddPlan {
            candidate,
            host,
            alias,
            instance_id,
            device,
            staged,
            registered,
            record,
            binding,
            registry,
            seed,
            new_game,
            handset,
        }))
    }

    /// Whether `device` is the id of a registered handset that keys its own device: the smallest of the
    /// handsets on it, or one alone.
    fn keys_a_handsets_device(&self, device: InstanceId) -> RuntimeHostResult<bool> {
        let handset = lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .get(&device)
        .is_some_and(|instance| instance.handset_system().is_some());
        Ok(handset && self.device_key(device) == device)
    }

    /// Module documentation ("A handset that joins others on their device"): the last refusal of
    /// `plan`, whose device's admission guard the caller holds (`admission`): the device is not free
    /// (`HostShared::device_in_use`), it is held for a member's close not confirmed yet
    /// (`HostShared::unconfirmed_close_on_device`), or a session kept there cannot be closed. The device
    /// is judged
    /// once more after the closes, whose leases ended there. `None`: the device is free, and stays so
    /// while the guard is held.
    fn free_device_to_join(
        &self,
        plan: &AddPlan,
        links: &EventLinksDraft,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<InstanceChangeRefusal>, RequestFailure> {
        let members = self.members_on_device(plan.device)?;
        if let Some(refused) = self.device_in_use(&plan.alias, &members, admission)? {
            return Ok(Some(refused));
        }
        if let Some(refused) = self.unconfirmed_close_on_device(&plan.alias, &members)? {
            return Ok(Some(refused));
        }
        if let Some(refused) = self.close_kept_sessions(&plan.alias, &members, links, admission)? {
            return Ok(Some(refused));
        }
        self.device_in_use(&plan.alias, &members, admission)
    }

    /// The records of an apply (module documentation), in the start's order; every failure is
    /// the Runtime's own. The pause's own step holds the alias in the pause table too, as the
    /// start's hold does: no instance of that alias is registered yet.
    fn record_added_instance(
        &self,
        plan: &AddPlan,
        facts: AppliedConfigFacts,
        notes: &[RestoreNote],
    ) -> Result<(), RequestFailure> {
        let reason = super::start_pause::instance_added()?;
        if !self.hold_named_instance_pause_at_start(&plan.alias, &reason)? {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::SchedulingPauseStateInvalid,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Paused)?;
        self.record_start_pause_applied(&[plan.instance_id])?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Applied)?;
        super::lifecycle::append_instance_binding_event(
            &self.ledger,
            &self.events,
            &plan.registered,
        )?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Bound)?;
        self.record_applied_config(facts, notes)?;
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Configured)?;
        Ok(())
    }

    /// The memory of an apply (module documentation), each by the start's step for one instance;
    /// every failure is the Runtime's own. Lock order: the policy's lock first, as an evaluation
    /// takes it before the fact gate; under it, one after the other and each let go before the
    /// next, the seeds' publications (the fact gate's chain), the registration (the policy inputs,
    /// then the registered set), the configuration in effect (its own lock and its readers' leaf
    /// locks) and the withholding (the availability gate's chain). Workflow #513 B1-H1 fix round
    /// 1: then, the policy's lock let go, a handset's device-state step: the configuration in
    /// effect's lock, then the device-state machine's, each let go before the next, under the
    /// configuration's gate the apply holds. No lock is taken under either (the machine's is held
    /// only while the sampler's thread is spawned), so no path can take them the other way round.
    fn admit_added_instance(
        &self,
        plan: AddPlan,
        checked: CheckedCandidate,
    ) -> RuntimeHostResult<()> {
        let AddPlan {
            host,
            alias,
            instance_id,
            device,
            staged,
            registered,
            record,
            binding,
            registry,
            seed,
            new_game,
            handset,
            ..
        } = plan;
        let device_self_checked = registered.device_self_checked();
        let shared = self
            .own_handle
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::InstanceWorkerSpawnFailed,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        // Workflow #513 B1-3a (the coordinator's ruling 77): an id a removal retired opens its
        // device again, as a start of the file holds no such mark; the scheduler's lock alone,
        // before the instance is registered. Since 0.12.197: and a handset that joins others is keyed
        // to their device there.
        {
            let mut scheduler = lock(&self.scheduler, HostLocation::ApplyInstanceChange)?;
            scheduler.reopen_device(instance_id);
            scheduler
                .join_device(instance_id, device)
                .map_err(|error| {
                    RuntimeHostError::scheduler(HostLocation::ApplyInstanceChange, &error)
                        .into_fatal()
                })?;
        }
        {
            // The coordinator's ruling: an evaluation sees all of the instance or none of it.
            let mut policy = lock(self.policy()?, HostLocation::ApplyInstanceChange)?;
            if let Some(seed) = &seed {
                self.seed_policy_instance_facts_with(seed, device_self_checked)?;
                self.seed_application_update_fact_of(&alias)?;
                self.seed_maintenance_fact_of(&alias)?;
            }
            self.admit_instance_live(
                &mut policy,
                registered,
                record,
                staged,
                registry.as_ref(),
                host.policy_inputs.clone(),
            )?;
            self.take_applied_config(checked.over, &alias)?;
            // Paused, so not prepared: a device instance's availability is withheld as at a
            // start, and a person's resume reconnects and self-checks it.
            if device_self_checked {
                self.withhold_policy_instance_availability(instance_id)?;
            }
        }
        // Workflow #513 B1-H1 fix round 1 (the coordinator's ruling 56): a bound Android handset
        // joins the device-state machine as soon as the policy's lock is let go, before anything
        // else of the apply and before its worker starts, so a person's direct run on it meets
        // the start gate from the first. Only the configuration in effect's lock and the
        // machine's are taken, one after the other (the first handset starts the sampler, whose
        // first sample is one interval later); nothing reaches the device. The device-link watch
        // takes it in once the configuration's gate is let go.
        if handset == Some(DeviceSystem::Android) {
            super::device_state::add_handset(&shared, instance_id, &alias)?;
        }
        self.load_person_wait_of(instance_id, &alias)?;
        lock(self.monitor_registry()?, HostLocation::ApplyInstanceChange)?.allow_alias(&alias)?;
        super::host_claims::spawn_added_instance_worker(&shared, instance_id, &alias)?;
        if let Some(binding) = binding {
            self.insert_fact_refresh_binding(alias.clone(), binding)?;
        }
        self.hand_over_owned_images_of_registered()?;
        if let Some(game) = new_game {
            self.admit_game_packages_after_change(&shared, alias, game)?;
        }
        #[cfg(test)]
        self.stop_apply_after_for_test(ApplyStep::Admitted)?;
        Ok(())
    }

    /// Workflow #513 B1-H1 (module documentation): the bound Android handset `instance_id`
    /// (`alias`), already in the device-state machine (fix round 1, the coordinator's ruling 56:
    /// `admit_added_instance`), joins the device-link watch's machine; every failure returned is
    /// the Runtime's own.
    fn join_added_handset(&self, instance_id: InstanceId, alias: &str) -> RuntimeHostResult<()> {
        let shared = self
            .own_handle
            .get()
            .and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::RuntimeComponentNotPrepared,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        super::device_link::add_handset(&shared, instance_id, alias)
    }

    /// The process images every registered instance runs as, handed over again as the start
    /// hands them over (#503 NOISE-A).
    pub(super) fn hand_over_owned_images_of_registered(&self) -> RuntimeHostResult<()> {
        let aliases = lock(
            &self.registered_instances,
            HostLocation::ApplyInstanceChange,
        )?
        .values()
        .map(|instance| instance.instance_alias.clone())
        .collect::<Vec<_>>();
        let execution = self.execution()?;
        let resolved = aliases
            .iter()
            .filter_map(|alias| execution.resolve(alias).ok())
            .collect::<Vec<_>>();
        lock(&self.performance, HostLocation::ApplyInstanceChange)?
            .hand_over_owned_images(crate::performance::owned_process_images(&resolved));
        Ok(())
    }

    /// The task package admission after start (the same function) of the packages of
    /// `game`, which no instance ran before `alias` was added, in the background once a check of
    /// the scheduler workbench composed with `alias`: while no check does (a game root that does
    /// not compose), the thread waits, waking every tick, until one does or the Runtime stops;
    /// the shutdown joins it. Nothing in configured mode, whose bindings the admission after start
    /// admitted.
    fn admit_game_packages_after_change(
        &self,
        shared: &Arc<HostShared>,
        alias: String,
        game: String,
    ) -> RuntimeHostResult<()> {
        if self.standard_packs.schedule.is_none() {
            return Ok(());
        }
        let admission_shared = Arc::clone(shared);
        let thread = thread::Builder::new()
            .name("actingcommand-runtime-pack-admission".to_string())
            .spawn(move || {
                let result = admission_shared
                    .await_composed_game_packages(&alias, &game)
                    .and_then(|paths| match paths {
                        Some(paths) => admission_shared.check_pack_admission_of(paths),
                        None => Ok(()),
                    });
                if let Err(error) = &result {
                    admission_shared.fatal.mark(error.clone())?;
                }
                result
            })
            .map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::RuntimePackAdmissionSpawnFailed,
                    HostLocation::ApplyInstanceChange,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        lock(
            &self.instance_change_admissions,
            HostLocation::ApplyInstanceChange,
        )?
        .push(thread);
        Ok(())
    }

    /// Joins the admissions of the games applied instances brought; each ends with the shutdown
    /// request. The first failure is returned, every thread joined.
    pub(super) fn join_instance_change_admissions(&self) -> RuntimeHostResult<()> {
        let threads = std::mem::take(&mut *lock(
            &self.instance_change_admissions,
            HostLocation::JoinRuntimePackAdmission,
        )?);
        let mut failure = None;
        for thread in threads {
            if let Err(error) =
                join_runtime_thread(Some(thread), HostLocation::JoinRuntimePackAdmission)
                && failure.is_none()
            {
                failure = Some(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Tests: the apply stops after `step` when a test armed it, as a Runtime that ends there.
    #[cfg(test)]
    pub(super) fn stop_apply_after_for_test(&self, step: ApplyStep) -> RuntimeHostResult<()> {
        if *lock(
            &self.instance_change_stop_for_test,
            HostLocation::ApplyInstanceChange,
        )? == Some(step)
        {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::InstanceChangeStoppedForTest,
                HostLocation::ApplyInstanceChange,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(())
    }
}

/// The registration a change gives the instance `instance_id` (`alias`), as the start registers it: the
/// one the daemon's reader handed over, or, of an entry bound by discovery, the one the start's own
/// resolution completes from one run of the backend table's discovery. `discovery_failed` when the
/// discovery fails, its code the cause, or as the start refuses the entry; `candidate_invalid` for a
/// registration of another instance. Nothing is written or registered.
pub(super) fn resolved_registration(
    registry: &dyn crate::InstanceRegistry,
    alias: &str,
    instance_id: InstanceId,
    registration: AddedInstance,
) -> Result<crate::InstanceSpec, InstanceChangeRefusal> {
    let spec = match registration {
        AddedInstance::Registered(spec) => spec,
        AddedInstance::Deferred(deferred) => {
            let report = registry.discover_for_change().map_err(|failure| {
                refusal(InstanceChangeProblem::DiscoveryFailed)
                    .with_alias(alias)
                    .caused_by(Outcome::relayed(failure.code))
            })?;
            deferred.resolve(&report)?
        }
    };
    if spec.alias() != alias || spec.instance_id() != instance_id {
        return Err(refusal(InstanceChangeProblem::CandidateInvalid).with_alias(alias));
    }
    Ok(spec)
}

/// The instance table's record of the added instance `registered`, by the start's own
/// resolution of each setting against the registered instances and its own record of one
/// instance, from what a start of the file hands the host (`host`): a start's refusal of a
/// setting (a startup package or an emulator start of an instance that is no device) is the
/// error. Workflow #513 B1-4: a changed instance's record is resolved so too.
pub(super) fn added_instance_record(
    host: &RuntimeHostConfig,
    registered: &RegisteredInstance,
) -> RuntimeHostResult<instance_table::InstanceRecord> {
    let alias = &registered.instance_alias;
    let one = BTreeMap::from([(registered.instance_id(), registered.clone())]);
    let startup_packages = super::startup_package::resolve_startup_packages(
        &host
            .startup_packages
            .iter()
            .filter(|(configured, _)| *configured == alias)
            .map(|(configured, request)| (configured.clone(), request.clone()))
            .collect(),
        &one,
    )?;
    let emulator_autostart = super::emulator_autostart::resolve_emulator_autostart(
        &host
            .emulator_autostart
            .iter()
            .filter(|configured| *configured == alias)
            .cloned()
            .collect::<Vec<_>>(),
        &one,
    )?;
    let stuck_recovery = super::recovery_ladder::resolve_stuck_recovery(
        &host
            .stuck_recovery
            .iter()
            .filter(|(configured, _)| *configured == alias)
            .map(|(configured, settings)| (configured.clone(), *settings))
            .collect(),
        &one,
    )?;
    let settings = instance_table::StartInstanceSettings {
        file_positions: instance_table::file_positions(
            &host.instance_order,
            &host.emulator_autostart,
            &one,
        ),
        startup_packages,
        emulator_autostart,
        stuck_recovery,
        resource_packages: &host.resource_packages,
        device_keys: &host.device_keys,
        device_group_names: &host.device_group_names,
        start_paused: &host.start_paused,
    };
    Ok(settings.record_of(registered))
}

/// Workflow #513 B1-1b, tests only: arms an apply's stop.
#[cfg(test)]
impl RuntimeHost {
    /// The next apply of a change of an instance stops after `step` (none: it does not stop), as
    /// a Runtime that ends there: its failure is the Runtime's own, and the Runtime is halted.
    pub(crate) fn stop_apply_after_for_test(
        &self,
        step: Option<ApplyStep>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::ApplyInstanceChange)?;
        *lock(
            &shared.instance_change_stop_for_test,
            HostLocation::ApplyInstanceChange,
        )? = step;
        Ok(())
    }

    /// The background admissions of the games applied instances brought: how many there are and
    /// how many of them have ended.
    pub(crate) fn instance_change_admissions_for_test(&self) -> RuntimeHostResult<(usize, usize)> {
        let shared = self.shared_ref(HostLocation::JoinRuntimePackAdmission)?;
        let threads = lock(
            &shared.instance_change_admissions,
            HostLocation::JoinRuntimePackAdmission,
        )?;
        Ok((
            threads.len(),
            threads.iter().filter(|thread| thread.is_finished()).count(),
        ))
    }

    /// Joins those admissions, each within `wait`: the first one's failure, or a lock poison
    /// error for one that panicked or did not end within `wait`.
    pub(crate) fn join_instance_change_admissions_for_test(
        &self,
        wait: std::time::Duration,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::JoinRuntimePackAdmission)?;
        let threads = std::mem::take(&mut *lock(
            &shared.instance_change_admissions,
            HostLocation::JoinRuntimePackAdmission,
        )?);
        let count = threads.len();
        let (sender, ended) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for thread in threads {
                if sender.send(thread.join()).is_err() {
                    break;
                }
            }
        });
        for _ in 0..count {
            match ended.recv_timeout(wait) {
                Ok(Ok(result)) => result?,
                Ok(Err(_)) | Err(_) => {
                    return Err(lock_poison_error(HostLocation::JoinRuntimePackAdmission));
                }
            }
        }
        Ok(())
    }
}
