// SPDX-License-Identifier: AGPL-3.0-only

use super::entry_blocks::{EntryRule, EntrySettlement};
use super::*;
use crate::codes::HostCode;
use crate::codes::HostLocation;
use crate::failure_identity::identifier_text;
use crate::failure_pacing::PacingRule;
use crate::policy_control::{ConditionDecision, ConditionRule, PolicyValueRecord};
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CauseRelation, Code, CodeStr, Location, Outcome};

#[derive(Clone, Copy)]
pub(super) enum PolicyOutcomeCacheUpdate<'a> {
    #[cfg(test)]
    Retain,
    Commit(Option<&'a AuthoritativeSchedulingOutcome>),
    Clear(&'a PolicyRunContext),
}

/// #503 PACE (register §1.545, ruling 1): which live settlement a scheduled run's record comes
/// from: its run's own, which its pair's pacing reads, or the interrupted settlement of a run the
/// Runtime's stop refused, which leaves the pair as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettledBy {
    Run,
    Interruption,
}

impl HostShared {
    pub(super) fn reconcile_pending_policy_settlements(&self) -> RuntimeHostResult<()> {
        let result: RuntimeHostResult<()> = (|| {
            let _gate = lock(
                &self.policy_outcome_gate,
                HostLocation::ReconcilePolicySettlements,
            )?;
            // Workflow #386 SR-2b-1: the `scheduling.rerun` values in effect, read before the
            // policy is locked, as the live settlement reads them.
            let rule = self.rerun_condition_rule()?;
            let mut policy = lock(self.policy()?, HostLocation::ReconcilePolicySettlements)?;
            // Workflow #427-A: an abandoned lane whose run is settled already frees its instance.
            self.forget_settled_abandoned_policy_runs(&policy)?;
            let missing_outcomes = policy
                .pending_dispatch_outcomes()
                .into_iter()
                .collect::<BTreeSet<_>>();
            let mut pending = policy.pending_dispatch_completions();
            pending.extend(missing_outcomes.iter().cloned());
            if pending.is_empty() {
                return Ok(());
            }
            // Workflow #427-A fix 1 (review M1): an abandoned lane whose lease ended is settled
            // online by the start's rule, so its instance is not held until a restart. Fix 2
            // (re-review M-1): as at start, a lease that already ended gets no release; the run
            // is settled from that end (`ended_without_release`).
            let (recovered, ended_without_release) =
                self.recover_abandoned_policy_runs(&policy, &missing_outcomes)?;
            let mut eligible =
                self.inactive_policy_settlements(&policy, &pending, &missing_outcomes)?;
            for decision_id in recovered {
                if !eligible.contains(&decision_id) {
                    eligible.push(decision_id);
                }
            }
            if eligible.is_empty() {
                return Ok(());
            }
            // #419 LN-WS-F (R1): a settlement whose read the writer did not answer in time, or
            // stopped at its budget, did nothing; it and the settlements not read after it stay
            // pending and are read again at the next tick (fix round 1, review L1). The skip is
            // said in the daemon's log.
            let skipped = reconcile_scheduled_policy_outcomes_for(
                &mut policy,
                &self.ledger,
                eligible
                    .iter()
                    .filter(|id| missing_outcomes.contains(*id))
                    .cloned()
                    .collect(),
                &ended_without_release,
                None,
                &rule,
            )?;
            if let Some(error) = &skipped {
                self.fatal.report_skipped(&error.outcome());
            }
            let pending_completions = policy
                .pending_dispatch_completions()
                .into_iter()
                .collect::<BTreeSet<_>>();
            let reconciled = eligible.clone();
            let mut settled = false;
            for decision_id in eligible {
                if pending_completions.contains(&decision_id) {
                    let execution = policy.execution_data(&decision_id)?;
                    policy.completion_data(&decision_id)?;
                    let completion = self
                        .ledger
                        .reconcile_scheduled_policy_settlement(
                            execution,
                            policy.dispatch_intent_sequence(&decision_id),
                        )
                        .map_err(|error| {
                            ledger_error_caused_by(HostLocation::ReconcilePolicySettlements, &error)
                        })?;
                    policy
                        .complete_dispatch(&decision_id, &completion)
                        .map_err(RuntimeHostError::into_fatal)?;
                }
                if !policy.dispatch_needs_completion(&decision_id)? {
                    lock(
                        &self.policy_dispatch_clocks,
                        HostLocation::ClearReconciledPolicyClock,
                    )?
                    .remove(&decision_id);
                    settled = true;
                }
            }
            if settled {
                // Incident 12-27 (`contracts/ledger-observer.md` §9.1): these reads come after the
                // settlements' writes, so they wait for a busy writer; the reads before those writes
                // keep the reply limit, by which this tick ends and the next one reads again.
                let recovered = {
                    let _waits = self.ledger.waive_reply_limit_on_this_thread();
                    recover_authoritative_policy_outcomes(&policy, &self.ledger)?
                };
                *lock(
                    &self.authoritative_policy_outcomes,
                    HostLocation::RecoverOnlinePolicyOutcomes,
                )? = recovered;
            }
            // Workflow #427-A: an abandoned lane (a worker panic, a failed settlement) whose run
            // this reconciliation settled frees its instance.
            self.forget_settled_abandoned_policy_runs(&policy)?;
            self.record_policy_values(&mut policy)?;
            // Reconciled settlements carry their four settlement facts too (Workflow #308
            // slice 5b).
            let mut settlements = Vec::new();
            for decision_id in &reconciled {
                if let Some(settlement) = policy.latest_settlement_for_decision(decision_id)? {
                    settlements.push(settlement);
                }
            }
            drop(policy);
            for settlement in &settlements {
                self.record_policy_settlement_facts(settlement)?;
            }
            Ok(())
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Workflow #369 E3 (coordinator ruling on #670 review H-1, model C1): at start, a scheduled
    /// run whose dispatch has no outcome and whose granted lease has no run-linked
    /// `lease.released` and did not otherwise end gets its missing release, when the run started
    /// (it has a task fact) or its dispatch is a scheduled one (#670 ruling 1). That covers a run
    /// cut between its task terminal and its release, one cut mid-run (a reboot or a killed
    /// process), and a scheduled dispatch cut before its run's first task event. A lease that
    /// already ended gets no release: one a transfer handed on (its new holder owns it, #670
    /// ruling 2), one that expired (#670 ruling 3), one an expiry handed on to a waiting claim
    /// (the transfer and the expiry are one end, at the earlier; final review M-2), and one
    /// released without run links (the host's close; final review). Such a run is returned with
    /// the time its lease ended, and the reconciliation settles it once, from its terminal when
    /// it has one, otherwise as interrupted from that time. The recovered release is run-linked,
    /// under the grant's request, correlation and causation, with effect `not_performed` (a
    /// run's own release is under its task request), and `policy_settlement_release_recovered`
    /// is recorded once under the same links at Info.
    /// `reconcile_policy_dispatches` then settles the run once, from its terminal when it has
    /// one (coordinator ruling on #670's open case), otherwise as interrupted, which closes the
    /// dispatch; a later start finds the release and writes nothing more. `registered` is the
    /// start's instance set (a run of an instance no longer registered is left as it is, and
    /// `record_open_scheduled_dispatches` records it); `scheduled_procedures` the procedure refs
    /// of the scheduled procedures, matched by the dispatch's task in its pinned catalog.
    pub(super) fn recover_unreleased_policy_runs(
        &self,
        policy: &PolicyHost,
        registered: &BTreeMap<InstanceId, RegisteredInstance>,
        scheduled_procedures: &BTreeSet<String>,
    ) -> RuntimeHostResult<BTreeMap<String, u64>> {
        const OPERATION: HostLocation = HostLocation::RecoverUnreleasedPolicyRuns;
        let mut ended_without_release = BTreeMap::new();
        let pending = policy.pending_dispatch_outcomes();
        if pending.is_empty() {
            return Ok(ended_without_release);
        }
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?;
        // #419 LN-WS-F (fix round 1): the start's reads stay fatal (`SettlementRead::Fatal`).
        // Incident 12-27: each dispatch's intent is read from the sequence the dispatch journal
        // holds, as the settlement and the online recovery read it; no read here walks a history.
        for decision_id in pending {
            let intent = policy_dispatch_intent(
                &self.ledger,
                SettlementRead::Fatal,
                &decision_id,
                policy.dispatch_intent_sequence(&decision_id),
                through,
                OPERATION,
            )?;
            let links = intent.links();
            let (
                Some(instance_id),
                Some(request_id),
                Some(correlation_id),
                Some(task_id),
                Some(run_id),
            ) = (
                links.instance_id(),
                links.request_id(),
                links.correlation_id(),
                links.task_id(),
                links.run_id(),
            )
            else {
                continue;
            };
            let grants = linked_policy_run_events(
                &self.ledger,
                SettlementRead::Fatal,
                EventQuery {
                    to_sequence: Some(through),
                    event_type: Some(EventType::LeaseGranted),
                    instance_id: Some(*instance_id),
                    request_id: Some(*request_id),
                    correlation_id: Some(*correlation_id),
                    task_id: Some(*task_id),
                    run_id: Some(*run_id),
                    ..EventQuery::default()
                },
                through,
                2,
                OPERATION,
                |event| {
                    event.event_type() == EventType::LeaseGranted
                        && event.links().instance_id() == Some(instance_id)
                        && event.links().request_id() == Some(request_id)
                        && event.links().correlation_id() == Some(correlation_id)
                        && event.links().task_id() == Some(task_id)
                        && event.links().run_id() == Some(run_id)
                },
            )?;
            // Anything but one grant is the reconciliation's to report.
            let [grant] = grants.as_slice() else {
                continue;
            };
            let Some(lease_id) = grant.links().lease_id() else {
                continue;
            };
            // LN-5 (#422, LEAN-L §3.3): the lease's records, and below the run's, are read from
            // the store page by page through `through`.
            let lease_events = crate::recovery_read::read_pages(
                &self.ledger,
                &EventQuery {
                    to_sequence: Some(through),
                    lease_id: Some(*lease_id),
                    ..EventQuery::default()
                },
                through,
                self.ledger.history_page_events(),
            )
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?;
            // Only a run-linked release is the run's (#670 final review).
            if lease_events.iter().any(|event| {
                run_lease_release_matches(
                    event,
                    instance_id,
                    correlation_id,
                    task_id,
                    run_id,
                    lease_id,
                )
            }) {
                continue;
            }
            // How the lease ended without a run-linked release, if it did: its expiry, a release
            // without run links (the host's close), or (a transfer is not linked to the lease
            // it hands on, #670 ruling 2) a transfer found on the instance by its
            // `from_lease_id`.
            let mut lease_ends = lease_events
                .into_iter()
                .filter(|event| {
                    event.links().lease_id() == Some(lease_id)
                        && (event.event_type() == EventType::LeaseExpired
                            || (event.event_type() == EventType::LeaseReleased
                                && event.links().instance_id() == Some(instance_id)
                                && event.links().run_id().is_none()))
                })
                .collect::<Vec<_>>();
            lease_ends.extend(lease_transfers_from(
                &self.ledger,
                SettlementRead::Fatal,
                (grant.sequence(), through),
                instance_id,
                lease_id,
                2,
            )?);
            // #670 ruling 1: a run that never started (no task fact under its run id) is closed
            // only when its dispatch is a scheduled one (its task's procedure ref in its pinned
            // catalog is a scheduled procedure's, which a package rebind does not change; final
            // review); a client run's dispatch keeps waiting for its late outcome.
            let scheduled =
                scheduled_procedures.contains(&policy.dispatch_procedure_ref(&decision_id)?);
            let run_started = crate::recovery_read::read_pages(
                &self.ledger,
                &EventQuery {
                    to_sequence: Some(through),
                    run_id: Some(*run_id),
                    ..EventQuery::default()
                },
                through,
                self.ledger.history_page_events(),
            )
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?
            .iter()
            .any(|event| {
                matches!(
                    event.payload(),
                    EventPayload::Task(TaskPayload::Semantic(_))
                )
            });
            if !(run_started || scheduled) {
                continue;
            }
            // #670 rulings 2 and 3 and final review M-2: a lease that already ended gets no
            // release; the reconciliation settles the run once as interrupted, timed from that
            // end. A lease that ended in more than one way is left as it is (and recorded).
            if !lease_ends.is_empty() {
                if let Some(end) = single_lease_end(&lease_ends) {
                    ended_without_release.insert(decision_id.clone(), end.timestamp_unix_ms());
                }
                continue;
            }
            // The start's own instances: the host's registry is filled after the reconciliation.
            let Some(audit) = registered
                .get(instance_id)
                .map(|instance| audit_endpoint(instance.audit_endpoint()))
            else {
                continue;
            };
            let request = super::contained_task::recovery_request_identity(
                *request_id,
                *correlation_id,
                grant.links().causation_id(),
                self.runtime_clock_sample()?.unix_ms,
            )
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PolicyRunRecoveryIdentityInvalid,
                    OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let validated = request.validate().map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::PolicyRunRecoveryIdentityInvalid,
                    OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let run_links = |action_id| {
                validated.contained_task_recovery_event_links(
                    *instance_id,
                    Some(*lease_id),
                    *task_id,
                    *run_id,
                    Some(action_id),
                )
            };
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
                run_links(self.events.action_id()?),
                LeasePayloadDraft::released(
                    EventAction::LeaseRelease,
                    EffectDisposition::NotPerformed,
                    audit,
                ),
            )?;
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                run_links(self.events.action_id()?),
                // Ledger revision 3: the record's outcome names the run it settles; the former
                // `code=` message is not recorded.
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    Outcome::new(HostCode::PolicySettlementReleaseRecovered)
                        .operation(OPERATION)
                        .instance_id(identifier_text(instance_id))
                        .lease_id(identifier_text(lease_id))
                        .task_id(identifier_text(task_id)),
                    DiagnosticDetailDraft::new(
                        "policy_settlement",
                        RuntimeLifecycleFailureStage::PolicyInitialization.location(),
                        "runtime_host",
                        OPERATION.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )?;
        }
        Ok(ended_without_release)
    }

    /// Workflow #369 E3 (#670 final review, Fail Loud): after the start's reconciliation, every
    /// scheduled dispatch (its task's procedure ref in its pinned catalog is a scheduled
    /// procedure's) still without an outcome is recorded once at Warning,
    /// `policy_settlement_dispatch_left_open`, under its run's links. None is expected: the start
    /// settles every scheduled dispatch it can, and one it cannot (a run of an instance no longer
    /// registered, a lease that ended in more than one way) is recorded, never left silently.
    pub(super) fn record_open_scheduled_dispatches(
        &self,
        policy: &PolicyHost,
        scheduled_procedures: &BTreeSet<String>,
    ) -> RuntimeHostResult<()> {
        const OPERATION: HostLocation = HostLocation::RecordOpenScheduledDispatches;
        let pending = policy.pending_dispatch_outcomes();
        if pending.is_empty() {
            return Ok(());
        }
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?;
        for decision_id in pending {
            if !scheduled_procedures.contains(&policy.dispatch_procedure_ref(&decision_id)?) {
                continue;
            }
            self.record_scheduled_dispatch_diagnostic(
                &decision_id,
                policy.dispatch_intent_sequence(&decision_id),
                through,
                OPERATION,
                |_| {
                    Ok((
                        EventSeverity::Warning,
                        Outcome::new(HostCode::PolicySettlementDispatchLeftOpen),
                    ))
                },
            )?;
        }
        Ok(())
    }

    /// Workflow #369 E3 (coordinator ruling on #670, safety net): each dispatch the start could
    /// not settle is recorded once at Error, `policy_settlement_dispatch_unsettled`, naming the
    /// run (its links) and the refusal (`failure_code`), and its instance is paused with that
    /// code as the reason, unless it is paused already, so no new dispatch meets the open one.
    /// A person or an agent lifts the pause after looking. A run of an instance no longer
    /// registered is only recorded.
    ///
    /// UNSET-1 (0.12.28; production 10-29 05:24): the refusal is not persisted, so every later
    /// start refuses the same dispatch again. Only the first start that meets it holds its
    /// instance: before recording, the run's own records are read once, by its links
    /// ([`Self::unsettled_dispatch_recorded_before`]). A run that already holds a
    /// `policy_settlement_dispatch_unsettled` record was held once and looked at; it is recorded
    /// at Warning, `policy_settlement_dispatch_left_open` with the same `failure_code`, and its
    /// instance is not paused again (a pause still in place stays as it is). A read the writer
    /// did not answer in time, or stopped at its budget, holds as before: the Error carries that
    /// read's failure as a `note` link. Any other read failure fails the start, as the start's
    /// other reads of the run do.
    pub(super) fn hold_unsettled_dispatches(
        &self,
        unsettled: &[UnsettledDispatch],
    ) -> RuntimeHostResult<()> {
        const OPERATION: HostLocation = HostLocation::HoldUnsettledDispatches;
        if unsettled.is_empty() {
            return Ok(());
        }
        // Incident 12-27: as in the whole start, these reads wait for a busy writer, except the read
        // of the run's earlier records below, whose failure is an answer of its own.
        let mut waiver = Some(self.ledger.waive_reply_limit());
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?;
        let reason = HostCode::PolicySettlementDispatchUnsettled.code();
        for dispatch in unsettled {
            // The refusal's code is the outcome's `failure_code`; a spelling the catalog does
            // not register stays visible as its `caused_by` link instead.
            let refusal = |outcome: Outcome| match Code::relayed(dispatch.cause) {
                Some(cause) => outcome.failure_code(cause),
                None => outcome.caused_by(Outcome::relayed(dispatch.cause)),
            };
            let mut hold = true;
            let instance_id = self.record_scheduled_dispatch_diagnostic(
                &dispatch.decision_id,
                dispatch.intent_sequence,
                through,
                OPERATION,
                |links| {
                    drop(waiver.take());
                    let recorded = self.unsettled_dispatch_recorded_before(links, through);
                    waiver = Some(self.ledger.waive_reply_limit());
                    match recorded {
                        Ok(true) => {
                            hold = false;
                            Ok((
                                EventSeverity::Warning,
                                refusal(Outcome::new(HostCode::PolicySettlementDispatchLeftOpen)),
                            ))
                        }
                        Ok(false) => Ok((EventSeverity::Error, refusal(Outcome::new(reason)))),
                        // #419 LN-WS-F (R1): a read the writer did not answer in time, or stopped
                        // at its budget, is a request error with the ledger's code; it holds as
                        // before.
                        Err(read) if !read.is_fatal() => Ok((
                            EventSeverity::Error,
                            refusal(Outcome::new(reason)).link(CauseRelation::Note, read.outcome()),
                        )),
                        Err(read) => Err(read),
                    }
                },
            )?;
            if !hold {
                continue;
            }
            let alias = lock(
                &self.registered_instances,
                HostLocation::ReadUnsettledDispatchInstance,
            )?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone());
            if let Some(alias) = alias {
                self.hold_instance_pause_at_start(&alias, reason)?;
            }
        }
        Ok(())
    }

    /// UNSET-2 (register §1.296; the coordinator's ruling of 11-10): each dispatch this start
    /// settled although an earlier start refused its settlement (`settled_late`) is recorded once
    /// at Info, `policy_settlement_dispatch_closed`, under its run's links: this start's
    /// settlement (operation `reconcile_policy_outcomes`) closed it, and the earlier refusal's
    /// code is its `failure_code`; when that earlier record named its refusal by an unregistered
    /// spelling, the earlier record's outcome is a `note` link instead. The dispatch itself is
    /// closed by the settlement's own records (`policy.execution_recorded`,
    /// `policy.dispatch_completed`), written before this one; a later start finds it settled and
    /// writes nothing more for it. Fix round 1: a start that completes a late settlement whose
    /// execution record a cut start wrote records it too (`reconcile_policy_dispatches`); a stop
    /// between the completion and this record leaves it unwritten, and no later start writes it:
    /// the settlement and the completion are the lasting records.
    pub(super) fn record_late_settlements(
        &self,
        settled_late: &[LateSettlement],
    ) -> RuntimeHostResult<()> {
        const OPERATION: HostLocation = HostLocation::ReconcilePolicyOutcomes;
        if settled_late.is_empty() {
            return Ok(());
        }
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_error_caused_by(OPERATION, &error))?;
        for late in settled_late {
            let earlier = late
                .refusal
                .value("failure_code")
                .cloned()
                .and_then(|value| serde_json::from_value::<CodeStr>(value).ok())
                .and_then(|code| code.registered());
            self.record_scheduled_dispatch_diagnostic(
                &late.decision_id,
                late.intent_sequence,
                through,
                OPERATION,
                |_| {
                    let closed = Outcome::new(HostCode::PolicySettlementDispatchClosed);
                    Ok((
                        EventSeverity::Info,
                        match earlier {
                            Some(code) => closed.failure_code(code),
                            None => closed.link(CauseRelation::Note, late.refusal.clone()),
                        },
                    ))
                },
            )?;
        }
        Ok(())
    }

    /// Records the outcome `decide` gives, once at the severity it gives, under the run links of
    /// the dispatch `decision_id` (with its lease when it has one grant), adding the operation and
    /// the run's instance, task and lease (ledger revision 3); returns the run's instance.
    /// `decide` receives the links of the dispatch's intent (UNSET-1: the unsettled dispatch's
    /// record depends on the run's earlier records). Incident 12-27: the intent is read from
    /// `intent_sequence`, the sequence the dispatch journal held for it when the start met the
    /// dispatch.
    fn record_scheduled_dispatch_diagnostic(
        &self,
        decision_id: &str,
        intent_sequence: Option<u64>,
        through: u64,
        operation: impl Into<Location>,
        decide: impl FnOnce(
            &actingcommand_contract::EventLinks,
        ) -> RuntimeHostResult<(EventSeverity, Outcome)>,
    ) -> RuntimeHostResult<InstanceId> {
        let operation: Location = operation.into();
        const OPERATION: HostLocation = HostLocation::RecordScheduledDispatchDiagnostic;
        // #419 LN-WS-F (fix round 1): a start's reads, after its settlements, stay fatal.
        let intent = policy_dispatch_intent(
            &self.ledger,
            SettlementRead::Fatal,
            decision_id,
            intent_sequence,
            through,
            operation,
        )?;
        let links = intent.links();
        let (
            Some(instance_id),
            Some(request_id),
            Some(correlation_id),
            Some(task_id),
            Some(run_id),
        ) = (
            links.instance_id(),
            links.request_id(),
            links.correlation_id(),
            links.task_id(),
            links.run_id(),
        )
        else {
            return Err(policy_admission_fatal(
                HostCode::PolicyRunIdentityMissing,
                OPERATION,
            ));
        };
        let grants = linked_policy_run_events(
            &self.ledger,
            SettlementRead::Fatal,
            EventQuery {
                to_sequence: Some(through),
                event_type: Some(EventType::LeaseGranted),
                instance_id: Some(*instance_id),
                request_id: Some(*request_id),
                correlation_id: Some(*correlation_id),
                task_id: Some(*task_id),
                run_id: Some(*run_id),
                ..EventQuery::default()
            },
            through,
            2,
            OPERATION,
            |event| {
                event.event_type() == EventType::LeaseGranted
                    && event.links().instance_id() == Some(instance_id)
                    && event.links().request_id() == Some(request_id)
                    && event.links().correlation_id() == Some(correlation_id)
                    && event.links().task_id() == Some(task_id)
                    && event.links().run_id() == Some(run_id)
            },
        )?;
        let lease_id = match grants.as_slice() {
            [grant] => grant.links().lease_id().copied(),
            _ => None,
        };
        let (severity, outcome) = decide(links)?;
        let outcome = outcome
            .operation(operation)
            .instance_id(identifier_text(instance_id))
            .task_id(identifier_text(task_id));
        let outcome = match &lease_id {
            Some(lease_id) => outcome.lease_id(identifier_text(lease_id)),
            None => outcome,
        };
        let request = super::contained_task::recovery_request_identity(
            *request_id,
            *correlation_id,
            links.causation_id(),
            self.runtime_clock_sample()?.unix_ms,
        )
        .ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::PolicyRunRecoveryIdentityInvalid,
                OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let validated = request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::PolicyRunRecoveryIdentityInvalid,
                OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            validated.contained_task_recovery_event_links(
                *instance_id,
                lease_id,
                *task_id,
                *run_id,
                Some(self.events.action_id()?),
            ),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome,
                DiagnosticDetailDraft::new(
                    "policy_settlement",
                    RuntimeLifecycleFailureStage::PolicyInitialization.location(),
                    "runtime_host",
                    operation.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        Ok(*instance_id)
    }

    /// UNSET-1 (0.12.28): whether the run of an unsettled dispatch (the task and run `links` of
    /// its intent) already holds a `policy_settlement_dispatch_unsettled` record through
    /// `through`, recorded by an earlier start. The read follows the run's link index, for its
    /// `runtime.failed` records only, and stops at the first such record, so it reads the run's
    /// own records, never a type's history. It is the start's read before the record is written:
    /// a read the writer did not answer in time, or stopped at its budget, is a request error
    /// with the ledger's code; any other failure is fatal, with the ledger's cause.
    fn unsettled_dispatch_recorded_before(
        &self,
        links: &actingcommand_contract::EventLinks,
        through: u64,
    ) -> RuntimeHostResult<bool> {
        const OPERATION: HostLocation = HostLocation::ReadUnsettledDispatchRecords;
        let unsettled = HostCode::PolicySettlementDispatchUnsettled.code();
        // Tests: the hook around this read; it ends before anything is written.
        #[cfg(test)]
        let _around = super::around_read_for_test(&AROUND_UNSETTLED_RECORD_READ);
        let recorded = linked_policy_run_events(
            &self.ledger,
            SettlementRead::Tolerant,
            EventQuery {
                to_sequence: Some(through),
                event_type: Some(EventType::RuntimeFailed),
                task_id: links.task_id().copied(),
                run_id: links.run_id().copied(),
                ..EventQuery::default()
            },
            through,
            1,
            OPERATION,
            |event| {
                event.event_type() == EventType::RuntimeFailed
                    && event.links().task_id() == links.task_id()
                    && event.links().run_id() == links.run_id()
                    && matches!(
                        event.payload(),
                        EventPayload::Runtime(RuntimePayload::Failed(record))
                            if record.outcome().code().as_str() == unsettled.as_str()
                    )
            },
        )?;
        Ok(!recorded.is_empty())
    }

    /// Workflow #427-A fix 1 (review M1): the start's rule (`recover_unreleased_policy_runs`) for
    /// a scheduled run no instance worker holds any more (an abandoned registration: a worker
    /// panic, a settlement that failed without stopping the Runtime), applied online, so its
    /// instance is not held until a restart. Of the abandoned runs whose dispatch has no outcome
    /// (`missing_outcomes`), one whose granted lease is no longer active is ready to settle:
    ///
    /// - with a run-linked release that records `not_performed` (the failure path's own), as it
    ///   is;
    /// - with no run-linked release, once its lease ended in one way (`single_lease_end`: its
    ///   expiry, a release without run links, a transfer, or an expiry handed on to a waiting
    ///   claim): as at start (#670 rulings 2 and 3; fix 2, re-review M-1), a lease that already
    ///   ended gets no release, and nothing is written here; the run is returned in the second
    ///   table with the time its lease ended, which its settlement is timed from.
    ///
    /// The caller settles each ready run once, from its terminal when it has one, otherwise as
    /// interrupted, and then forgets its registration. A run whose lease is still active waits for
    /// its TTL; one whose lease ended in more than one way stays held, and the next start records
    /// it (`record_open_scheduled_dispatches`); one with another run-linked release is left to
    /// `inactive_policy_settlements`. The reads are this tick's (`SettlementRead::Tolerant`): the
    /// first one the writer does not answer in time ends this tick's recovery, nothing returned,
    /// and it is said in the daemon's log.
    fn recover_abandoned_policy_runs(
        &self,
        policy: &PolicyHost,
        missing_outcomes: &BTreeSet<String>,
    ) -> RuntimeHostResult<(Vec<String>, BTreeMap<String, u64>)> {
        const OPERATION: HostLocation = HostLocation::ReconcilePolicySettlements;
        let mut ready = Vec::new();
        let mut ended_without_release = BTreeMap::new();
        let abandoned = self
            .abandoned_policy_runs()?
            .into_iter()
            .filter(|decision_id| missing_outcomes.contains(decision_id))
            .collect::<Vec<_>>();
        if abandoned.is_empty() {
            return Ok((ready, ended_without_release));
        }
        let through = match self.ledger.latest_sequence() {
            Ok(through) => through,
            Err(error) => {
                self.skip_unanswered_settlement_read(settlement_read_error(&error, OPERATION))?;
                return Ok((ready, ended_without_release));
            }
        };
        let leases = lock(&self.scheduler, OPERATION)?.active_tokens();
        for decision_id in abandoned {
            let found = (|| -> RuntimeHostResult<AbandonedRunEnd> {
                let intent = policy_dispatch_intent(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    &decision_id,
                    policy.dispatch_intent_sequence(&decision_id),
                    through,
                    OPERATION,
                )?;
                let links = intent.links();
                let (
                    Some(instance_id),
                    Some(request_id),
                    Some(correlation_id),
                    Some(task_id),
                    Some(run_id),
                ) = (
                    links.instance_id(),
                    links.request_id(),
                    links.correlation_id(),
                    links.task_id(),
                    links.run_id(),
                )
                else {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunIdentityMissing,
                        OPERATION,
                    ));
                };
                let grants = linked_policy_run_events(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    EventQuery {
                        to_sequence: Some(through),
                        event_type: Some(EventType::LeaseGranted),
                        instance_id: Some(*instance_id),
                        request_id: Some(*request_id),
                        correlation_id: Some(*correlation_id),
                        task_id: Some(*task_id),
                        run_id: Some(*run_id),
                        ..EventQuery::default()
                    },
                    through,
                    2,
                    OPERATION,
                    |event| {
                        event.event_type() == EventType::LeaseGranted
                            && event.links().instance_id() == Some(instance_id)
                            && event.links().request_id() == Some(request_id)
                            && event.links().correlation_id() == Some(correlation_id)
                            && event.links().task_id() == Some(task_id)
                            && event.links().run_id() == Some(run_id)
                    },
                )?;
                let grant = match grants.as_slice() {
                    [] => return Ok(AbandonedRunEnd::Waiting),
                    [grant] => grant,
                    _ => {
                        return Err(policy_admission_fatal(
                            HostCode::PolicyRunLeaseFactNotUnique,
                            OPERATION,
                        ));
                    }
                };
                let Some(lease_id) = grant.links().lease_id().copied() else {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunIdentityMissing,
                        OPERATION,
                    ));
                };
                if leases.iter().any(|token| token.lease_id() == lease_id) {
                    return Ok(AbandonedRunEnd::Waiting);
                }
                let lease_events = crate::recovery_read::read_pages(
                    &self.ledger,
                    &EventQuery {
                        to_sequence: Some(through),
                        lease_id: Some(lease_id),
                        ..EventQuery::default()
                    },
                    through,
                    self.ledger.history_page_events(),
                )
                .map_err(|error| settlement_read_error(&error, OPERATION))?;
                // The effect each run-linked release of the lease records.
                let releases = lease_events
                    .iter()
                    .filter(|event| {
                        run_lease_release_matches(
                            event,
                            instance_id,
                            correlation_id,
                            task_id,
                            run_id,
                            &lease_id,
                        )
                    })
                    .map(|event| event.payload().effect_disposition())
                    .collect::<Vec<_>>();
                match releases.as_slice() {
                    [] => {}
                    [Some(EffectDisposition::NotPerformed)] => {
                        return Ok(AbandonedRunEnd::Released);
                    }
                    _ => return Ok(AbandonedRunEnd::Waiting),
                }
                let mut lease_ends = lease_events
                    .into_iter()
                    .filter(|event| {
                        event.links().lease_id() == Some(&lease_id)
                            && (event.event_type() == EventType::LeaseExpired
                                || (event.event_type() == EventType::LeaseReleased
                                    && event.links().instance_id() == Some(instance_id)
                                    && event.links().run_id().is_none()))
                    })
                    .collect::<Vec<_>>();
                lease_ends.extend(lease_transfers_from(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    (grant.sequence(), through),
                    instance_id,
                    &lease_id,
                    2,
                )?);
                // Fix 2 (re-review M-1): as at start (#670 rulings 2 and 3), a lease that
                // already ended gets no release; the run is settled from that end.
                let Some(end) = single_lease_end(&lease_ends) else {
                    return Ok(AbandonedRunEnd::Waiting);
                };
                Ok(AbandonedRunEnd::EndedWithoutRelease(
                    end.timestamp_unix_ms(),
                ))
            })();
            match found {
                Ok(AbandonedRunEnd::Waiting) => {}
                Ok(AbandonedRunEnd::Released) => ready.push(decision_id),
                Ok(AbandonedRunEnd::EndedWithoutRelease(ended_at)) => {
                    ended_without_release.insert(decision_id.clone(), ended_at);
                    ready.push(decision_id);
                }
                // #419 LN-WS-F: the first unanswered read ends this tick's recovery; nothing is
                // returned, and each run is read again at the next tick.
                Err(error) => {
                    self.skip_unanswered_settlement_read(error)?;
                    return Ok((Vec::new(), BTreeMap::new()));
                }
            }
        }
        Ok((ready, ended_without_release))
    }

    // policy_outcome_gate excludes a context committing its outcome while these
    // exact ledger links are checked against the existing execution owners.
    fn inactive_policy_settlements(
        &self,
        policy: &PolicyHost,
        pending: &[String],
        missing_outcomes: &BTreeSet<String>,
    ) -> RuntimeHostResult<Vec<String>> {
        // Every read below is pinned to one position. Each pending decision is read through its
        // own links (Workflow #317 item B; #419 LN-WS-F R2: its dispatch intent too, from the
        // sequence the dispatch journal holds for it), never the whole ledger; every original
        // predicate still selects the events it counts.
        // #419 LN-WS-F (R1): nothing is written before these reads end. A read the writer does
        // not answer in time, or stops at its budget, fails only this tick's step. The first one
        // of the tick, the head read's or a settlement's, ends the tick's reads (fix round 1,
        // review L1: a stalled writer costs one reply limit per tick, not one per settlement): no
        // settlement is eligible this tick, and each is read again at the next. It is said in the
        // daemon's log. These are tolerant reads (`SettlementRead::Tolerant`).
        let through = match self.ledger.latest_sequence() {
            Ok(through) => through,
            Err(error) => {
                self.skip_unanswered_settlement_read(settlement_read_error(
                    &error,
                    HostLocation::SelectPolicySettlements,
                ))?;
                return Ok(Vec::new());
            }
        };
        let leases = lock(&self.scheduler, HostLocation::SelectPolicySettlements)?.active_tokens();
        // Workflow #427-A (C3): a run an instance worker still holds, from its hand-off to its
        // settlement, is its worker's to settle; it is never settled here early or twice. Read
        // under the policy outcome gate, which the worker's settlement takes too.
        let held_by_workers = self.policy_runs_held_by_workers()?;
        let runs = lock(&self.contained_runs, HostLocation::SelectPolicySettlements)?;
        let mut eligible = Vec::new();
        // #419 LN-WS-F, tests: the hook around this tick's settlement reads, from the first
        // pending settlement's dispatch intent to the end of the selection; it ends before
        // anything is written.
        #[cfg(test)]
        let _around = super::around_read_for_test(&AROUND_SETTLEMENT_READS);
        for decision_id in pending {
            let inactive = (|| -> RuntimeHostResult<bool> {
                if held_by_workers.contains(decision_id) {
                    return Ok(false);
                }
                let intents = policy_dispatch_intents(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    decision_id,
                    policy.dispatch_intent_sequence(decision_id),
                    through,
                    HostLocation::SelectPolicySettlements,
                )?;
                let [intent] = intents.as_slice() else {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyDispatchIntentNotUnique,
                        HostLocation::SelectPolicySettlements,
                    ));
                };
                let links = intent.links();
                if links.task_id().is_none() || links.run_id().is_none() {
                    return Ok(false);
                }
                if links.instance_id().is_none()
                    || links.request_id().is_none()
                    || links.correlation_id().is_none()
                {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunIdentityMissing,
                        HostLocation::SelectPolicySettlements,
                    ));
                }
                // The contained request is minted after admission. Its existing owner
                // retains the instance even before its first task event is appended.
                if runs
                    .values()
                    .any(|run| Some(run.instance_id) == links.instance_id().copied())
                {
                    return Ok(false);
                }
                let run_links = EventQuery {
                    to_sequence: Some(through),
                    instance_id: links.instance_id().copied(),
                    correlation_id: links.correlation_id().copied(),
                    task_id: links.task_id().copied(),
                    run_id: links.run_id().copied(),
                    ..EventQuery::default()
                };
                let grants = linked_policy_run_events(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    EventQuery {
                        event_type: Some(EventType::LeaseGranted),
                        request_id: links.request_id().copied(),
                        ..run_links.clone()
                    },
                    through,
                    2,
                    HostLocation::SelectPolicySettlements,
                    |event| {
                        event.event_type() == EventType::LeaseGranted
                            && event.links().instance_id() == links.instance_id()
                            && event.links().request_id() == links.request_id()
                            && event.links().correlation_id() == links.correlation_id()
                            && event.links().task_id() == links.task_id()
                            && event.links().run_id() == links.run_id()
                    },
                )?;
                let grant = match grants.as_slice() {
                    [] => return Ok(false),
                    [grant] => grant,
                    _ => {
                        return Err(policy_admission_fatal(
                            HostCode::PolicyRunLeaseFactNotUnique,
                            HostLocation::SelectPolicySettlements,
                        ));
                    }
                };
                let Some(lease_id) = grant.links().lease_id() else {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunIdentityMissing,
                        HostLocation::SelectPolicySettlements,
                    ));
                };
                if leases.iter().any(|token| token.lease_id() == *lease_id) {
                    return Ok(false);
                }
                let lease_links = EventQuery {
                    lease_id: Some(*lease_id),
                    ..run_links.clone()
                };
                let releases = linked_policy_run_events(
                    &self.ledger,
                    SettlementRead::Tolerant,
                    EventQuery {
                        event_type: Some(EventType::LeaseReleased),
                        ..lease_links.clone()
                    },
                    through,
                    2,
                    HostLocation::SelectPolicySettlements,
                    |event| {
                        event.event_type() == EventType::LeaseReleased
                            && event.links().instance_id() == links.instance_id()
                            && event.links().request_id().is_some()
                            && event.links().correlation_id() == links.correlation_id()
                            && event.links().task_id() == links.task_id()
                            && event.links().run_id() == links.run_id()
                            && event.links().lease_id() == Some(lease_id)
                    },
                )?
                .len();
                if releases > 1 {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunReleaseFactNotUnique,
                        HostLocation::SelectPolicySettlements,
                    ));
                }
                let mut terminals = 0;
                for terminal_type in [
                    EventType::TaskCompleted,
                    EventType::TaskFailed,
                    EventType::TaskCancelled,
                ] {
                    if terminals > 1 {
                        break;
                    }
                    terminals += linked_policy_run_events(
                        &self.ledger,
                        SettlementRead::Tolerant,
                        EventQuery {
                            event_type: Some(terminal_type),
                            ..lease_links.clone()
                        },
                        through,
                        2 - terminals,
                        HostLocation::SelectPolicySettlements,
                        |event| {
                            matches!(
                                event.event_type(),
                                EventType::TaskCompleted
                                    | EventType::TaskFailed
                                    | EventType::TaskCancelled
                            ) && event.links().instance_id() == links.instance_id()
                                && event.links().request_id().is_some()
                                && event.links().correlation_id() == links.correlation_id()
                                && event.links().task_id() == links.task_id()
                                && event.links().run_id() == links.run_id()
                                && event.links().lease_id() == Some(lease_id)
                        },
                    )?
                    .len();
                }
                if terminals > 1 {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunTerminalNotUnique,
                        HostLocation::SelectPolicySettlements,
                    ));
                }
                if terminals == 0 {
                    // The accepted recovery consumer can settle a released admission
                    // without a task terminal only when no effect was started.
                    if !missing_outcomes.contains(decision_id)
                        || linked_policy_run_events(
                            &self.ledger,
                            SettlementRead::Tolerant,
                            EventQuery {
                                event_type: Some(EventType::LeaseReleased),
                                request_id: links.request_id().copied(),
                                ..lease_links.clone()
                            },
                            through,
                            1,
                            HostLocation::SelectPolicySettlements,
                            |event| scheduled_admission_release_matches(event, intent, lease_id),
                        )?
                        .is_empty()
                        || policy_run_effect_started(&self.ledger, links, through)?
                    {
                        return Ok(false);
                    }
                }
                Ok(releases == 1)
            })();
            match inactive {
                Ok(true) => eligible.push(decision_id.clone()),
                Ok(false) => {}
                // #419 LN-WS-F (fix round 1, review L1): the first unanswered read ends this
                // tick's reads, as an unanswered head read does: no settlement is eligible this
                // tick, and each is read again at the next.
                Err(error) => {
                    self.skip_unanswered_settlement_read(error)?;
                    return Ok(Vec::new());
                }
            }
        }
        Ok(eligible)
    }

    /// #419 LN-WS-F (R1): a settlement step whose read the writer did not answer in time, or
    /// stopped at its budget, did nothing: it is said in the daemon's log, nothing latches, and
    /// the step runs again at the next tick. Any other failure is returned.
    fn skip_unanswered_settlement_read(&self, error: RuntimeHostError) -> RuntimeHostResult<()> {
        if unanswered_ledger_read(&error) {
            self.fatal.report_skipped(&error.outcome());
            Ok(())
        } else {
            Err(error)
        }
    }

    pub(super) fn complete_scheduled_policy_run(
        &self,
        context: &PolicyRunContext,
        receipt: &RuntimeReceipt,
    ) -> RuntimeHostResult<(
        PolicyExecutionEventData,
        Option<SchedulingOutcomeProjection>,
    )> {
        let _gate = lock(
            &self.policy_outcome_gate,
            HostLocation::CompleteScheduledPolicyRun,
        )?;
        receipt.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptInvalid,
                HostLocation::CompleteScheduledPolicyRun,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let terminal = receipt.terminal().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptTerminalMissing,
                HostLocation::CompleteScheduledPolicyRun,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let Some(RuntimeResult::ContainedTaskCompleted {
            run_id,
            task_id,
            task_result: outcome,
            ..
        }) = receipt.result()
        else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptResultInvalid,
                HostLocation::CompleteScheduledPolicyRun,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        if receipt.state() != RuntimeReceiptState::Completed
            || receipt.correlation_id() != context.correlation_id()
            || *run_id != context.run_id()
            || *task_id != context.task_id()
            || *outcome != TaskOutcome::Success
        {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptIdentityMismatch,
                HostLocation::CompleteScheduledPolicyRun,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        self.validate_scheduled_policy_terminal(
            context,
            terminal,
            Some(receipt.request_id()),
            TaskOutcome::Success,
        )?;
        let (execution, authoritative_outcome) =
            self.record_scheduled_policy_success(context, terminal, receipt.request_id())?;
        let authoritative_outcome = authoritative_outcome
            .map(|projection| {
                // Incident 12-27 (`contracts/ledger-observer.md` §9.1): the run is settled, so the
                // position waits for a busy writer.
                let settlement_position = {
                    let _waits = self.ledger.waive_reply_limit_on_this_thread();
                    self.ledger.latest_sequence()
                }
                .map_err(|_| ledger_error(HostLocation::ReadPolicyRecomputePosition))?;
                if settlement_position < projection.ledger_position() {
                    return Err(RuntimeHostError::fatal(
                        HostCode::PolicyRecomputePositionRegressed,
                        HostLocation::CompleteScheduledPolicyRun,
                        RuntimeErrorCode::RuntimeHalted,
                    ));
                }
                SchedulingOutcomeProjection::new(
                    settlement_position,
                    projection.scheduling_result().clone(),
                )
                .map_err(|_| {
                    RuntimeHostError::fatal(
                        HostCode::PolicyRecomputeProjectionInvalid,
                        HostLocation::CompleteScheduledPolicyRun,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })
            })
            .transpose()?;
        Ok((execution, authoritative_outcome))
    }

    /// The settlement of the scheduled run `context` whose sole terminal is its success
    /// `terminal`, written for `request_id`: its execution is recorded as a success and its
    /// authoritative outcome (when its catalog references outcome keys of its task) is published
    /// to the scheduling-outcome cache; a run its settlement finds over its runtime budget is
    /// recorded as that failure instead, which clears its pair's entry. The key its terminal names
    /// is noted for its pair's remedy journal first. The caller holds `policy_outcome_gate`. ISO-5a
    /// fix 1 (review M1): shared by the success path (`complete_scheduled_policy_run`) and the
    /// failure path's success arm (ISO-M row A11), so a success whose lease end failed after its
    /// terminal is never settled with its cache entry cleared.
    fn record_scheduled_policy_success(
        &self,
        context: &PolicyRunContext,
        terminal: TerminalEvent,
        request_id: RequestId,
    ) -> RuntimeHostResult<(
        PolicyExecutionEventData,
        Option<SchedulingOutcomeProjection>,
    )> {
        let execution_input = PolicyExecutionInput::Succeeded;
        let replayed = {
            let policy = lock(
                self.policy()?,
                HostLocation::ReplayScheduledPolicyCompletion,
            )?;
            policy
                .replay_execution(context.decision_id(), &execution_input)?
                .is_some()
                && !policy.dispatch_needs_completion(context.decision_id())?
        };
        let (authoritative_outcome, remedy_key) =
            self.read_scheduled_policy_outcome(context, terminal, request_id, replayed)?;
        // Workflow #411 B15 R4 (model-b15 §7.8): the key a run of a task that declares a remedy
        // ended on, for its pair's remedy journal, before the run settles.
        if let Some(outcome_key) = remedy_key {
            lock(self.policy()?, HostLocation::ReadPolicyOutcomeKeys)?
                .note_remedy_key(context.decision_id(), outcome_key);
        }
        let execution = self.record_policy_dispatch_outcome_under_gate(
            context.decision_id(),
            &execution_input,
            Some(context),
            PolicyOutcomeCacheUpdate::Commit(
                authoritative_outcome
                    .as_ref()
                    .map(SchedulingOutcomeProjection::scheduling_result),
            ),
            None,
            SettledBy::Run,
        )?;
        // Workflow #336 L6: the run's resolution is no longer needed once it is recorded.
        self.forget_scheduled_resolution(context.decision_id())?;
        Ok((execution, authoritative_outcome))
    }

    /// The run's authoritative outcome when its catalog references outcome keys of its task, and
    /// (Workflow #411 B15 R4, model-b15 §7.8) the key its terminal's `scheduling_disposition`
    /// names when its task's package declares a remedy, whether or not the catalog references
    /// the key: one terminal read for both.
    fn read_scheduled_policy_outcome(
        &self,
        context: &PolicyRunContext,
        terminal: TerminalEvent,
        request_id: RequestId,
        completed_replay: bool,
    ) -> RuntimeHostResult<(Option<SchedulingOutcomeProjection>, Option<String>)> {
        let (expected_keys, remedy_key_read) = {
            let policy = lock(self.policy()?, HostLocation::ReadPolicyOutcomeKeys)?;
            let expected_keys = if completed_replay {
                policy.referenced_outcome_keys_for_completed_run(context)?
            } else {
                policy.referenced_outcome_keys(context)?
            };
            (
                expected_keys,
                policy.declares_remedies(context.catalog_task_id()),
            )
        };
        if expected_keys.is_empty() && !remedy_key_read {
            return Ok((None, None));
        }
        let identity = SchedulingOutcomeIdentity::new(
            terminal.event_id,
            terminal.sequence,
            context.lease_token().instance_id(),
            context.task_id(),
            context.run_id(),
            request_id,
            context.correlation_id(),
            context.lease_token().lease_id(),
            context.decision_id(),
            context.catalog_task_id(),
            context.instance_alias(),
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::PolicyOutcomeIdentityInvalid,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): from here on this only reads the run
        // that ended, and its settlement cannot go on without the answers: they wait for a busy
        // writer.
        let _waits = self.ledger.waive_reply_limit_on_this_thread();
        let terminal_events = self
            .ledger
            .query_page(
                EventQuery {
                    from_sequence: Some(terminal.sequence),
                    to_sequence: Some(terminal.sequence),
                    event_type: Some(EventType::TaskCompleted),
                    instance_id: Some(identity.instance_id()),
                    request_id: Some(identity.request_id()),
                    correlation_id: Some(identity.correlation_id()),
                    task_id: Some(identity.task_id()),
                    run_id: Some(identity.run_id()),
                    lease_id: Some(identity.lease_id()),
                    ..EventQuery::default()
                },
                terminal.sequence.saturating_sub(1),
                terminal.sequence,
                2,
            )
            .map_err(|_| ledger_error(HostLocation::ReadPolicyOutcomeTerminal))?;
        let [terminal_event] = terminal_events.as_slice() else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyOutcomeTerminalNotUnique,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        let EventPayload::Task(TaskPayload::Semantic(payload)) = terminal_event.payload() else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyOutcomeTerminalInvalid,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        let remedy_key = match payload.fact() {
            TaskSemanticFact::TerminalCommitted {
                scheduling_disposition: Some(disposition),
                ..
            } if remedy_key_read => Some(disposition.outcome_key().to_owned()),
            _ => None,
        };
        if expected_keys.is_empty() {
            return Ok((None, remedy_key));
        }
        if matches!(
            payload.fact(),
            TaskSemanticFact::TerminalCommitted {
                scheduling_disposition: None,
                ..
            }
        ) {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunTerminalDispositionMissing,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        validate_policy_run_admission_request(
            &self.ledger,
            context.lease_token().instance_id(),
            context.admission_request_id(),
            context.correlation_id(),
            context.task_id(),
            context.run_id(),
            context.decision_id(),
            context.catalog_task_id(),
            context.instance_alias(),
            terminal.sequence,
        )?;
        let ledger_position = self
            .ledger
            .latest_sequence()
            .map_err(|_| ledger_error(HostLocation::ReadPolicyOutcomePosition))?;
        if ledger_position < terminal.sequence {
            return Err(RuntimeHostError::request(
                SharedCode::OutcomeProjectionNotReady,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeUnavailable,
            ));
        }
        let projection = self
            .ledger
            .project_scheduling_outcomes(identity.clone(), ledger_position)
            .map_err(|error| {
                if error.code() == SharedCode::OutcomeProjectionNotReady.as_str() {
                    RuntimeHostError::request(
                        SharedCode::OutcomeProjectionNotReady,
                        HostLocation::ReadScheduledPolicyOutcome,
                        RuntimeErrorCode::RuntimeUnavailable,
                    )
                } else {
                    ledger_error(HostLocation::ProjectPolicyOutcome)
                }
            })?;
        // Workflow #390 OUT-1 (FCM O-03): the run's outcome is one its package declares; the
        // catalog may reference only some of them, so an outcome it does not reference is no
        // mismatch.
        if projection.ledger_position() < terminal.sequence
            || projection.scheduling_result().identity() != &identity
        {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyOutcomeProjectionMismatch,
                HostLocation::ReadScheduledPolicyOutcome,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok((Some(projection), remedy_key))
    }

    fn apply_policy_outcome_cache_update(
        &self,
        update: PolicyOutcomeCacheUpdate<'_>,
        settled: &PolicyExecutionEventData,
    ) -> RuntimeHostResult<()> {
        let mut outcomes = lock(
            &self.authoritative_policy_outcomes,
            HostLocation::UpdatePolicySchedulingOutcome,
        )?;
        // A run whose record is a failure or a stop projects no outcome, whatever the caller
        // committed: a success its settlement rewrote as `policy_runtime_budget_exceeded` clears
        // its pair's entry here, as a start's recovery leaves none for it
        // (`recover_authoritative_policy_outcomes`), so the next evaluation finds no residual.
        let settled_without_outcome = matches!(
            settled.outcome,
            PolicyExecutionOutcome::Failed { .. } | PolicyExecutionOutcome::Stopped { .. }
        );
        match update {
            #[cfg(test)]
            PolicyOutcomeCacheUpdate::Retain => Ok(()),
            PolicyOutcomeCacheUpdate::Commit(_) if settled_without_outcome => {
                outcomes.remove(&(settled.task_id.clone(), settled.instance_id.clone()));
                Ok(())
            }
            PolicyOutcomeCacheUpdate::Commit(Some(outcome)) => {
                insert_authoritative_policy_outcome(&mut outcomes, outcome.clone())
            }
            PolicyOutcomeCacheUpdate::Commit(None) => Ok(()),
            PolicyOutcomeCacheUpdate::Clear(context) => {
                outcomes.remove(&(
                    context.catalog_task_id().to_owned(),
                    context.instance_alias().to_owned(),
                ));
                Ok(())
            }
        }
    }

    pub(super) fn record_scheduled_policy_failure(
        &self,
        context: &PolicyRunContext,
        error: &RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        // The task terminal or an earlier diagnostic may already carry this exact error.
        // Retain its recorded identity so retries of completion do not duplicate warnings.
        if error.projection().code == RuntimeErrorCode::LedgerFailure {
            return Err(error.clone());
        }
        let links = self.policy_run_event_links(context)?;
        if error.diagnostics().recorded_event().get().is_some() {
            return self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(error),
                links,
                None,
            );
        }
        let failure = self.append_event_raw(
            if error.is_fatal() {
                EventSeverity::Fatal
            } else {
                EventSeverity::Warning
            },
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            match error.resource_declaration() {
                Some(rejection) => {
                    RuntimePayloadDraft::resource_declaration_rejected(rejection.clone())
                }
                None => RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::Indeterminate,
                    error.record_outcome(),
                    DiagnosticDetailDraft::new(
                        "policy_driver",
                        RuntimeLifecycleFailureStage::PolicyDriver.location(),
                        "runtime_host",
                        error.operation(),
                    ),
                    AuditInput::new(),
                ),
            },
        )?;
        self.record_required_failure(error, &failure, links)
    }

    pub(super) fn complete_scheduled_policy_failure(
        &self,
        context: &PolicyRunContext,
        failure: &RequestFailure,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let _gate = lock(
            &self.policy_outcome_gate,
            HostLocation::CompleteScheduledPolicyFailure,
        )?;
        if !matches!(
            failure.state,
            RuntimeReceiptState::Denied
                | RuntimeReceiptState::Failed
                | RuntimeReceiptState::Cancelled
        ) {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunFailureStateInvalid,
                HostLocation::CompleteScheduledPolicyFailure,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        self.ensure_scheduled_policy_lease_released(context)?;
        let input = match self.scheduled_policy_failure_input(context, failure)? {
            ScheduledFailureSettlement::Failed(input) => input,
            // ISO-5a fix 1 (review M1; ISO-M row A11): a success whose lease end failed after its
            // terminal settles as the success path settles it: its authoritative outcome is
            // published (and its remedy key noted), never cleared, so the next evaluation's
            // projection finds it.
            ScheduledFailureSettlement::Succeeded {
                terminal,
                request_id,
            } => {
                let (execution, _) =
                    self.record_scheduled_policy_success(context, terminal, request_id)?;
                return Ok(execution);
            }
        };
        // Workflow #336 L6 (§12.4): a run's failure is its failure identity (a `linear_steps`
        // or, Workflow #390 EXEC-3, a page-graph run's). Workflow #490 ENTRY-A: a run that failed
        // at its entry is settled as a condition of its instance, which it blocks.
        let failed = self.scheduled_failure_identity(context, failure, input)?;
        let execution = self.record_policy_dispatch_outcome_under_gate(
            context.decision_id(),
            &failed.input,
            Some(context),
            PolicyOutcomeCacheUpdate::Clear(context),
            failed.entry,
            SettledBy::Run,
        )?;
        self.forget_scheduled_resolution(context.decision_id())?;
        Ok(execution)
    }

    /// Workflow #427-A fix 2 (re-review L-2): settles a handed-off run the Runtime's stop refused
    /// before it started with a live interrupted settlement: its lease released by the failure
    /// path, then the run settled as interrupted (`policy_settlement_interrupted`, severe), never
    /// as a failure of the task, with the elapsed `runtime_ms` (not the start's recovered shape);
    /// the restart lifts the first such interruption of its pair like the start's
    /// (`interruption_lifted_by_restart`).
    pub(super) fn complete_scheduled_policy_interruption(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let _gate = lock(
            &self.policy_outcome_gate,
            HostLocation::CompleteScheduledPolicyFailure,
        )?;
        self.ensure_scheduled_policy_lease_released(context)?;
        let input = PolicyExecutionInput::Failed {
            outcome: Outcome::new(SharedCode::PolicySettlementInterrupted),
            failure_identity: None,
            class: PolicyFailureClass::Severe,
        };
        let execution = self.record_policy_dispatch_outcome_under_gate(
            context.decision_id(),
            &input,
            Some(context),
            PolicyOutcomeCacheUpdate::Clear(context),
            None,
            SettledBy::Interruption,
        )?;
        self.forget_scheduled_resolution(context.decision_id())?;
        Ok(execution)
    }

    pub(super) fn ensure_scheduled_policy_lease_released(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<()> {
        let release_query = || {
            // Incident 12-27 (`contracts/ledger-observer.md` §9.1): it waits for a busy writer.
            let _waits = self.ledger.waive_reply_limit_on_this_thread();
            self.ledger
                .query(EventQuery {
                    event_type: Some(EventType::LeaseReleased),
                    correlation_id: Some(context.correlation_id()),
                    task_id: Some(context.task_id()),
                    run_id: Some(context.run_id()),
                    lease_id: Some(context.lease_token().lease_id()),
                    ..EventQuery::default()
                })
                .map_err(|_| ledger_error(HostLocation::ValidatePolicyRunRelease))
        };
        let existing = release_query()?;
        if existing.is_empty() {
            let request = context.request().validate().map_err(|_| {
                RuntimeHostError::fatal(
                    HostCode::PolicyRunRequestInvalid,
                    HostLocation::ReleaseFailedPolicyRun,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let connection_id = ConnectionId::new(POLICY_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::BuildPolicyConnection, &error)
            })?;
            // Workflow #437 MAPP-2d: the lease as the scheduler holds it now. A member's run whose
            // switch ran a startup run renewed it, and the renewal replaced the context's token;
            // a release with that token would find no lease and write it as already removed while
            // the lease lived on. An instance alone on its device keeps the granted token.
            let token = self.run_token(context.lease_token(), connection_id)?;
            // Workflow #437 MAPP-2d fix round 1, test only: the granted token instead, as a build
            // that released with it would (`release_failed_policy_run_with_granted_token_for_test`).
            #[cfg(test)]
            let token = self
                .take_granted_token_release_for_test(context.lease_token())
                .unwrap_or(token);
            // Workflow #369 H-1 (review M-1): this release follows a failure before the run's
            // terminal or a poisoned cleanup, so it never hands the key to a ladder.
            self.cleanup_scheduled_failure_with_run_links(
                &request,
                &token,
                connection_id,
                RuntimeRunLinks::new(context.issued_task_id(), context.issued_run_id()),
                None,
            )?;
        }
        if release_query()?.len() != 1 {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReleaseMissing,
                HostLocation::CompleteScheduledPolicyFailure,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(())
    }

    fn scheduled_policy_failure_input(
        &self,
        context: &PolicyRunContext,
        failure: &RequestFailure,
    ) -> RuntimeHostResult<ScheduledFailureSettlement> {
        // LN-5 (#422, LEAN-L §3.3): the run's chain is read from the store page by page at the
        // head. Incident 12-27 (`contracts/ledger-observer.md` §9.1): it waits for a busy writer.
        let task_terminals = {
            let _waits = self.ledger.waive_reply_limit_on_this_thread();
            crate::recovery_read::read_through_head(
                &self.ledger,
                &EventQuery {
                    correlation_id: Some(context.correlation_id()),
                    task_id: Some(context.task_id()),
                    run_id: Some(context.run_id()),
                    lease_id: Some(context.lease_token().lease_id()),
                    ..EventQuery::default()
                },
            )
        }
        .map_err(|_| ledger_error(HostLocation::ValidatePolicyRunFailure))?;
        let task_terminals = task_terminals
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type(),
                    EventType::TaskCompleted | EventType::TaskFailed | EventType::TaskCancelled
                )
            })
            .collect::<Vec<_>>();
        let task_failure = match task_terminals.as_slice() {
            // Workflow #378 A2-P: a run with no terminal records its request error's top node.
            [] => {
                return Ok(ScheduledFailureSettlement::Failed(
                    PolicyExecutionInput::Failed {
                        outcome: failure.error.outcome().without_causes(),
                        failure_identity: None,
                        class: if failure.error.is_fatal() {
                            PolicyFailureClass::Severe
                        } else {
                            PolicyFailureClass::Recoverable
                        },
                    },
                ));
            }
            [task_failure] if task_failure.event_type() == EventType::TaskFailed => *task_failure,
            // ISO-5a (#419, ISO-M row A11; C-43 point 3): the run committed its success terminal,
            // and only its lease end failed after it (its lease lapsed past the end grace). The
            // run succeeded and settles as a success; its lease end's failure fences only its
            // instance, or fails only the run's receipt, and never stops the Runtime. Fix 1
            // (review M1): it settles from that terminal as the success path does, so its outcome
            // is published, not cleared.
            [task_success] if task_success.event_type() == EventType::TaskCompleted => {
                let request_id = *task_success.links().request_id().ok_or_else(|| {
                    RuntimeHostError::fatal(
                        HostCode::PolicyRunIdentityMissing,
                        HostLocation::CompleteScheduledPolicyFailure,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
                return Ok(ScheduledFailureSettlement::Succeeded {
                    terminal: TerminalEvent {
                        sequence: task_success.sequence(),
                        event_id: *task_success.event_id(),
                    },
                    request_id,
                });
            }
            _ => {
                return Err(RuntimeHostError::fatal(
                    HostCode::PolicyRunFailureTerminalConflict,
                    HostLocation::CompleteScheduledPolicyFailure,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
        };
        let EventPayload::Task(TaskPayload::Semantic(payload)) = task_failure.payload() else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunFailureTerminalInvalid,
                HostLocation::CompleteScheduledPolicyFailure,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        let TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Failure,
            outcome: Some(outcome),
            failure_severe,
            ..
        } = payload.fact()
        else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunFailureTerminalInvalid,
                HostLocation::CompleteScheduledPolicyFailure,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        if failure.terminal.is_none_or(|terminal| {
            terminal.sequence != task_failure.sequence()
                || terminal.event_id != *task_failure.event_id()
        }) {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunFailureTerminalMismatch,
                HostLocation::CompleteScheduledPolicyFailure,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        // Workflow #429 R-6b2 (register §1.314 R6B-4, difference (d)): on a scheduled run only a
        // `StopInstanceRun` asks the cancel whose terminal carries `contained_task_cancelled`
        // (`CancelContainedTask` refuses a scheduled run), so that terminal settles the run as a
        // stop, neither a success nor a failure of its task: its terminal outcome's top node, no
        // failure identity, no class. The start's reconciliation reads the same terminal so.
        if outcome.is(RuntimeErrorCode::ContainedTaskCancelled) {
            return Ok(ScheduledFailureSettlement::Failed(
                PolicyExecutionInput::Stopped {
                    outcome: outcome.without_causes(),
                },
            ));
        }
        // Ledger revision 3 (model section 8.1): the class comes from the terminal through the
        // contract's shared function, as the startup recovery and the ledger read it, no longer
        // from the terminal's severity (now its category). Workflow #378 A2-P: the failure is the
        // terminal outcome's top node, as the startup recovery records it; the ledger compares
        // its code (`scheduled_failure_code_str`).
        Ok(ScheduledFailureSettlement::Failed(
            PolicyExecutionInput::Failed {
                outcome: outcome.without_causes(),
                failure_identity: None,
                class: actingcommand_contract::scheduled_failure_class(
                    outcome.code(),
                    *failure_severe,
                ),
            },
        ))
    }

    fn validate_scheduled_policy_terminal(
        &self,
        context: &PolicyRunContext,
        terminal: TerminalEvent,
        request_id: Option<RequestId>,
        expected_outcome: TaskOutcome,
    ) -> RuntimeHostResult<()> {
        // Incident 12-27 (`contracts/ledger-observer.md` §9.1): this only reads the run that ended,
        // and its settlement cannot go on without the answers: they wait for a busy writer.
        let _waits = self.ledger.waive_reply_limit_on_this_thread();
        let through_sequence = self
            .ledger
            .latest_sequence()
            .map_err(|_| ledger_error(HostLocation::ValidatePolicyRunTerminal))?;
        let mut terminal_events = Vec::new();
        for event_type in [
            EventType::TaskCompleted,
            EventType::TaskFailed,
            EventType::TaskCancelled,
        ] {
            let remaining = 2_usize.saturating_sub(terminal_events.len());
            if remaining == 0 {
                break;
            }
            terminal_events.extend(
                self.ledger
                    .query_page(
                        EventQuery {
                            event_type: Some(event_type),
                            instance_id: Some(context.lease_token().instance_id()),
                            correlation_id: Some(context.correlation_id()),
                            task_id: Some(context.task_id()),
                            run_id: Some(context.run_id()),
                            lease_id: Some(context.lease_token().lease_id()),
                            ..EventQuery::default()
                        },
                        0,
                        through_sequence,
                        remaining,
                    )
                    .map_err(|_| ledger_error(HostLocation::ValidatePolicyRunTerminal))?,
            );
        }
        terminal_events.sort_by_key(PersistedEvent::sequence);
        let [terminal_event] = terminal_events.as_slice() else {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptTerminalMismatch,
                HostLocation::ValidateScheduledPolicyTerminal,
                RuntimeErrorCode::RuntimeHalted,
            ));
        };
        // The terminal of a run settled from its receipt carries no failure outcome.
        let terminal_matches = matches!(
            terminal_event.payload(),
            EventPayload::Task(TaskPayload::Semantic(payload))
                if matches!(
                    payload.fact(),
                    TaskSemanticFact::TerminalCommitted {
                        task_result,
                        outcome,
                        ..
                    } if *task_result == expected_outcome && outcome.is_none()
                )
        );
        if !terminal_matches
            || terminal_event.sequence() != terminal.sequence
            || terminal_event.event_id() != &terminal.event_id
            || terminal_event.links().request_id() != request_id.as_ref()
            || terminal_event.links().correlation_id() != Some(&context.correlation_id())
        {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReceiptTerminalMismatch,
                HostLocation::ValidateScheduledPolicyTerminal,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        let release_events = self
            .ledger
            .query(EventQuery {
                event_type: Some(EventType::LeaseReleased),
                run_id: Some(context.run_id()),
                task_id: Some(context.task_id()),
                lease_id: Some(context.lease_token().lease_id()),
                ..EventQuery::default()
            })
            .map_err(|_| ledger_error(HostLocation::ValidatePolicyRunRelease))?;
        if release_events.len() != 1 {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyRunReleaseMissing,
                HostLocation::ValidateScheduledPolicyTerminal,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(())
    }

    /// #385 P-k (PERF v1.4.2 §5.3, Tk-10): the run of the dispatch `decision_id` ended its
    /// execution with a factor segment above 1000; `reduction` is the wall time its budget clock
    /// did not count, kept with the dispatch's clock until its settlement. A dispatch without a
    /// clock is fatal, as at its settlement.
    pub(super) fn note_policy_run_pacing(
        &self,
        decision_id: &str,
        reduction: Duration,
    ) -> RuntimeHostResult<()> {
        let mut clocks = lock(
            &self.policy_dispatch_clocks,
            HostLocation::RecordPolicyDispatchStart,
        )?;
        let clock = clocks.get_mut(decision_id).ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::PolicyDispatchClockMissing,
                HostLocation::RecordPolicyDispatchStart,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        clock.paced_reduction = Some(reduction);
        Ok(())
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): the switch
    /// before the run of the dispatch `decision_id` took `switch_ms`, which its settlement leaves
    /// out of the run's own time (the dispatch clock's runtime, the run-duration sample, the
    /// `last_duration_ms` fact and the budget comparison). A dispatch without a clock is fatal, as
    /// at its settlement.
    pub(super) fn note_policy_run_switch(
        &self,
        decision_id: &str,
        switch_ms: u64,
    ) -> RuntimeHostResult<()> {
        let mut clocks = lock(
            &self.policy_dispatch_clocks,
            HostLocation::RecordPolicyDispatchStart,
        )?;
        let clock = clocks.get_mut(decision_id).ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::PolicyDispatchClockMissing,
                HostLocation::RecordPolicyDispatchStart,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        clock.switch_ms = clock.switch_ms.saturating_add(switch_ms);
        Ok(())
    }

    /// Workflow #463 U1, fix round 2 (rule 6): the Runtime-clock instant (ms) at which the run of
    /// the dispatch `decision_id` has taken the whole runtime its admission still admits: its
    /// dispatch clock's start, plus the switch before it (which its own time leaves out), plus
    /// that runtime (`PolicyHost::runtime_budget_allowance_ms`). `None` when its admission
    /// carries no runtime budget or its clock has no start (a recovered dispatch). The run's own
    /// time is compared on the wall clock here, which a paced run's settlement only shortens. A
    /// dispatch without a clock is fatal, as at its settlement.
    pub(super) fn policy_run_budget_end_ms(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        // Workflow #463 U1, fix round 3 (item 4), test only: this read fails once, as a dispatch
        // without a clock fails it.
        #[cfg(test)]
        if self
            .fail_policy_run_budget_end_once_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(RuntimeHostError::fatal(
                HostCode::PolicyDispatchClockMissing,
                HostLocation::ReadPolicyDispatchStart,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        let clock = lock(
            &self.policy_dispatch_clocks,
            HostLocation::ReadPolicyDispatchStart,
        )?
        .get(decision_id)
        .copied()
        .ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::PolicyDispatchClockMissing,
                HostLocation::ReadPolicyDispatchStart,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let Some(started_at_monotonic_ms) = clock.started_at_monotonic_ms else {
            return Ok(None);
        };
        let allowance_ms = lock(self.policy()?, HostLocation::ReadPolicyRuntimeBudget)?
            .runtime_budget_allowance_ms(decision_id)?;
        Ok(allowance_ms.map(|allowance_ms| {
            started_at_monotonic_ms
                .saturating_add(clock.switch_ms)
                .saturating_add(allowance_ms)
        }))
    }

    #[cfg(test)]
    pub(super) fn record_policy_dispatch_outcome(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
        context: Option<&PolicyRunContext>,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        self.record_policy_dispatch_outcome_with_cache_update(
            decision_id,
            input,
            context,
            PolicyOutcomeCacheUpdate::Retain,
        )
    }

    #[cfg(test)]
    pub(super) fn record_policy_dispatch_outcome_with_cache_update(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
        context: Option<&PolicyRunContext>,
        cache_update: PolicyOutcomeCacheUpdate<'_>,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let _gate = lock(
            &self.policy_outcome_gate,
            crate::codes::HostLocation::RecordPolicyDispatchOutcome,
        )?;
        self.record_policy_dispatch_outcome_under_gate(
            decision_id,
            input,
            context,
            cache_update,
            None,
            SettledBy::Run,
        )
    }

    /// Workflow #490 ENTRY-A: `entry` is what the failure path knew of a scheduled run
    /// ([`super::failure_settlement::ScheduledFailure`]): one that failed at its entry, whose failure
    /// the instance's recovery ladder takes, with what its start knew of its instance and the end
    /// of its admission's activity window, or one whose main package started; every other
    /// settlement passes `None`. #503 PACE: `settled_by` says whether the record is the run's own
    /// settlement, which its pair's pacing reads, or an interrupted one, which leaves it as it is.
    fn record_policy_dispatch_outcome_under_gate(
        &self,
        decision_id: &str,
        input: &PolicyExecutionInput,
        context: Option<&PolicyRunContext>,
        cache_update: PolicyOutcomeCacheUpdate<'_>,
        entry: Option<EntrySettlement>,
        settled_by: SettledBy,
    ) -> RuntimeHostResult<PolicyExecutionEventData> {
        let result: RuntimeHostResult<PolicyExecutionEventData> = (|| {
            if let Some(context) = context
                && context.decision_id() != decision_id
            {
                return Err(RuntimeHostError::fatal(
                    HostCode::PolicyRunDecisionMismatch,
                    HostLocation::RecordPolicyDispatchOutcome,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            let replay = lock(self.policy()?, HostLocation::ReplayPolicyDispatchOutcome)?
                .replay_execution(decision_id, input)?;
            if let Some(existing) = replay {
                let mut policy = lock(self.policy()?, HostLocation::FinishReplayedPolicyOutcome)?;
                self.finish_policy_dispatch_outcome(&mut policy, &existing, context, cache_update)?;
                self.record_policy_values(&mut policy)?;
                let settlement = settlement_of(&policy, &existing)?;
                drop(policy);
                if let Some(settlement) = settlement {
                    self.record_policy_settlement_facts(&settlement)?;
                }
                return Ok(existing);
            }
            if let Some(context) = context {
                lock(self.policy()?, HostLocation::ValidatePolicyRunContext)?
                    .validate_run_context(context)?;
            }
            let (instance_id, admitted_at_unix_ms) = {
                let policy = lock(self.policy()?, HostLocation::ReadPolicyDispatchInstance)?;
                (
                    policy.execution_instance_id(decision_id)?.to_owned(),
                    policy.admitted_at(decision_id)?,
                )
            };
            // Workflow #490 ENTRY-A, tests: a settlement armed to be one of a run that failed at
            // its entry, with the instance's marks now, or of a run whose main package started.
            #[cfg(test)]
            let entry = match entry {
                None => self.entry_settlement_for_test(decision_id)?,
                entry => entry,
            };
            let sample = self.runtime_clock_sample()?;
            let clock = lock(
                &self.policy_dispatch_clocks,
                HostLocation::ReadPolicyDispatchStart,
            )?
            .get(decision_id)
            .copied()
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PolicyDispatchClockMissing,
                    HostLocation::RecordPolicyDispatchOutcome,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            if clock.admitted_at_unix_ms != admitted_at_unix_ms {
                return Err(RuntimeHostError::fatal(
                    HostCode::PolicyDispatchClockIdentityConflict,
                    HostLocation::RecordPolicyDispatchOutcome,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            let elapsed_ms = match clock.started_at_monotonic_ms {
                Some(started_at_monotonic_ms) => {
                    sample.monotonic_ms.checked_sub(started_at_monotonic_ms)
                }
                None => sample.unix_ms.checked_sub(admitted_at_unix_ms),
            }
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PolicyDispatchClockRegressed,
                    HostLocation::RecordPolicyDispatchOutcome,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let observed_at_unix_ms =
                admitted_at_unix_ms.checked_add(elapsed_ms).ok_or_else(|| {
                    RuntimeHostError::fatal(
                        HostCode::PolicyExecutionTimeOverflow,
                        HostLocation::RecordPolicyDispatchOutcome,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): the
            // run's own time leaves out the switch before it (0 when none ran, as for every
            // instance alone on its device), so its runtime, its sample, its `last_duration_ms`
            // and its budget verdict are its own; its observation stays the instant it ended.
            let runtime_ms = elapsed_ms.checked_sub(clock.switch_ms).ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PolicyDispatchClockRegressed,
                    HostLocation::RecordPolicyDispatchOutcome,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            // #385 P-k (PERF v1.4.2 §5.3, Tk-10): a run with a factor segment above 1000 is
            // settled on its budget time, its wall time less what its budget clock did not
            // count; its record carries both. Every other run is settled on its wall time.
            let budget_elapsed_ms = clock
                .paced_reduction
                .map(|reduction| {
                    u64::try_from(reduction.as_millis())
                        .ok()
                        .and_then(|reduction_ms| runtime_ms.checked_sub(reduction_ms))
                        .ok_or_else(|| {
                            RuntimeHostError::fatal(
                                HostCode::PolicyDispatchClockRegressed,
                                HostLocation::RecordPolicyDispatchOutcome,
                                RuntimeErrorCode::RuntimeHalted,
                            )
                        })
                })
                .transpose()?;
            let perf_context = self.performance_context(&instance_id, observed_at_unix_ms)?;
            // Workflow #386 SR-2b-1: the `scheduling.rerun` values in effect decide whether the
            // run ended by a condition; a test may set the condition itself (SR-2a's hook).
            let rule = self.rerun_condition_rule()?;
            // Workflow #463 U1b: the package content the run was prepared with, which its pair's
            // break-in counts, read before the policy is locked. Fix round 2 (review item 3):
            // only of a run that began its package; a run that never did is no run of it.
            let break_in_content = self.scheduled_begun_content(decision_id)?;
            #[cfg(test)]
            let forced_condition = self.take_policy_condition_for_test()?;
            let mut policy = lock(self.policy()?, HostLocation::RecordPolicyDispatchOutcome)?;
            // MAINT-HOLD (H7): a run a maintenance page ended (at its entry, in its main package,
            // or in its switch's startup package) settles by its own condition, which counts none
            // of the pair's condition terminations and is never exhausted; a sensitive task's
            // only when its main package did not start.
            let main_started = matches!(entry, Some(EntrySettlement::TargetStarted { .. }));
            let decision =
                match policy.maintenance_condition(decision_id, input, &rule, main_started)? {
                    Some(condition) => ConditionDecision::Condition(condition),
                    None => policy.decide_condition(decision_id, input, &rule)?,
                };
            #[cfg(test)]
            let decision = forced_condition.map_or(decision, ConditionDecision::Condition);
            // Workflow #490 ENTRY-A (`contracts/policy-suspension.md`, "A failure at the entry"):
            // a run that failed at its entry, which no configured condition ended, settles as a
            // condition of its instance: its identity's `F` marked `i…`, its counts given back, no
            // streak, no retry, no pause and no rerun owed. Fix round 4 (ruling 1): every one.
            let entry_input = match decision {
                ConditionDecision::Ordinary
                    if matches!(entry, Some(EntrySettlement::AtEntry { .. })) =>
                {
                    entry_failure_input(input)
                }
                ConditionDecision::Ordinary
                | ConditionDecision::Condition(_)
                | ConditionDecision::Exhausted { .. } => None,
            };
            let entry_condition = match &entry_input {
                Some(entry_input) => policy.entry_condition(decision_id, entry_input)?,
                None => None,
            };
            let (decision, input) = match (entry_condition, &entry_input) {
                (Some(condition), Some(entry_input)) => {
                    (ConditionDecision::Condition(condition), entry_input)
                }
                _ => (decision, input),
            };
            let condition = match decision {
                ConditionDecision::Condition(condition) => Some(condition),
                ConditionDecision::Ordinary | ConditionDecision::Exhausted { .. } => None,
            };
            // #503 PACE (register §1.545, ruling 2): the end of the activity window the run's
            // admission was committed in, its pair's window, read before the record is committed
            // (the dispatch then has its record, and none is read); only a failure needs it.
            let pacing_window_end = match input {
                PolicyExecutionInput::Failed { .. } => {
                    policy.dispatch_window_end(decision_id)?.unwrap_or_default()
                }
                PolicyExecutionInput::Succeeded | PolicyExecutionInput::Stopped { .. } => 0,
            };
            let (data, recorded_now) = match policy.prepare_execution(
                decision_id,
                observed_at_unix_ms,
                runtime_ms,
                budget_elapsed_ms,
                input,
                &perf_context,
                condition,
            )? {
                PolicyExecutionPreparation::New(data) => {
                    let links = match context {
                        Some(context) => self.policy_run_event_links(context)?,
                        None => self.events.system_links()?,
                    };
                    #[cfg(test)]
                    self.consume_scheduled_policy_checkpoint_for_test(context)?;
                    #[cfg(test)]
                    fail_policy_execution_append_for_test()?;
                    #[cfg(test)]
                    self.take_policy_execution_append_failure_for_test()?;
                    // The stored severity is the record's category: its failure's, or its event
                    // type's for a success (Workflow #378 A2-P).
                    if let Err(error) = self.append_event_raw(
                        EventSeverity::Info,
                        EventSource::Scheduler,
                        OriginModule::Policy,
                        EventActor::Scheduler,
                        links,
                        match budget_elapsed_ms {
                            // #385 P-k (register P6): the wall time and the budget time compared.
                            Some(budget_elapsed_ms) => {
                                PolicyPayloadDraft::execution_recorded_with_elapsed(
                                    data.clone(),
                                    runtime_ms,
                                    budget_elapsed_ms,
                                    AuditInput::new(),
                                )
                            }
                            None => PolicyPayloadDraft::execution_recorded(
                                data.clone(),
                                AuditInput::new(),
                            ),
                        },
                    ) {
                        return Err(self.realign_policy_dispatches(&mut policy, error));
                    }
                    #[cfg(test)]
                    policy_crash_test_barrier("after_policy_execution");
                    policy
                        .commit_execution(&data, budget_elapsed_ms, false)
                        .map_err(RuntimeHostError::into_fatal)?;
                    policy.queue_rerun_signal(&data, decision);
                    (data, true)
                }
                PolicyExecutionPreparation::Replay(data) => (data, false),
            };
            // Workflow #463 U1b (`contracts/policy-suspension.md`, "A failure that pauses at its
            // first occurrence"): a run that began its package, recorded now as a success or as a
            // failure no condition ended, counts in its pair's break-in of the content it was
            // prepared with; a stop, a condition end, a replay and a run that never began its
            // package (no content above) count nothing. The value record below carries it.
            let counts_in_break_in = match &data.outcome {
                PolicyExecutionOutcome::Succeeded { .. } => true,
                PolicyExecutionOutcome::Failed { failure } => failure.condition.is_none(),
                PolicyExecutionOutcome::Stopped { .. } => false,
            };
            if recorded_now
                && counts_in_break_in
                && let Some(content) = &break_in_content
            {
                policy.note_break_in_run(decision_id, content, data.observed_at_unix_ms)?;
            }
            self.finish_policy_dispatch_outcome(&mut policy, &data, context, cache_update)?;
            self.record_policy_values(&mut policy)?;
            // The settled run's four settlement facts (Workflow #308 slice 5b); none for a stopped
            // run (Workflow #429 R-6b2).
            let settlement = settlement_of(&policy, &data)?;
            let rerun_signals = policy.take_rerun_signals();
            // PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): the pause this
            // settlement recorded, when it holds its pair (and any a reconciliation queued before
            // it), written and told below.
            let pause_signals = policy.take_pause_signals();
            // Workflow #490 ENTRY-A fix round 4 (rulings 3 and 5): what the policy knows of the
            // run's task, which its pair's count reads: its rule's `escalation_threshold` (only for
            // a failure at the entry) and whether it is a store update package's task (fix round
            // 5, ruling 4: whatever the run's end).
            let entry_rule = EntryRule {
                threshold: if matches!(entry, Some(EntrySettlement::AtEntry { .. })) {
                    policy.dispatch_escalation_threshold(decision_id)?
                } else {
                    u16::MAX
                },
                store_task: policy.is_store_task(&data.task_id),
            };
            // #503 PACE (register §1.545, rulings 1 and 4): what the policy knows of the run's
            // dispatch and task, which its pair's pacing reads: the window above, its rule's
            // `escalation_threshold` in the dispatch's catalog generation (only for a failure no
            // condition settled) and whether it is a store update package's task.
            let pacing_rule = PacingRule {
                window_end: pacing_window_end,
                threshold: match &data.outcome {
                    PolicyExecutionOutcome::Failed { failure } if failure.condition.is_none() => {
                        policy.dispatch_escalation_threshold(decision_id)?
                    }
                    PolicyExecutionOutcome::Failed { .. }
                    | PolicyExecutionOutcome::Succeeded { .. }
                    | PolicyExecutionOutcome::Stopped { .. } => u16::MAX,
                },
                store_task: entry_rule.store_task,
            };
            drop(policy);
            // Workflow #490 ENTRY-A: a run recorded now counts in or starts again its pair's
            // count, and one that failed at its entry blocks its instance, under the policy outcome
            // gate the evaluation reads the blocks under. The execution is committed, so a failure
            // here is fatal, as the settlement facts' is.
            if recorded_now {
                let laddered = self
                    .settle_entry(&data, entry, context, entry_rule)
                    .map_err(RuntimeHostError::into_fatal)?;
                // #503 PACE (register §1.545): the run counts in or starts again its pair's pacing,
                // under the same gate the evaluation reads the pairs under; an interrupted
                // settlement leaves the pair as it is. Fatal for the same reason. #503 LADDER-HOLD:
                // with the end of the cool-down window its failure met the ladder in.
                if settled_by == SettledBy::Run {
                    self.settle_failure_pacing(&data, context, pacing_rule, laddered)
                        .map_err(RuntimeHostError::into_fatal)?;
                }
            }
            if let Some(settlement) = settlement {
                self.record_policy_settlement_facts(&settlement)?;
            }
            // Workflow #386 SR-2b-1: an exhausted condition termination's `policy_rerun_exhausted`
            // (and any a reconciliation queued before it). The execution is committed, so a
            // failure here is fatal, as the settlement facts' is.
            for signal in rerun_signals {
                self.record_policy_planning_signal(signal)
                    .map_err(RuntimeHostError::into_fatal)?;
            }
            // PAUSE-LOUD: a pause is written once and told where its record is new. The execution
            // is committed, so a failure here is fatal, as the settlement facts' is.
            #[cfg(test)]
            let pause_signals = if super::SETTLE_UNTOLD_FOR_TEST.with(std::cell::Cell::get) {
                Vec::new()
            } else {
                pause_signals
            };
            self.record_pause_signal_list(pause_signals)
                .map_err(RuntimeHostError::into_fatal)?;
            // SCH-M ED-2 (frozen model v1.0 §3.4 D-13): a successful scheduled run's duration
            // becomes a sample of its package on its instance, once, at the settlement that
            // recorded its execution.
            if recorded_now {
                self.record_run_duration_sample(&data)?;
            }
            Ok(data)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    // Caller holds policy_outcome_gate across execution, completion and cache publication.
    fn finish_policy_dispatch_outcome(
        &self,
        policy: &mut PolicyHost,
        data: &PolicyExecutionEventData,
        context: Option<&PolicyRunContext>,
        cache_update: PolicyOutcomeCacheUpdate<'_>,
    ) -> RuntimeHostResult<()> {
        let decision_id = &data.decision_id;
        if policy.dispatch_needs_completion(decision_id)? {
            let (dispatch, admission) = policy.completion_data(decision_id)?;
            let completes_decision = |event: &PersistedEvent| {
                matches!(
                    event.payload(),
                    EventPayload::Policy(PolicyPayload::DispatchCompleted(payload))
                        if payload.decision_id() == decision_id.as_str()
                )
            };
            // A scheduled run's completion carries that run's links, whether this host or the
            // ledger's settlement recovery appended it: read them through the link index
            // (Workflow #317 item C). Without a run context every completion is read.
            // #419 LN-WS-F (fix round 1, review H1): this read comes after the run's execution
            // record is appended and committed, so it stays fatal, with the ledger's code as its
            // cause (`SettlementRead::Fatal`): skipped, it would leave the settlement half applied
            // (no completion, result cache, value records, settlement facts or duration sample).
            // Incident 12-27 (`contracts/ledger-observer.md` §9.1): so it waits for a busy writer.
            let waits = self.ledger.waive_reply_limit_on_this_thread();
            let completions = match context {
                Some(context) => {
                    #[cfg(test)]
                    let _around = super::around_read_for_test(&AROUND_COMPLETION_READ);
                    linked_policy_run_events(
                        &self.ledger,
                        SettlementRead::Fatal,
                        EventQuery {
                            event_type: Some(EventType::PolicyDispatchCompleted),
                            correlation_id: Some(context.correlation_id()),
                            task_id: Some(context.task_id()),
                            run_id: Some(context.run_id()),
                            ..EventQuery::default()
                        },
                        u64::MAX,
                        2,
                        HostLocation::ReadPolicyDispatchCompletion,
                        completes_decision,
                    )?
                }
                // LN-5 (#422, LEAN-L §3.3): the type's history is read page by page.
                None => self
                    .ledger
                    .latest_sequence()
                    .and_then(|through| {
                        crate::recovery_read::read_pages(
                            &self.ledger,
                            &EventQuery {
                                event_type: Some(EventType::PolicyDispatchCompleted),
                                ..EventQuery::default()
                            },
                            through,
                            self.ledger.history_page_events(),
                        )
                    })
                    .map_err(|_| ledger_error(HostLocation::ReadPolicyDispatchCompletion))?
                    .into_iter()
                    .filter(|event| completes_decision(event))
                    .collect::<Vec<_>>(),
            };
            drop(waits);
            let completion = match completions.as_slice() {
                [completion] => completion.clone(),
                [] => {
                    let links = match context {
                        Some(context) => self.policy_run_event_links(context)?,
                        None => self.events.system_links()?,
                    };
                    match self.append_event_raw(
                        EventSeverity::Info,
                        EventSource::Scheduler,
                        OriginModule::Policy,
                        EventActor::Scheduler,
                        links,
                        PolicyPayloadDraft::dispatch_completed(
                            dispatch,
                            admission,
                            AuditInput::new(),
                        ),
                    ) {
                        Ok(completion) => completion,
                        Err(error) => return Err(self.realign_policy_dispatches(policy, error)),
                    }
                }
                _ => {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyDispatchCompletionNotUnique,
                        HostLocation::CompletePolicyDispatchOutcome,
                    ));
                }
            };
            #[cfg(test)]
            policy_crash_test_barrier("after_policy_completion");
            policy
                .complete_dispatch(decision_id, &completion)
                .map_err(RuntimeHostError::into_fatal)?;
        }
        #[cfg(test)]
        self.wait_policy_outcome_transition_test_hook()?;
        self.apply_policy_outcome_cache_update(cache_update, data)?;
        lock(
            &self.policy_dispatch_clocks,
            HostLocation::ClearPolicyDispatchStart,
        )?
        .remove(decision_id);
        Ok(())
    }

    /// Workflow #422 LN-3: [`record_policy_values`] on this host's ledger.
    pub(super) fn record_policy_values(&self, policy: &mut PolicyHost) -> RuntimeHostResult<()> {
        record_policy_values(
            policy,
            &self.ledger,
            &self.events,
            HostLocation::AppendRuntimeEvent,
        )
    }

    /// Workflow #191 U5-F1 (I-W c): an execution or completion append that returned an error
    /// may still have reached the ledger, so the caller re-aligns the policy projection with
    /// the whole ledger under the guard it appended under, then returns the append error. A
    /// failed re-alignment is fatal, marked here, and joined to the append error.
    fn realign_policy_dispatches(
        &self,
        policy: &mut PolicyHost,
        error: RuntimeHostError,
    ) -> RuntimeHostError {
        let Err(refresh) = policy.refresh_dispatches(&self.ledger) else {
            return error;
        };
        let refresh = refresh.into_fatal();
        let marked = self.fatal.mark(refresh.clone());
        let error = error.with_complete_failure(
            crate::error::RuntimeFailureRelation::LifecycleRecord,
            refresh,
        );
        match marked {
            Ok(()) => error,
            Err(mark) => error
                .with_complete_failure(crate::error::RuntimeFailureRelation::LifecycleRecord, mark),
        }
    }

    pub(super) fn policy_run_event_links(
        &self,
        context: &PolicyRunContext,
    ) -> RuntimeHostResult<EventLinksDraft> {
        let request = context.request().validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::PolicyRunRequestInvalid,
                HostLocation::BuildPolicyRunEventLinks,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let action_id = self.events.action_id()?;
        Ok(
            RuntimeRunLinks::new(context.issued_task_id(), context.issued_run_id()).apply(
                self.events.request_links(
                    &request,
                    Some(context.lease_token().instance_id()),
                    Some(context.lease_token().lease_id()),
                    Some(action_id),
                ),
            ),
        )
    }

    #[cfg(test)]
    fn wait_policy_outcome_transition_test_hook(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.policy_outcome_transition_test_hook,
            crate::codes::test_spellings::TestLocation::ReadPolicyOutcomeTransitionTestHook,
        )?
        .take();
        if let Some(hook) = hook {
            hook.completion_committed.wait();
            hook.resume.wait();
        }
        Ok(())
    }
}

/// Workflow #369 E3: what the start's settlement reads besides the ledger and the runs whose
/// lease ended without a run-linked release, which are a parameter of their own (Workflow #427-A
/// fix 2, re-review M-1: the online reconciliation passes its own).
pub(super) struct StartSettlement {
    /// The dispatches the start could not settle, each with its refusal's code.
    pub(super) unsettled: Vec<UnsettledDispatch>,
    /// UNSET-2 (register §1.296): the dispatches the start settled although an earlier start
    /// refused them, each with that earlier refusal's record (`record_late_settlements`).
    pub(super) settled_late: Vec<LateSettlement>,
    /// Test only: the run whose settlement the start refuses as the ledger would.
    #[cfg(test)]
    pub(super) refuse_run_for_test: Option<RunId>,
}

/// Workflow #427-A fix 1 (review M1): what the reconciliation read of an abandoned run's lease.
enum AbandonedRunEnd {
    /// Its lease is still active or not granted, ended in more than one way, or has a run-linked
    /// release that does not record `not_performed`: it is not settled here.
    Waiting,
    /// Its one run-linked release records `not_performed`: it is ready to settle.
    Released,
    /// Fix 2 (re-review M-1): its lease ended in one way without a run-linked release, at this
    /// time: it is ready to settle from that end, and no release is written (as at start).
    EndedWithoutRelease(u64),
}

/// UNSET-2 (register §1.296): a dispatch the start settled as interrupted although an earlier
/// start refused its settlement, with the outcome of that start's
/// `policy_settlement_dispatch_unsettled` record.
pub(super) struct LateSettlement {
    pub(super) decision_id: String,
    /// Incident 12-27: the sequence of its dispatch intent, as the dispatch journal held it when it
    /// was settled (the journal may let a late settlement go).
    pub(super) intent_sequence: Option<u64>,
    pub(super) refusal: Outcome,
}

/// Workflow #369 E3 (#670 safety net): a dispatch the start could not settle.
pub(super) struct UnsettledDispatch {
    pub(super) decision_id: String,
    /// Incident 12-27: the sequence of its dispatch intent, as the dispatch journal holds it.
    pub(super) intent_sequence: Option<u64>,
    /// The code of the refusal, as the host or the ledger relays it.
    pub(super) cause: &'static str,
}

/// The refusals of one run's recovered settlement that the start records instead of failing
/// (#670 safety net): the host's own checks of the run's facts and outcome, and the ledger's
/// explicit settlement refusals (`actingcommand_ledger::SCHEDULED_SETTLEMENT_REFUSALS`, which the
/// ledger raises as non-terminal). Every other failure, among them a ledger that cannot be read
/// or written, stays fatal.
const PER_RUN_SETTLEMENT_REFUSALS: [&str; 10] = [
    HostCode::PolicyRunIdentityMissing.as_str(),
    HostCode::PolicyRunLeaseFactNotUnique.as_str(),
    HostCode::PolicyRunReleaseFactNotUnique.as_str(),
    HostCode::PolicyRunFailureSeverityAmbiguous.as_str(),
    HostCode::PolicyRunTerminalInvalid.as_str(),
    HostCode::PolicyRunTerminalConflict.as_str(),
    HostCode::PolicyRunTaskRequestNotUnique.as_str(),
    HostCode::PolicyExecutionClockRegressed.as_str(),
    HostCode::PolicyExecutionRecoveryConflict.as_str(),
    HostCode::PolicyExecutionRecoveryOutcomeConflict.as_str(),
];

fn per_run_settlement_refusal(error: &RuntimeHostError) -> bool {
    PER_RUN_SETTLEMENT_REFUSALS.contains(&error.code())
        || actingcommand_ledger::is_scheduled_settlement_refusal_code(error.code())
}

/// A ledger refusal of one run's recovered settlement keeps its code (#670 safety net); any
/// other ledger failure is `ledger_failure` with the ledger's own code, values and operation as its
/// cause (incident 12-27: without it, two failed starts named no reason).
fn settlement_refusal_or_ledger_error(
    error: &actingcommand_ledger::GlobalLedgerError,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    let operation: Location = operation.into();
    if error.is_scheduled_settlement_refusal() {
        RuntimeHostError::relayed_fatal(
            error.code(),
            operation.as_str(),
            RuntimeErrorCode::LedgerFailure,
        )
    } else {
        ledger_error_caused_by(operation, error)
    }
}

/// Workflow #422 LN-3 (`contracts/ledger-observer.md` §11.3): appends one value record for every
/// key of the decision memory whose state changed (a dispatch pair, `policy.control_state_recorded`;
/// an instance's activity profile, `policy.activity_state_recorded`), each with the key's complete
/// state, under the policy guard the change was made under, through the ledger's append path. A
/// record the ledger did not take stays unrecorded and fails at `operation`.
pub(super) fn record_policy_values(
    policy: &mut PolicyHost,
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    operation: HostLocation,
) -> RuntimeHostResult<()> {
    for (key, record) in policy.changed_value_records()? {
        let payload = match &record {
            PolicyValueRecord::Control(state) => PolicyPayloadDraft::control_state_recorded(
                state.as_ref().clone(),
                AuditInput::new(),
            ),
            PolicyValueRecord::Activity(state) => {
                PolicyPayloadDraft::activity_state_recorded(state.clone(), AuditInput::new())
            }
        };
        let draft = events.draft(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Policy,
            EventActor::Scheduler,
            events.system_links()?,
            payload,
        )?;
        // #422 LN-WS (R4): the failure keeps the ledger's code as its cause.
        let appended = ledger
            .append(events.sanitize(draft)?)
            .map_err(|error| ledger_error_caused_by(operation, &error))?;
        policy.note_value_recorded(key, record, appended.sequence());
    }
    Ok(())
}

/// `ended_without_release`: the runs whose lease ended without a run-linked release, with the
/// time it ended (`recover_unreleased_policy_runs`). `rule`: the `scheduling.rerun` values a run
/// settled from its terminal decides its `condition` by (Workflow #386 SR-2b-1).
pub(super) fn reconcile_policy_dispatches(
    policy: &mut PolicyHost,
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    ended_without_release: &BTreeMap<String, u64>,
    start: &mut StartSettlement,
    rule: &ConditionRule,
) -> RuntimeHostResult<()> {
    reconcile_scheduled_policy_outcomes(policy, ledger, ended_without_release, start, rule)?;
    for decision_id in policy.pending_dispatch_completions() {
        let execution = policy.execution_data(&decision_id)?;
        let intent_sequence = policy.dispatch_intent_sequence(&decision_id);
        let completion = match ledger
            .reconcile_scheduled_policy_settlement(execution.clone(), intent_sequence)
        {
            Ok(completion) => completion,
            // #670 safety net: as for an outcome, a refused completion is recorded.
            Err(error) if error.is_scheduled_settlement_refusal() => {
                policy.quarantine_dispatch(&decision_id);
                start.unsettled.push(UnsettledDispatch {
                    decision_id,
                    intent_sequence,
                    cause: error.code(),
                });
                continue;
            }
            Err(error) => {
                return Err(ledger_error_caused_by(
                    HostLocation::ReconcilePolicyDispatches,
                    &error,
                ));
            }
        };
        policy.complete_dispatch(&decision_id, &completion)?;
        // UNSET-2 (register §1.296): a late settlement whose completion a cut start left to
        // this one is closed here, so this start records who closed it, as the settling start
        // would have (`record_late_settlements`). Its run is read by the completion's links.
        let refusal = crate::policy_host::late_settlement_refusal(
            ledger,
            &execution,
            completion.links().task_id(),
            completion.links().run_id(),
            completion.sequence(),
        )
        .map_err(|error| {
            SettlementRead::Fatal.error(&error, HostLocation::ReconcilePolicyDispatches)
        })?
        .and_then(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(record)) => Some(record.outcome().clone()),
            _ => None,
        });
        if let Some(refusal) = refusal {
            start.settled_late.push(LateSettlement {
                decision_id,
                intent_sequence,
                refusal,
            });
        }
    }
    policy.refresh_dispatches(ledger)?;
    let pending = policy.pending_dispatches();
    if pending.is_empty() {
        return record_policy_values(
            policy,
            ledger,
            events,
            HostLocation::ReconcilePolicyDispatches,
        );
    }
    // Every read below is pinned to one position and goes through an index (Workflow #317
    // rf2), never the whole ledger; the original predicates still select the events.
    let through = ledger
        .latest_sequence()
        .map_err(|error| ledger_error_caused_by(HostLocation::ReconcilePolicyDispatches, &error))?;
    // #419 LN-WS-F (fix round 1): the start's reads, after its settlements, stay fatal.
    for dispatch in pending {
        let intent = policy_dispatch_intent(
            ledger,
            SettlementRead::Fatal,
            &dispatch.data.decision_id,
            Some(dispatch.intent_sequence),
            through,
            HostLocation::ReconcilePolicyDispatches,
        )?;
        let lease_granted = !linked_policy_run_events(
            ledger,
            SettlementRead::Fatal,
            EventQuery {
                from_sequence: Some(intent.sequence().saturating_add(1)),
                to_sequence: Some(through),
                event_type: Some(EventType::LeaseGranted),
                instance_id: intent.links().instance_id().copied(),
                request_id: intent.links().request_id().copied(),
                correlation_id: intent.links().correlation_id().copied(),
                ..EventQuery::default()
            },
            through,
            1,
            HostLocation::ReconcilePolicyDispatches,
            |event| {
                event.sequence() > intent.sequence()
                    && event.event_type() == EventType::LeaseGranted
                    && event.links().request_id() == intent.links().request_id()
                    && event.links().correlation_id() == intent.links().correlation_id()
                    && event.links().instance_id() == intent.links().instance_id()
            },
        )?
        .is_empty();
        let effect = if lease_granted {
            EffectDisposition::Indeterminate
        } else {
            EffectDisposition::NotPerformed
        };
        let draft = events.draft(
            EventSeverity::Error,
            EventSource::Scheduler,
            OriginModule::Policy,
            EventActor::Scheduler,
            events.system_links()?,
            PolicyPayloadDraft::dispatch_rejected(dispatch.data, effect, AuditInput::new()),
        )?;
        let draft = events.sanitize(draft)?;
        ledger.append(draft).map_err(|error| {
            ledger_error_caused_by(HostLocation::ReconcilePolicyDispatches, &error)
        })?;
    }
    policy.refresh_dispatches(ledger)?;
    record_policy_values(
        policy,
        ledger,
        events,
        HostLocation::ReconcilePolicyDispatches,
    )
}

fn reconcile_scheduled_policy_outcomes(
    policy: &mut PolicyHost,
    ledger: &GlobalLedger,
    ended_without_release: &BTreeMap<String, u64>,
    start: &mut StartSettlement,
    rule: &ConditionRule,
) -> RuntimeHostResult<()> {
    let pending = policy.pending_dispatch_outcomes();
    // At start nothing is skipped: any failure but a per-run refusal fails the start.
    reconcile_scheduled_policy_outcomes_for(
        policy,
        ledger,
        pending,
        ended_without_release,
        Some(start),
        rule,
    )
    .map(|_| ())
}

/// `ended_without_release`: the runs whose lease ended without a run-linked release (a
/// transfer, an expiry, both, or a release without run links), with the time it ended; no
/// release is written for them, and a run among them with no terminal is settled as
/// interrupted from that time. The start passes the table its recovery found
/// (`recover_unreleased_policy_runs`), the online reconciliation the one this tick's recovery
/// of the abandoned runs found (`recover_abandoned_policy_runs`; Workflow #427-A fix 2,
/// re-review M-1).
/// `start`: the start's settlement context (`None` online). #419 LN-WS-F (R1): online, a
/// settlement whose read the writer did not answer in time, or stopped at its budget, did nothing
/// (all its reads come before its one write, and the policy is changed only after that write).
/// That first unanswered read ends this tick's reads (fix round 1, review L1): it and the
/// settlements after it stay pending and are read again at the next tick, and its failure is
/// returned. Online the reads are tolerant (`SettlementRead::Tolerant`); at start they are fatal
/// (`SettlementRead::Fatal`), as before #419 LN-WS-F, and every such failure fails the start.
/// Incident 12-27: a busy writer is no such failure at start: the start waives the reply limit
/// (`RuntimeHost::start_with_provider`), so its reads wait for the writer as the settlement's write
/// does, and every open dispatch is settled in the one start.
/// `rule`: the `scheduling.rerun` values a run settled from its terminal decides its
/// `condition` by (Workflow #386 SR-2b-1).
fn reconcile_scheduled_policy_outcomes_for(
    policy: &mut PolicyHost,
    ledger: &GlobalLedger,
    pending: Vec<String>,
    ended_without_release: &BTreeMap<String, u64>,
    mut start: Option<&mut StartSettlement>,
    rule: &ConditionRule,
) -> RuntimeHostResult<Option<RuntimeHostError>> {
    if pending.is_empty() {
        return Ok(None);
    }
    let read = if start.is_some() {
        SettlementRead::Fatal
    } else {
        SettlementRead::Tolerant
    };
    // Every read below is pinned to one position and goes through an index (Workflow #317
    // rf2), never the whole ledger; the original predicates still select the events.
    let through = match ledger.latest_sequence() {
        Ok(through) => through,
        Err(error) => {
            let error = read.error(&error, HostLocation::ReconcilePolicyOutcomes);
            if unanswered_ledger_read(&error) {
                return Ok(Some(error));
            }
            return Err(error);
        }
    };
    for decision_id in pending {
        // #419 LN-WS-F (R2): the intent from the sequence the dispatch journal holds.
        let intent_sequence = policy.dispatch_intent_sequence(&decision_id);
        // UNSET-2 (register §1.296): a settled run's earlier refusal, when an earlier start refused
        // to settle it (`late_settlement_refusal`).
        let settled = (|| -> RuntimeHostResult<Option<Outcome>> {
            let intent = &policy_dispatch_intent(
                ledger,
                read,
                &decision_id,
                intent_sequence,
                through,
                HostLocation::ReconcilePolicyOutcomes,
            )?;
            let (
                Some(instance_id),
                Some(request_id),
                Some(correlation_id),
                Some(task_id),
                Some(run_id),
            ) = (
                intent.links().instance_id(),
                intent.links().request_id(),
                intent.links().correlation_id(),
                intent.links().task_id(),
                intent.links().run_id(),
            )
            else {
                return Err(policy_admission_fatal(
                    HostCode::PolicyRunIdentityMissing,
                    HostLocation::ReconcilePolicyOutcomes,
                ));
            };
            let lease_grants = linked_policy_run_events(
                ledger,
                read,
                EventQuery {
                    to_sequence: Some(through),
                    event_type: Some(EventType::LeaseGranted),
                    instance_id: Some(*instance_id),
                    request_id: Some(*request_id),
                    correlation_id: Some(*correlation_id),
                    task_id: Some(*task_id),
                    run_id: Some(*run_id),
                    ..EventQuery::default()
                },
                through,
                2,
                HostLocation::ReconcilePolicyOutcomes,
                |event| {
                    event.event_type() == EventType::LeaseGranted
                        && event.links().instance_id() == Some(instance_id)
                        && event.links().request_id() == Some(request_id)
                        && event.links().correlation_id() == Some(correlation_id)
                        && event.links().task_id() == Some(task_id)
                        && event.links().run_id() == Some(run_id)
                },
            )?;
            let [lease_granted] = lease_grants.as_slice() else {
                return Err(policy_admission_fatal(
                    HostCode::PolicyRunLeaseFactNotUnique,
                    HostLocation::ReconcilePolicyOutcomes,
                ));
            };
            let Some(lease_id) = lease_granted.links().lease_id() else {
                return Err(policy_admission_fatal(
                    HostCode::PolicyRunIdentityMissing,
                    HostLocation::ReconcilePolicyOutcomes,
                ));
            };
            let mut terminals = Vec::new();
            for terminal_type in [
                EventType::TaskCompleted,
                EventType::TaskFailed,
                EventType::TaskCancelled,
            ] {
                if terminals.len() > 1 {
                    break;
                }
                terminals.extend(linked_policy_run_events(
                    ledger,
                    read,
                    EventQuery {
                        to_sequence: Some(through),
                        event_type: Some(terminal_type),
                        correlation_id: Some(*correlation_id),
                        task_id: Some(*task_id),
                        run_id: Some(*run_id),
                        lease_id: Some(*lease_id),
                        ..EventQuery::default()
                    },
                    through,
                    2 - terminals.len(),
                    HostLocation::ReconcilePolicyOutcomes,
                    |event| {
                        matches!(
                            event.event_type(),
                            EventType::TaskCompleted
                                | EventType::TaskFailed
                                | EventType::TaskCancelled
                        ) && event.links().correlation_id() == Some(correlation_id)
                            && event.links().task_id() == Some(task_id)
                            && event.links().run_id() == Some(run_id)
                            && event.links().lease_id() == Some(lease_id)
                    },
                )?);
            }
            // Workflow #369 E3 (coordinator ruling on #670's open case): a run that has a terminal
            // is settled from it, whatever the order of its lease end; only a run with no terminal
            // is settled as interrupted, from its run-linked release or from the end that already
            // ended its lease. The ledger records what happened, so a known outcome is never
            // replaced by an interruption. A run is settled once its lease end is known: its one
            // run-linked release (its own, or the one the start recovered), or the one end the
            // start or the online recovery of an abandoned run found without one
            // (`ended_without_release`: a transfer, an expiry, both, or a release without run
            // links; Workflow #427-A fix 2). Otherwise its dispatch stays open, and the start
            // records it (`record_open_scheduled_dispatches`).
            let run_releases = linked_policy_run_events(
                ledger,
                read,
                EventQuery {
                    to_sequence: Some(through),
                    event_type: Some(EventType::LeaseReleased),
                    instance_id: Some(*instance_id),
                    correlation_id: Some(*correlation_id),
                    task_id: Some(*task_id),
                    run_id: Some(*run_id),
                    lease_id: Some(*lease_id),
                    ..EventQuery::default()
                },
                through,
                2,
                HostLocation::ReconcilePolicyOutcomes,
                |event| {
                    run_lease_release_matches(
                        event,
                        instance_id,
                        correlation_id,
                        task_id,
                        run_id,
                        lease_id,
                    )
                },
            )?;
            let released_at = match run_releases.as_slice() {
                [] => None,
                [release] => Some(release.timestamp_unix_ms()),
                _ => {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunReleaseFactNotUnique,
                        HostLocation::ReconcilePolicyOutcomes,
                    ));
                }
            };
            let Some(lease_ended_at) =
                released_at.or_else(|| ended_without_release.get(&decision_id).copied())
            else {
                return Ok(None);
            };
            let (observed_at_unix_ms, input, runtime_ms) = match terminals.as_slice() {
                [terminal] if terminal.event_type() == EventType::TaskCompleted => {
                    let runtime_ms =
                        recovered_scheduled_task_runtime_ms(ledger, read, through, terminal)?;
                    (
                        terminal.timestamp_unix_ms(),
                        PolicyExecutionInput::Succeeded,
                        runtime_ms,
                    )
                }
                [terminal] if terminal.event_type() == EventType::TaskFailed => {
                    let EventPayload::Task(TaskPayload::Semantic(payload)) = terminal.payload()
                    else {
                        return Err(policy_admission_fatal(
                            HostCode::PolicyRunTerminalInvalid,
                            HostLocation::ReconcilePolicyOutcomes,
                        ));
                    };
                    let TaskSemanticFact::TerminalCommitted {
                        task_result: TaskOutcome::Failure,
                        outcome: Some(outcome),
                        failure_severe,
                        ..
                    } = payload.fact()
                    else {
                        return Err(policy_admission_fatal(
                            HostCode::PolicyRunTerminalInvalid,
                            HostLocation::ReconcilePolicyOutcomes,
                        ));
                    };
                    let runtime_ms =
                        recovered_scheduled_task_runtime_ms(ledger, read, through, terminal)?;
                    // Workflow #429 R-6b2 (register §1.314 R6B-7): a scheduled run's terminal
                    // with `contained_task_cancelled` is a stop's, so the run settles `stopped`
                    // from it, as the live settlement settles it and the ledger's recovery rule
                    // accepts it; `runtime_ms` is measured as a failure's.
                    let input = if outcome.is(RuntimeErrorCode::ContainedTaskCancelled) {
                        PolicyExecutionInput::Stopped {
                            outcome: outcome.without_causes(),
                        }
                    } else {
                        // Ledger revision 3 (model section 8.1): the class comes from the
                        // terminal through the contract's shared function, as the live
                        // settlement and the ledger read it; the failure is the terminal
                        // outcome's top node (Workflow #378 A2-P).
                        PolicyExecutionInput::Failed {
                            outcome: outcome.without_causes(),
                            failure_identity: None,
                            class: actingcommand_contract::scheduled_failure_class(
                                outcome.code(),
                                *failure_severe,
                            ),
                        }
                    };
                    (terminal.timestamp_unix_ms(), input, runtime_ms)
                }
                [] => (
                    lease_ended_at,
                    PolicyExecutionInput::Failed {
                        outcome: Outcome::new(SharedCode::PolicySettlementInterrupted),
                        failure_identity: None,
                        class: PolicyFailureClass::Severe,
                    },
                    0,
                ),
                _ => {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyRunTerminalConflict,
                        HostLocation::ReconcilePolicyOutcomes,
                    ));
                }
            };
            // Workflow #386 SR-2b-1: a run settled here from its terminal is settled for the
            // first time, so the live settlement's rule decides its `condition` from the
            // terminal's failure code. A run with no terminal (`policy_settlement_interrupted`,
            // Severe) is never ended by a condition.
            // MAINT-HOLD (H7): a run a maintenance page ended settles by its own condition here
            // too; whether its main package started is not known here, so a sensitive task's
            // settles as one that started.
            let decision = match terminals.as_slice() {
                [_] => match policy.maintenance_condition(&decision_id, &input, rule, true)? {
                    Some(condition) => ConditionDecision::Condition(condition),
                    None => policy.decide_condition(&decision_id, &input, rule)?,
                },
                _ => ConditionDecision::Ordinary,
            };
            let condition = match decision {
                ConditionDecision::Condition(condition) => Some(condition),
                ConditionDecision::Ordinary | ConditionDecision::Exhausted { .. } => None,
            };
            // #385 P-k: a run recovered from its terminal has no factor segments left; it is
            // settled on its wall time.
            let data = match policy.prepare_execution(
                &decision_id,
                observed_at_unix_ms,
                runtime_ms,
                None,
                &input,
                &PerformanceContext::unavailable(observed_at_unix_ms),
                condition,
            )? {
                PolicyExecutionPreparation::New(data) => data,
                PolicyExecutionPreparation::Replay(_) => {
                    return Err(policy_admission_fatal(
                        HostCode::PolicyExecutionRecoveryConflict,
                        HostLocation::ReconcilePolicyOutcomes,
                    ));
                }
            };
            // Coordinator ruling on #670 (runtime budget): a run over its admitted runtime budget
            // is recorded with the policy's own rewrite, derived with the policy's rule. A run a
            // condition ended is never re-judged (SR-2a, SCHED §4.2 item 4), nor a stopped run
            // (Workflow #429 R-6b2).
            let runtime_exceeded = condition.is_none()
                && !matches!(input, PolicyExecutionInput::Stopped { .. })
                && policy.runtime_budget_exceeded(&decision_id, runtime_ms)?;
            if !policy_recovery_outcome_matches(&data.outcome, &input, runtime_exceeded) {
                return Err(policy_admission_fatal(
                    HostCode::PolicyExecutionRecoveryOutcomeConflict,
                    HostLocation::ReconcilePolicyOutcomes,
                ));
            }
            #[cfg(test)]
            if start
                .as_ref()
                .is_some_and(|start| start.refuse_run_for_test.as_ref() == Some(run_id))
            {
                return Err(policy_admission_fatal(
                    crate::codes::HostCode::PolicyExecutionRecoveryOutcomeConflict,
                    crate::codes::HostLocation::ReconcilePolicyOutcomes,
                ));
            }
            // UNSET-2 (register §1.296): a run settled as interrupted that an earlier start refused
            // to settle is settled late; read before the settlement's one write, as every read
            // here. Its settlement leaves the decision memory as it was, and every replay of its
            // record reads the same.
            let refusal = crate::policy_host::late_settlement_refusal(
                ledger,
                &data,
                Some(task_id),
                Some(run_id),
                through,
            )
            .map_err(|error| read.error(&error, HostLocation::ReconcilePolicyOutcomes))?
            .and_then(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::Failed(record)) => {
                    Some(record.outcome().clone())
                }
                _ => None,
            });
            let completion = ledger
                .reconcile_scheduled_policy_settlement(data.clone(), Some(intent.sequence()))
                .map_err(|error| {
                    settlement_refusal_or_ledger_error(
                        &error,
                        HostLocation::ReconcilePolicyOutcomes,
                    )
                })?;
            policy
                .commit_execution(&data, None, refusal.is_some())
                .map_err(RuntimeHostError::into_fatal)?;
            // Workflow #386 SR-2b-1: recorded by the start right after its reconciliation, online
            // by the next live settlement or evaluation.
            policy.queue_rerun_signal(&data, decision);
            policy
                .complete_dispatch(&decision_id, &completion)
                .map_err(RuntimeHostError::into_fatal)?;
            Ok(refusal)
        })();
        // Workflow #369 E3 (coordinator ruling on #670, safety net): at start, a run whose
        // settlement the host's recovery or the ledger refuses does not fail the start; its
        // dispatch stays open, out of the pending settlements and the active workloads, and the
        // start records it and pauses its instance (`hold_unsettled_dispatches`). #419 LN-WS-F
        // (R1): online, a read the writer did not answer in time, or stopped at its budget,
        // skips its settlement for this tick, and (fix round 1, review L1) ends this tick's
        // reads: the settlements after it are read at the next tick. Any other failure, at start
        // and online, is returned.
        match settled {
            Ok(None) => {}
            // UNSET-2 (register §1.296): the start records who closed it and why
            // (`record_late_settlements`). Online (`start` is `None`) none is met: a dispatch a
            // start refused to settle stays quarantined, out of the pending settlements, for the
            // life of that host, and the next start settles it.
            Ok(Some(refusal)) => {
                if let Some(start) = start.as_deref_mut() {
                    start.settled_late.push(LateSettlement {
                        decision_id,
                        intent_sequence,
                        refusal,
                    });
                }
            }
            Err(error) => match start.as_deref_mut() {
                Some(start) if per_run_settlement_refusal(&error) => {
                    policy.quarantine_dispatch(&decision_id);
                    start.unsettled.push(UnsettledDispatch {
                        decision_id,
                        intent_sequence,
                        cause: error.code(),
                    });
                }
                None if unanswered_ledger_read(&error) => return Ok(Some(error)),
                _ => return Err(error),
            },
        }
    }
    Ok(None)
}

fn scheduled_admission_release_matches(
    event: &PersistedEvent,
    intent: &PersistedEvent,
    lease_id: &LeaseId,
) -> bool {
    event.event_type() == EventType::LeaseReleased
        && event.links().instance_id() == intent.links().instance_id()
        && event.links().request_id() == intent.links().request_id()
        && event.links().correlation_id() == intent.links().correlation_id()
        && event.links().task_id() == intent.links().task_id()
        && event.links().run_id() == intent.links().run_id()
        && event.links().lease_id() == Some(lease_id)
}

/// The events of one link-indexed query through `through` that `keep` selects, read two per
/// page and stopping at `cap` (Workflow #317 items B and C). The query only narrows the rows
/// read; `keep` is the original predicate over the whole ledger. A failed page read fails in the
/// form `read` names (#419 LN-WS-F fix round 1, review H1).
fn linked_policy_run_events(
    ledger: &GlobalLedger,
    read: SettlementRead,
    query: EventQuery,
    through: u64,
    cap: usize,
    operation: impl Into<Location>,
    mut keep: impl FnMut(&PersistedEvent) -> bool,
) -> RuntimeHostResult<Vec<PersistedEvent>> {
    let operation: Location = operation.into();
    const LINKED_PAGE_EVENTS: usize = 2;
    let mut selected = Vec::new();
    let mut after = 0;
    loop {
        // #422 LN-WS (R4, R5): a fatal failure keeps the ledger's code as its cause. #419
        // LN-WS-F (R1): in the tolerant form, a read the writer did not answer in time, or
        // stopped at its budget, is a request error with the ledger's code.
        let page = ledger
            .query_page(query.clone(), after, through, LINKED_PAGE_EVENTS)
            .map_err(|error| read.error(&error, operation))?;
        let exhausted = page.len() < LINKED_PAGE_EVENTS;
        if let Some(last) = page.last() {
            after = last.sequence();
        }
        for event in page {
            if keep(&event) {
                selected.push(event);
                if selected.len() >= cap {
                    return Ok(selected);
                }
            }
        }
        if exhausted {
            return Ok(selected);
        }
    }
}

/// The one `PolicyDispatchIntent` of `decision_id` through `through`
/// ([`policy_dispatch_intents`]); none or more than one is `policy_dispatch_intent_missing`.
pub(crate) fn policy_dispatch_intent(
    ledger: &GlobalLedger,
    read: SettlementRead,
    decision_id: &str,
    intent_sequence: Option<u64>,
    through: u64,
    operation: impl Into<Location>,
) -> RuntimeHostResult<PersistedEvent> {
    let operation: Location = operation.into();
    let mut intents = policy_dispatch_intents(
        ledger,
        read,
        decision_id,
        intent_sequence,
        through,
        operation,
    )?;
    match (intents.pop(), intents.is_empty()) {
        (Some(intent), true) => Ok(intent),
        _ => Err(policy_admission_fatal(
            HostCode::PolicyDispatchIntentMissing,
            operation,
        )),
    }
}

/// The `PolicyDispatchIntent` records of `decision_id` through `through`, in ledger order, at
/// most two. No link names a decision.
///
/// #419 LN-WS-F (R2): with `intent_sequence`, the sequence the dispatch journal recorded the
/// decision's intent at, the record there is read by its sequence, then every intent under that
/// record's own links (its instance, request, correlation, task and run; #419 DIAG-RUN R1 drives
/// the read by a link index), so the read follows the decision's run, never the intent type's
/// history. A second intent of the decision under the same links (a repeated append) is read.
/// One under other links is not: what keeps it out of the ledger is that a decision id is unique
/// (a SHA-256 over the catalog, task, instance, ledger position, snapshot, time and seed) and that
/// the dispatch journal refuses, as fatal, an appended intent of a decision it already holds
/// (`check_seen_intent`, `policy_decision_identity_conflict`). The journal's load does not see an
/// earlier one (fix round 1, review I1: a start from the value records reads only the intents
/// they name and the tail). A record at `intent_sequence` that is not an intent of the decision
/// is none. Without it (a decision the journal no longer holds), the type's history is paged two
/// records at a time (Workflow #317 rf2), as before. Incident 12-27: the start's reads give it too;
/// they paged that history once for each open dispatch. Every read fails in the form `read` names.
pub(crate) fn policy_dispatch_intents(
    ledger: &GlobalLedger,
    read: SettlementRead,
    decision_id: &str,
    intent_sequence: Option<u64>,
    through: u64,
    operation: impl Into<Location>,
) -> RuntimeHostResult<Vec<PersistedEvent>> {
    let operation: Location = operation.into();
    let Some(at) = intent_sequence else {
        return linked_policy_run_events(
            ledger,
            read,
            EventQuery {
                to_sequence: Some(through),
                event_type: Some(EventType::PolicyDispatchIntent),
                ..EventQuery::default()
            },
            through,
            2,
            operation,
            |event| intent_of_decision(event, decision_id),
        );
    };
    if at == 0 || at > through {
        return Ok(Vec::new());
    }
    let recorded = ledger
        .query_page(
            EventQuery {
                from_sequence: Some(at),
                to_sequence: Some(at),
                event_type: Some(EventType::PolicyDispatchIntent),
                ..EventQuery::default()
            },
            at - 1,
            at,
            1,
        )
        .map_err(|error| read.error(&error, operation))?;
    let Some(intent) = recorded
        .into_iter()
        .find(|event| event.sequence() == at && intent_of_decision(event, decision_id))
    else {
        return Ok(Vec::new());
    };
    let links = intent.links();
    linked_policy_run_events(
        ledger,
        read,
        EventQuery {
            to_sequence: Some(through),
            event_type: Some(EventType::PolicyDispatchIntent),
            instance_id: links.instance_id().copied(),
            request_id: links.request_id().copied(),
            correlation_id: links.correlation_id().copied(),
            task_id: links.task_id().copied(),
            run_id: links.run_id().copied(),
            ..EventQuery::default()
        },
        through,
        2,
        operation,
        |event| intent_of_decision(event, decision_id),
    )
}

/// Whether `event` is a `PolicyDispatchIntent` of `decision_id`.
fn intent_of_decision(event: &PersistedEvent, decision_id: &str) -> bool {
    matches!(
        event.payload(),
        EventPayload::Policy(PolicyPayload::DispatchIntent(payload))
            if payload.decision_id() == decision_id
    )
}

/// #419 LN-WS-F (R1): a tolerant settlement read's ledger failure at `operation`
/// ([`SettlementRead::Tolerant`]): a read the writer did not answer in time, or stopped at its
/// budget, relayed as a request error with the ledger's code (`ledger_read_error`), which fails
/// only this tick's step; any other read failure the fatal `ledger_failure` of `operation` with
/// the ledger's own failure as its cause (#422 LN-WS R4).
fn settlement_read_error(
    error: &actingcommand_ledger::GlobalLedgerError,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    let operation: Location = operation.into();
    tolerant_ledger_read_error(error, operation, || ledger_error(operation))
}

/// #419 LN-WS-F (fix round 1, review H1): the form of a settlement read, which decides how its
/// ledger failure fails. Every caller of `linked_policy_run_events` and
/// `policy_dispatch_intents` names its form, so no read takes another's tolerance by accident.
#[derive(Clone, Copy, Debug)]
pub(crate) enum SettlementRead {
    /// A read before its step writes anything: the reconciliation tick's reads
    /// (`inactive_policy_settlements`, and `reconcile_scheduled_policy_outcomes_for` online). A
    /// read the writer did not answer in time, or stopped at its budget, fails only this tick's
    /// step (`settlement_read_error`); any other failure is fatal, with the ledger's cause.
    /// UNSET-1 (0.12.28): also a start's read of an unsettled dispatch's earlier records
    /// (`unsettled_dispatch_recorded_before`), which such a read leaves holding as before.
    Tolerant,
    /// A read after a commit, or at start: the live settlement's completion read after its
    /// execution record (`finish_policy_dispatch_outcome`), the start's reads and the failure
    /// settlement's (`compare_error_frames`). Every failure is the fatal `ledger_failure` of the
    /// read's operation with the ledger's own failure as its cause (#422 LN-WS R4), as before #419
    /// LN-WS-F. Incident 12-27: a busy writer is no such failure: the start and the two live
    /// settlement steps waive the reply limit around these reads.
    Fatal,
}

impl SettlementRead {
    /// The failure of a read at `operation` that the ledger failed with `error`, in this form.
    fn error(
        self,
        error: &actingcommand_ledger::GlobalLedgerError,
        operation: impl Into<Location>,
    ) -> RuntimeHostError {
        match self {
            Self::Tolerant => settlement_read_error(error, operation),
            Self::Fatal => ledger_error_caused_by(operation, error),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// #419 LN-WS-F, tests: the hook around the reconciliation tick's settlement reads on this
    /// thread, from the first pending settlement's dispatch intent to the end of the selection
    /// (`inactive_policy_settlements`); nothing is written while it lives.
    pub(crate) static AROUND_SETTLEMENT_READS: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
    /// #419 LN-WS-F (fix round 1, review H1), tests: the hook around the next live settlement's
    /// completion read on this thread (`finish_policy_dispatch_outcome`, after the run's
    /// execution record is committed).
    pub(crate) static AROUND_COMPLETION_READ: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
    /// UNSET-1 (0.12.28), tests: the hook around the next start's read, on this thread, of
    /// whether an unsettled dispatch's run already holds its `policy_settlement_dispatch_unsettled`
    /// record (`unsettled_dispatch_recorded_before`); nothing is written while it lives.
    pub(crate) static AROUND_UNSETTLED_RECORD_READ: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
    /// Incident 12-27, tests: the hook around the next start's settlement of the scheduled
    /// dispatches on this thread (`RuntimeHost::start_with_provider`): its reads and its writes.
    pub(crate) static AROUND_START_SETTLEMENT: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
}

/// Whether any effect of this run was started, read through its task and run links.
fn policy_run_effect_started(
    ledger: &GlobalLedger,
    links: &actingcommand_contract::EventLinks,
    through: u64,
) -> RuntimeHostResult<bool> {
    for effect_type in [
        EventType::TaskEffectIntent,
        EventType::TaskEffectCompleted,
        EventType::InputIntent,
        EventType::InputCommitted,
        EventType::InputFailed,
    ] {
        // The reconciliation tick's read (`inactive_policy_settlements`), before anything is
        // written: tolerant.
        let started = linked_policy_run_events(
            ledger,
            SettlementRead::Tolerant,
            EventQuery {
                to_sequence: Some(through),
                event_type: Some(effect_type),
                task_id: links.task_id().copied(),
                run_id: links.run_id().copied(),
                ..EventQuery::default()
            },
            through,
            1,
            HostLocation::SelectPolicySettlements,
            |event| {
                event.links().task_id() == links.task_id()
                    && event.links().run_id() == links.run_id()
                    && matches!(
                        event.event_type(),
                        EventType::TaskEffectIntent
                            | EventType::TaskEffectCompleted
                            | EventType::InputIntent
                            | EventType::InputCommitted
                            | EventType::InputFailed
                    )
            },
        )?;
        if !started.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What the failure path settles a scheduled run as (`scheduled_policy_failure_input`).
enum ScheduledFailureSettlement {
    /// The run's failure: its failed terminal's outcome, or its request error's without one.
    Failed(PolicyExecutionInput),
    /// ISO-5a (#419, ISO-M row A11; fix 1, review M1): the run's sole terminal is its success
    /// `terminal`, written for `request_id`; only its lease end failed after it.
    Succeeded {
        terminal: TerminalEvent,
        request_id: RequestId,
    },
}

pub(super) fn recover_authoritative_policy_outcomes(
    policy: &PolicyHost,
    ledger: &GlobalLedger,
) -> RuntimeHostResult<BTreeMap<(String, String), AuthoritativeSchedulingOutcome>> {
    // Workflow #191 A2 / #330 H1: only each pair's latest completed run decides its outcome.
    let mut completed = policy.latest_completed_policy_runs(MAX_AUTHORITATIVE_POLICY_OUTCOMES)?;
    completed.sort_by_key(|run| run.completion_sequence);
    let ledger_position = ledger
        .latest_sequence()
        .map_err(|_| ledger_error(HostLocation::RecoverPolicyOutcomePosition))?;
    let mut outcomes = BTreeMap::new();
    for run in completed {
        let key = (run.catalog_task_id.clone(), run.instance_alias.clone());
        // Workflow #429 R-6b (register §1.314 R6B-6): a stopped run projects no outcome record,
        // as a failed run projects none; its terminal is a `task.failed`.
        if matches!(
            run.execution_outcome,
            PolicyExecutionOutcome::Failed { .. } | PolicyExecutionOutcome::Stopped { .. }
        ) {
            outcomes.remove(&key);
            continue;
        }
        let terminal = recover_scheduled_terminal(ledger, &run)?.ok_or_else(|| {
            policy_admission_fatal(
                HostCode::PolicyRunTerminalMissing,
                HostLocation::RecoverPolicySchedulingOutcomes,
            )
        })?;
        let EventPayload::Task(TaskPayload::Semantic(payload)) = terminal.payload() else {
            return Err(policy_admission_fatal(
                HostCode::PolicyRunTerminalInvalid,
                HostLocation::RecoverPolicySchedulingOutcomes,
            ));
        };
        let TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Success,
            outcome: None,
            scheduling_disposition: Some(_),
            ..
        } = payload.fact()
        else {
            return Err(policy_admission_fatal(
                HostCode::PolicyRunTerminalDispositionMissing,
                HostLocation::RecoverPolicySchedulingOutcomes,
            ));
        };
        validate_completed_run_admission_request(ledger, &run, terminal.sequence())?;
        let identity = SchedulingOutcomeIdentity::new(
            *terminal.event_id(),
            terminal.sequence(),
            run.instance_id,
            run.task_id,
            run.run_id,
            *terminal.links().request_id().ok_or_else(|| {
                policy_admission_fatal(
                    HostCode::PolicyRunIdentityMissing,
                    HostLocation::RecoverPolicySchedulingOutcomes,
                )
            })?,
            run.correlation_id,
            run.lease_id,
            run.decision_id,
            run.catalog_task_id,
            run.instance_alias,
        )
        .map_err(|_| {
            policy_admission_fatal(
                HostCode::PolicyOutcomeIdentityInvalid,
                HostLocation::RecoverPolicySchedulingOutcomes,
            )
        })?;
        let projected = ledger
            .project_scheduling_outcomes(identity, ledger_position)
            .map_err(|_| ledger_error(HostLocation::RecoverPolicySchedulingOutcomes))?;
        insert_authoritative_policy_outcome(&mut outcomes, projected.scheduling_result().clone())?;
    }
    Ok(outcomes)
}

/// Workflow #411 B15 R4 (model-b15 §7.8, §9.1), at start, once the dispatches are settled: the
/// remedy table of the active catalog from `manifest`'s package locations; the outcome key of each
/// admitted run of a task that declares a remedy, newest first per pair, back to the pair's latest
/// root blocked run (at most the journal's bound), read from its terminal; and every
/// `signal:remedy:` planning signal in ledger order (the stops, lifts and expiries recorded).
pub(super) fn recover_remedy_state(
    policy: &mut PolicyHost,
    ledger: &GlobalLedger,
    manifest: Option<&ProcedureManifest>,
    instances: &[actingcommand_policy::InstanceSnapshot],
    now_unix_ms: u64,
) -> RuntimeHostResult<()> {
    policy.build_remedy_table(manifest, instances, now_unix_ms);
    for runs in policy.remedy_key_reads() {
        for run in runs.into_iter().filter(|run| run.read) {
            let identity = policy.remedy_completed_run(ledger, &run.decision_id)?;
            let outcome_key = completed_run_outcome_key(ledger, &identity)?;
            let root = !run.round_run
                && outcome_key
                    .as_deref()
                    .is_some_and(|outcome_key| policy.remedy_root_key(&run.task_id, outcome_key));
            if let Some(outcome_key) = outcome_key {
                policy.note_remedy_key(&run.decision_id, outcome_key);
            }
            if root {
                break;
            }
        }
    }
    // Without a declared remedy there is no round to rebuild; a later activation's rounds start
    // from its own runs, and a signal already recorded is still never written twice (each is
    // checked against the planning-signal projection first).
    if !policy.declares_any_remedy() {
        return Ok(());
    }
    let through_sequence = ledger
        .latest_sequence()
        .map_err(|_| ledger_error(HostLocation::RecoverPolicyPlanningSignals))?;
    let signals = crate::recovery_read::read_event_types(
        ledger,
        &[EventType::PolicyPlanningSignalObserved],
        through_sequence,
        crate::recovery_read::RECOVERY_PAGE_EVENTS,
    )
    .map_err(|_| ledger_error(HostLocation::RecoverPolicyPlanningSignals))?;
    for event in &signals {
        if let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) =
            event.payload()
            && payload
                .signal_id()
                .starts_with(crate::remedy::SIGNAL_PREFIX)
        {
            policy.observe_remedy_signal(
                payload.signal_id(),
                payload.instance_id(),
                payload.task_id(),
                payload.outcome(),
            );
        }
    }
    Ok(())
}

/// Workflow #411 B15 R4: the outcome key the terminal of the completed successful run `run`
/// names (`scheduling_disposition`), or none when its package maps none.
fn completed_run_outcome_key(
    ledger: &GlobalLedger,
    run: &CompletedPolicyRunIdentity,
) -> RuntimeHostResult<Option<String>> {
    let terminal = recover_scheduled_terminal(ledger, run)?.ok_or_else(|| {
        policy_admission_fatal(
            HostCode::PolicyRunTerminalMissing,
            HostLocation::RecoverPolicySchedulingOutcomes,
        )
    })?;
    let EventPayload::Task(TaskPayload::Semantic(payload)) = terminal.payload() else {
        return Err(policy_admission_fatal(
            HostCode::PolicyRunTerminalInvalid,
            HostLocation::RecoverPolicySchedulingOutcomes,
        ));
    };
    match payload.fact() {
        TaskSemanticFact::TerminalCommitted {
            task_result: TaskOutcome::Success,
            scheduling_disposition,
            ..
        } => Ok(scheduling_disposition
            .as_ref()
            .map(|disposition| disposition.outcome_key().to_owned())),
        _ => Err(policy_admission_fatal(
            HostCode::PolicyRunTerminalInvalid,
            HostLocation::RecoverPolicySchedulingOutcomes,
        )),
    }
}

pub(super) fn validate_completed_run_admission_request(
    ledger: &GlobalLedger,
    run: &CompletedPolicyRunIdentity,
    through_sequence: u64,
) -> RuntimeHostResult<()> {
    validate_policy_run_admission_request(
        ledger,
        run.instance_id,
        run.admission_request_id,
        run.correlation_id,
        run.task_id,
        run.run_id,
        &run.decision_id,
        &run.catalog_task_id,
        &run.instance_alias,
        through_sequence,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn validate_policy_run_admission_request(
    ledger: &GlobalLedger,
    instance_id: InstanceId,
    admission_request_id: RequestId,
    correlation_id: CorrelationId,
    task_id: TaskId,
    run_id: RunId,
    decision_id: &str,
    catalog_task_id: &str,
    instance_alias: &str,
    through_sequence: u64,
) -> RuntimeHostResult<()> {
    let admissions = ledger
        .query_page(
            EventQuery {
                to_sequence: Some(through_sequence),
                event_type: Some(EventType::PolicyDispatchAdmitted),
                instance_id: Some(instance_id),
                correlation_id: Some(correlation_id),
                task_id: Some(task_id),
                run_id: Some(run_id),
                ..EventQuery::default()
            },
            0,
            through_sequence,
            2,
        )
        .map_err(|_| ledger_error(HostLocation::ValidatePolicySchedulingAdmission))?;
    let [admission] = admissions.as_slice() else {
        return Err(policy_admission_fatal(
            HostCode::PolicyRunAdmissionConflict,
            HostLocation::RecoverPolicySchedulingOutcomes,
        ));
    };
    let EventPayload::Policy(PolicyPayload::DispatchAdmitted(payload)) = admission.payload() else {
        return Err(policy_admission_fatal(
            HostCode::PolicyRunAdmissionInvalid,
            HostLocation::RecoverPolicySchedulingOutcomes,
        ));
    };
    if admission.links().request_id() != Some(&admission_request_id)
        || payload.decision_id() != decision_id
        || payload.task_id() != catalog_task_id
        || payload.instance_id() != instance_alias
    {
        return Err(policy_admission_fatal(
            HostCode::PolicyRunAdmissionConflict,
            HostLocation::RecoverPolicySchedulingOutcomes,
        ));
    }
    Ok(())
}

pub(super) fn completed_run_matches_outcome(
    completed: &CompletedPolicyRunIdentity,
    outcome: &AuthoritativeSchedulingOutcome,
) -> bool {
    let identity = outcome.identity();
    completed.decision_id == identity.decision_id()
        && completed.catalog_task_id == identity.catalog_task_id()
        && completed.instance_alias == identity.instance_alias()
        && completed.instance_id == identity.instance_id()
        && completed.correlation_id == identity.correlation_id()
        && completed.task_id == identity.task_id()
        && completed.run_id == identity.run_id()
        && completed.lease_id == identity.lease_id()
        && identity.terminal_sequence() < completed.completion_sequence
}

fn recover_scheduled_terminal(
    ledger: &GlobalLedger,
    run: &CompletedPolicyRunIdentity,
) -> RuntimeHostResult<Option<PersistedEvent>> {
    let through_sequence = run.completion_sequence.saturating_sub(1);
    let mut terminals = Vec::new();
    for event_type in [
        EventType::TaskCompleted,
        EventType::TaskFailed,
        EventType::TaskCancelled,
    ] {
        terminals.extend(
            ledger
                .query_page(
                    EventQuery {
                        to_sequence: Some(through_sequence),
                        event_type: Some(event_type),
                        instance_id: Some(run.instance_id),
                        correlation_id: Some(run.correlation_id),
                        task_id: Some(run.task_id),
                        run_id: Some(run.run_id),
                        lease_id: Some(run.lease_id),
                        ..EventQuery::default()
                    },
                    0,
                    through_sequence,
                    2,
                )
                .map_err(|_| ledger_error(HostLocation::RecoverPolicySchedulingTerminal))?,
        );
    }
    terminals.sort_by_key(PersistedEvent::sequence);
    match terminals.as_slice() {
        [] => Ok(None),
        [terminal] => Ok(Some(terminal.clone())),
        _ => Err(policy_admission_fatal(
            HostCode::PolicyRunTerminalConflict,
            HostLocation::RecoverPolicySchedulingOutcomes,
        )),
    }
}

pub(crate) fn insert_authoritative_policy_outcome(
    outcomes: &mut BTreeMap<(String, String), AuthoritativeSchedulingOutcome>,
    outcome: AuthoritativeSchedulingOutcome,
) -> RuntimeHostResult<()> {
    // The policy evaluator owns one current outcome observation per catalog task and instance.
    // Every value reaching this state projector has already been rebuilt from a caller-supplied
    // complete run identity by GlobalLedger. Sequence only orders those exact-run transitions; it
    // is never used to search history for a terminal that merely looks latest.
    let key = (
        outcome.identity().catalog_task_id().to_owned(),
        outcome.identity().instance_alias().to_owned(),
    );
    if let Some(existing) = outcomes.get(&key) {
        if existing == &outcome {
            return Ok(());
        }
        if existing.identity().terminal_sequence() >= outcome.identity().terminal_sequence() {
            return Err(policy_admission_fatal(
                HostCode::PolicyOutcomeReplayOrderConflict,
                HostLocation::CommitPolicySchedulingOutcome,
            ));
        }
    } else if outcomes.len() >= MAX_AUTHORITATIVE_POLICY_OUTCOMES {
        return Err(policy_admission_fatal(
            HostCode::PolicySchedulingOutcomeCapacityExceeded,
            HostLocation::CommitPolicySchedulingOutcome,
        ));
    }
    outcomes.insert(key, outcome);
    Ok(())
}

/// The recovered runtime of a scheduled run: from its request to its terminal. A
/// fixture-simulated run's request is its client intent (`lab.request`); a physical run records
/// none (`append_scheduled_request_lifecycle`), so its request is its scheduler
/// `command.received` (`runtime.task_run`) under the run's links (Workflow #369 E3: a physical
/// run cut between its terminal and `policy.execution_recorded` is otherwise unrecoverable).
/// Its reads fail in the form `read` names: the reconciliation's (#419 LN-WS-F fix round 1).
fn recovered_scheduled_task_runtime_ms(
    ledger: &GlobalLedger,
    read: SettlementRead,
    through: u64,
    terminal: &PersistedEvent,
) -> RuntimeHostResult<u64> {
    let links = terminal.links();
    let same_run = |event: &PersistedEvent| {
        event.links().instance_id() == terminal.links().instance_id()
            && event.links().request_id() == terminal.links().request_id()
            && event.links().correlation_id() == terminal.links().correlation_id()
            && event.links().task_id() == terminal.links().task_id()
            && event.links().run_id() == terminal.links().run_id()
            && event.links().lease_id().is_none()
    };
    let run_query = |event_type: EventType| EventQuery {
        to_sequence: Some(through),
        event_type: Some(event_type),
        instance_id: links.instance_id().copied(),
        request_id: links.request_id().copied(),
        correlation_id: links.correlation_id().copied(),
        task_id: links.task_id().copied(),
        run_id: links.run_id().copied(),
        ..EventQuery::default()
    };
    let mut requests = linked_policy_run_events(
        ledger,
        read,
        run_query(EventType::LabRequest),
        through,
        2,
        HostLocation::ReconcilePolicyOutcomes,
        |event| event.event_type() == EventType::LabRequest && same_run(event),
    )?;
    if requests.is_empty() {
        requests = linked_policy_run_events(
            ledger,
            read,
            run_query(EventType::CommandReceived),
            through,
            2,
            HostLocation::ReconcilePolicyOutcomes,
            |event| {
                event.event_type() == EventType::CommandReceived
                    && event.origin().source() == EventSource::Scheduler
                    && event.payload().action() == EventAction::RuntimeTaskRun
                    && same_run(event)
            },
        )?;
    }
    let [request] = requests.as_slice() else {
        return Err(policy_admission_fatal(
            HostCode::PolicyRunTaskRequestNotUnique,
            HostLocation::ReconcilePolicyOutcomes,
        ));
    };
    terminal
        .timestamp_unix_ms()
        .checked_sub(request.timestamp_unix_ms())
        .ok_or_else(|| {
            policy_admission_fatal(
                HostCode::PolicyExecutionClockRegressed,
                HostLocation::ReconcilePolicyOutcomes,
            )
        })
}

fn policy_recovery_outcome_matches(
    outcome: &PolicyExecutionOutcome,
    input: &PolicyExecutionInput,
    runtime_exceeded: bool,
) -> bool {
    // Coordinator ruling on #670: a run over its runtime budget carries the policy's rewrite.
    if runtime_exceeded {
        return matches!(
            outcome,
            PolicyExecutionOutcome::Failed { failure }
                if failure.is_runtime_budget_rewrite(
                    matches!(input, PolicyExecutionInput::Succeeded),
                )
        );
    }
    match (outcome, input) {
        (PolicyExecutionOutcome::Succeeded { .. }, PolicyExecutionInput::Succeeded) => true,
        (PolicyExecutionOutcome::Failed { failure }, PolicyExecutionInput::Failed { .. }) => {
            !failure.reported_success && input.names_failure(failure)
        }
        // Workflow #429 R-6b2 (register §1.314 R6B-7): a stopped run settled from its terminal
        // carries that terminal's code.
        (
            PolicyExecutionOutcome::Stopped {
                outcome: recorded, ..
            },
            PolicyExecutionInput::Stopped { outcome },
        ) => {
            actingcommand_contract::scheduled_failure_code_str(recorded)
                == actingcommand_contract::scheduled_failure_code_str(outcome)
        }
        _ => false,
    }
}

/// The `lease.transferred` events that handed `lease_id` on, on its instance, at most `cap`, read
/// in the form `read` names: the start's read (`recover_unreleased_policy_runs`) stays fatal (#419
/// LN-WS-F fix round 1); the reconciliation tick's (`recover_abandoned_policy_runs`, Workflow
/// #427-A fix 1) is tolerant. Incident 12-27: no link names the lease a transfer hands on, so the
/// instance's transfers are read, from `granted`, the sequence of the lease's grant, on: a lease is
/// handed on after it was granted.
fn lease_transfers_from(
    ledger: &GlobalLedger,
    read: SettlementRead,
    (granted, through): (u64, u64),
    instance_id: &InstanceId,
    lease_id: &LeaseId,
    cap: usize,
) -> RuntimeHostResult<Vec<PersistedEvent>> {
    linked_policy_run_events(
        ledger,
        read,
        EventQuery {
            from_sequence: Some(granted),
            to_sequence: Some(through),
            event_type: Some(EventType::LeaseTransferred),
            instance_id: Some(*instance_id),
            ..EventQuery::default()
        },
        through,
        cap,
        HostLocation::ReconcilePolicyOutcomes,
        |event| {
            matches!(
                event.payload(),
                EventPayload::Lease(actingcommand_contract::LeasePayload::Transferred(transfer))
                    if transfer.from_lease_id() == *lease_id
            )
        },
    )
}

/// Workflow #369 E3 (#670 final review M-2): the one end of a lease that has no run-linked
/// release, among its expiries, its releases without run links and the transfers that handed it
/// on: exactly one of them, or a transfer and an expiry together (an expiry handed on to a
/// waiting claim writes both), which are one end at the earlier. Anything else is no one end.
/// The ledger's `unique_lease_end` takes the same end.
fn single_lease_end(ends: &[PersistedEvent]) -> Option<&PersistedEvent> {
    match ends {
        [end] => Some(end),
        [first, second] => {
            let types = [first.event_type(), second.event_type()];
            (types.contains(&EventType::LeaseTransferred)
                && types.contains(&EventType::LeaseExpired))
            .then_some(if first.sequence() < second.sequence() {
                first
            } else {
                second
            })
        }
        _ => None,
    }
}

/// A run-linked `lease.released` of `lease_id` under the run's instance, correlation, task and
/// run, with any request (the online selection's predicate).
fn run_lease_release_matches(
    event: &PersistedEvent,
    instance_id: &InstanceId,
    correlation_id: &CorrelationId,
    task_id: &TaskId,
    run_id: &RunId,
    lease_id: &LeaseId,
) -> bool {
    event.event_type() == EventType::LeaseReleased
        && event.links().instance_id() == Some(instance_id)
        && event.links().request_id().is_some()
        && event.links().correlation_id() == Some(correlation_id)
        && event.links().task_id() == Some(task_id)
        && event.links().run_id() == Some(run_id)
        && event.links().lease_id() == Some(lease_id)
}

/// Workflow #490 ENTRY-A: the input of a run that failed at its entry with its failure identity's
/// `F` marked as an entry failure's (`i…`, `failure_identity::entry_identity`); `None` for a
/// success, a stop, and a failure without an identity or whose identity accumulates, which settle
/// as before.
fn entry_failure_input(input: &PolicyExecutionInput) -> Option<PolicyExecutionInput> {
    let PolicyExecutionInput::Failed {
        outcome,
        failure_identity: Some(identity),
        class,
    } = input
    else {
        return None;
    };
    Some(PolicyExecutionInput::Failed {
        outcome: outcome.clone(),
        failure_identity: Some(crate::failure_identity::entry_identity(identity)?),
        class: *class,
    })
}

/// The settlement the recorded execution `data` gives its pair's four settlement facts (Workflow
/// #308 slice 5b): the pair's latest settlement, which a success or a failure always gives
/// (`policy_settlement_missing` otherwise). Workflow #429 R-6b2 (register §1.314 question 7): a
/// stopped run is no settlement of its pair, so it gives none (also for a pair whose only run it
/// is), and the four keep the pair's latest success or failure.
fn settlement_of(
    policy: &PolicyHost,
    data: &PolicyExecutionEventData,
) -> RuntimeHostResult<Option<crate::policy_host::PolicySettlement>> {
    if matches!(data.outcome, PolicyExecutionOutcome::Stopped { .. }) {
        return Ok(None);
    }
    policy
        .latest_settlement(&data.task_id, &data.instance_id)?
        .ok_or_else(policy_settlement_missing)
        .map(Some)
}

/// A recorded execution always gives its pair a settlement; its absence is a host invariant
/// failure.
fn policy_settlement_missing() -> RuntimeHostError {
    policy_admission_fatal(
        HostCode::PolicySettlementMissing,
        HostLocation::RecordPolicySettlementFacts,
    )
}
