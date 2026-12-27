// SPDX-License-Identifier: AGPL-3.0-only

//! #503 PACE (0.12.100; `contracts/policy-suspension.md`, "A pair whose runs keep failing";
//! register §1.545): the pairs (instance, catalog task) whose scheduled runs keep failing, kept in
//! the host's memory beside Workflow #490 ENTRY-A's pairs (`entry_blocks.rs`), not inside them.
//!
//! The live settlement of a scheduled run tells its pair what it settled
//! ([`crate::failure_pacing::PacedSettlement`]) under the policy outcome gate, after ENTRY-A's
//! settlement; the evaluation reads the pairs under the same gate
//! ([`HostShared::failure_pacing_gates`]), so no evaluation sees a run's settlement without its
//! pair. SETASIDE-KEEP: a catalogue that becomes active and the scheduler workbench's check that
//! finds a game's packages changed release the pairs they may have changed and drop those whose
//! task is gone, at the places that do so to ENTRY-A's ([`HostShared::change_failure_pairs`]); a
//! released pair keeps its evidence. External runners E4: a change of the external runners that
//! registers one, new or with another entry, releases the pairs that failed for want of it
//! ([`HostShared::release_pairs_of_runners`]); since 0.12.195 with failures in a row all for want of it
//! counted no more. The owner's ruling on this slice: the situation has its
//! code, which says the result and the operation that follows. So each failure that sets a wait
//! (the second in a row and every later one) writes one record under the instance, with the wait's
//! code and values (`instance_task_failure_waiting`), at that settlement; a failure that sets the
//! pair aside writes, in its place, `instance_task_failure_set_aside_reported`, once per pair and
//! window. Both are `runtime.failed` records handed to the daemon's log, as ENTRY-A's set-aside
//! report; no evaluation writes either, and no replay reads them. Memory only: a restart starts
//! with no pair. A leaf lock, but for the configuration's, itself a leaf, which the settlement of a
//! run that found its external runner not registered takes under it
//! ([`HostShared::runner_registered_since`]).

use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::failure_pacing::{
    FailurePacingGate, FailurePacingGates, FailurePair, LadderInstanceGate, PacedRecord,
    PacedSettlement, PacingRule, PairChange, unregistered_runner,
};
use actingcommand_contract::outcome::Outcome;

/// Test only: a pair as a test reads it: its failures in a row, those against it, the time before
/// which it is not dispatched on its instance and whether it is set aside.
#[cfg(test)]
pub(crate) type FailurePairForTest = (u32, u32, u64, bool);

impl HostShared {
    /// #503 PACE: what the execution record `data`, recorded now by the live settlement of a
    /// scheduled run, tells its pair (`context` the run when the settlement had it, `rule` what
    /// the policy knows of its dispatch and task). A failure that sets a wait writes its record;
    /// one that sets the pair aside tells a person instead. #503 LADDER-HOLD: `laddered`, the end
    /// of the cool-down window the run's failure started a ladder in or was suppressed by, as its
    /// lease end noted it: a failure the pair counts keeps the pair off the instance until then,
    /// or until the instance's window in force now ends when that is later (a ladder that got the
    /// key since opened it), and its record names that end. Since 0.12.195: a failure for want of an
    /// external runner that is registered now ([`Self::runner_registered_since`]) leaves the pair as
    /// it is and writes nothing, unless it met the ladder.
    pub(super) fn settle_failure_pacing(
        &self,
        data: &PolicyExecutionEventData,
        context: Option<&PolicyRunContext>,
        rule: PacingRule,
        laddered: Option<u64>,
    ) -> RuntimeHostResult<()> {
        let Some(instance_id) = self.settled_instance(data, context)? else {
            return Ok(());
        };
        let config = self.unavailable_probe_config()?;
        let settlement = PacedSettlement::of(data);
        let held = match laddered {
            Some(until_unix_ms)
                if !rule.store_task && matches!(settlement, PacedSettlement::Failed { .. }) =>
            {
                Some(until_unix_ms.max(self.cooldown_window_until(instance_id)?))
            }
            Some(_) | None => None,
        };
        let record = {
            let mut pairs = lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?;
            // Under the pairs' lock: a change that registers the runner takes it once it is in effect,
            // to release what waits, so this failure either finds the runner here or is let go there.
            let settlement = if held.is_none()
                && matches!(settlement, PacedSettlement::Failed { .. })
                && self.runner_registered_since(data)?
            {
                PacedSettlement::Untouched
            } else {
                settlement
            };
            let record = pairs.settle(instance_id, &data.task_id, settlement, rule, config);
            match held {
                Some(until_unix_ms) => {
                    pairs.hold_for_ladder(instance_id, &data.task_id, until_unix_ms, record)
                }
                None => record,
            }
        };
        let outcome = match record {
            Some(PacedRecord::Waits(pair)) => {
                pair_outcome(HostCode::InstanceTaskFailureWaiting, data, &pair)
                    .count(pair.in_a_row)
                    .next_eligible_unix_ms(pair.wait_end())
            }
            Some(PacedRecord::SetAside(pair)) => {
                pair_outcome(HostCode::InstanceTaskFailureSetAsideReported, data, &pair)
                    .count(pair.against)
                    .limit_count(pair.threshold)
                    .window_end_unix_ms(pair.window_end)
            }
            None => return Ok(()),
        };
        self.record_failure_pacing(instance_id, outcome)
    }

    /// Since 0.12.195 (`runner_change.rs`, *The pairs that waited for a runner*): whether `data` is the
    /// failure of a run that found the external runner its package names not registered, and its
    /// application has one of that kind now: a change registered it between the run's question and this
    /// settlement, so the failure says nothing of the runs to come. A file that was not the registered
    /// one does not tell whether the entry it was read against is the one in effect: never so. A
    /// section the configuration refuses names no runner here; the policy cycle, which reads it too,
    /// says that refusal.
    fn runner_registered_since(&self, data: &PolicyExecutionEventData) -> RuntimeHostResult<bool> {
        let PolicyExecutionOutcome::Failed { failure } = &data.outcome else {
            return Ok(false);
        };
        let Some(kind) = unregistered_runner(&failure.outcome) else {
            return Ok(false);
        };
        match self.external_runners_in_effect() {
            Ok(runners) => Ok(runners.attached(kind, data.instance_id.as_str()).is_some()),
            Err(error) if error.is_fatal() => Err(error),
            Err(_) => Ok(false),
        }
    }

    /// #503 PACE: the pairs whose scheduled runs keep failing, by alias, as the evaluation reads
    /// them (read under the policy outcome gate a settlement counts them under). #503 LADDER-HOLD
    /// fix round 1: with each instance a pair of which waits for the ladder, its cool-down window in
    /// force and the recovery the cool-down suppressed that it keeps, read again at each evaluation
    /// where the lease sweep reads them (`take_up_cooled_recoveries`), one leaf lock after another.
    /// Fix round 2: and whether a ladder holds or waits for it (the scheduler's, as the sweep and
    /// an admission read it); and each pair whose wait for the ladder nothing holds any more at the
    /// host clock's time ends that wait for good here, so a later window of another task's ladder
    /// does not hold it ([`crate::failure_pacing::FailurePairs::end_ladder_waits`]).
    pub(super) fn failure_pacing_gates(&self) -> RuntimeHostResult<FailurePacingGates> {
        let laddered = lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?
            .pairs()
            .iter()
            .filter(|(_, pair)| pair.ladder_until_unix_ms > 0)
            .map(|((instance_id, _), _)| *instance_id)
            .collect::<BTreeSet<_>>();
        let mut ladder_instances = BTreeMap::new();
        for instance_id in laddered {
            ladder_instances.insert(instance_id, self.ladder_instance_gate(instance_id)?);
        }
        let now_unix_ms = if ladder_instances.is_empty() {
            0
        } else {
            self.runtime_clock_sample()?.unix_ms
        };
        let pairs = {
            let mut pairs = lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?;
            pairs.end_ladder_waits(&ladder_instances, now_unix_ms);
            pairs
                .pairs()
                .iter()
                .map(|((instance_id, task_id), pair)| {
                    (*instance_id, task_id.clone(), FailurePacingGate::of(pair))
                })
                .collect::<Vec<_>>()
        };
        if pairs.is_empty() {
            return Ok(FailurePacingGates::default());
        }
        let instances = lock(
            &self.registered_instances,
            HostLocation::InstanceTaskFailurePacing,
        )?;
        let alias = |instance_id: &InstanceId| {
            instances
                .get(instance_id)
                .map(|instance| instance.instance_alias.clone())
        };
        let pairs = pairs
            .into_iter()
            .filter_map(|(instance_id, task_id, gate)| {
                alias(&instance_id).map(|alias| ((alias, task_id), gate))
            })
            .collect::<BTreeMap<_, _>>();
        let ladder_instances = ladder_instances
            .into_iter()
            .filter_map(|(instance_id, gate)| alias(&instance_id).map(|alias| (alias, gate)))
            .collect::<BTreeMap<_, _>>();
        Ok(FailurePacingGates::new(pairs).with_ladder_instances(ladder_instances))
    }

    /// #503 LADDER-HOLD: what `instance_id` holds a pair of it that waits for the ladder with, read
    /// now. Fix round 2: read in the order each begins as a kept recovery is taken up (the kept
    /// recovery, read as kept while the lease sweep admits it; then its ladder's claim, which holds
    /// or waits for the instance; then the window that ladder opens when it gets the key), so a
    /// read that finds none of them was not made while one handed over to the next. Workflow #490
    /// ENTRY-A, the owner's ruling of 12-08 (E3): an entry pair's wait for the ladder reads it too
    /// (`entry_block_gates_with_ladders`).
    pub(super) fn ladder_instance_gate(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<LadderInstanceGate> {
        let kept_recovery_unix_ms = self.kept_cooled_recovery(instance_id)?;
        let ladder_active = lock(&self.scheduler, HostLocation::InstanceTaskFailurePacing)?
            .ladder_active(instance_id);
        Ok(LadderInstanceGate {
            cooldown_until_unix_ms: self.cooldown_window_until(instance_id)?,
            kept_recovery_unix_ms,
            ladder_active,
        })
    }

    /// #503 PACE, SETASIDE-KEEP: a catalogue became active (an activation or a rollback), or the
    /// scheduler workbench's check found a game's packages changed: each pair of every instance as
    /// `change` says of it (its instance and task), kept, released with its evidence or gone, as
    /// ENTRY-A's pairs are at the same events (`change_entry_pairs`).
    pub(super) fn change_failure_pairs(
        &self,
        change: &dyn Fn(InstanceId, &str) -> PairChange,
    ) -> RuntimeHostResult<()> {
        lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?.change(change);
        Ok(())
    }

    /// External runners E4 (`runner_change.rs`): the external runners `runners` were registered, new
    /// or with another entry (External runners R2: each the alias of the application it is attached to
    /// and the kind that application's packages name it by): the pairs of that application that wait,
    /// or are set aside, over a run that ended for want of that kind are released with their evidence
    /// as a changed package releases its game's (since 0.12.195 without it when every failure in a row
    /// was for want of it), and as there nothing is recorded of it; no other pair
    /// is touched, another application's over the same kind included. No pair of ENTRY-A's waits over
    /// such a failure, whose code's class (`declaration_error`) is none of an entry's.
    pub(super) fn release_pairs_of_runners(
        &self,
        runners: &BTreeSet<(String, String)>,
    ) -> RuntimeHostResult<()> {
        let mut of_instances = BTreeSet::new();
        for (instance_id, instance) in lock(
            &self.registered_instances,
            HostLocation::InstanceTaskFailurePacing,
        )?
        .iter()
        {
            for (alias, kind) in runners {
                if *alias == instance.instance_alias {
                    of_instances.insert((*instance_id, kind.clone()));
                }
            }
        }
        lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?
            .release_of_runners(&of_instances);
        Ok(())
    }

    /// One record of the pairs of `instance_id`, `outcome`: the wait a failure set
    /// (`instance_task_failure_waiting`, its category info) or a pair set aside
    /// (`instance_task_failure_set_aside_reported`, a warning), as a `runtime.failed` record under
    /// the instance's links, handed to the daemon's log too, as ENTRY-A's set-aside report is.
    fn record_failure_pacing(
        &self,
        instance_id: InstanceId,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        let operation = HostLocation::InstanceTaskFailurePacing;
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "failure_pacing",
                    operation,
                    "runtime_host",
                    operation.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }

    /// Test only: the pair of `task_id` on `instance_id`, if it has one.
    #[cfg(test)]
    pub(super) fn failure_pair_for_test(
        &self,
        instance_id: InstanceId,
        task_id: &str,
    ) -> RuntimeHostResult<Option<FailurePairForTest>> {
        Ok(
            lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?
                .pair(instance_id, task_id)
                .map(|pair| {
                    (
                        pair.in_a_row,
                        pair.against,
                        pair.until_unix_ms,
                        pair.set_aside,
                    )
                }),
        )
    }

    /// Test only: the pair of `task_id` on `instance_id` stands as `in_a_row` failures in a row in
    /// the window ending at `window_end`, its latest settled at `latest_unix_ms`, waiting until
    /// `until_unix_ms`; with `set_aside`, set aside by one failure against it under a threshold of
    /// 1, else none against it; it replaces the pair's own.
    #[cfg(test)]
    pub(super) fn seed_failure_pair_for_test(
        &self,
        instance_id: InstanceId,
        task_id: &str,
        (in_a_row, latest_unix_ms, until_unix_ms, window_end, set_aside): (
            u32,
            u64,
            u64,
            u64,
            bool,
        ),
    ) -> RuntimeHostResult<()> {
        lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?.seed(
            instance_id,
            task_id,
            FailurePair {
                window_end,
                packages: String::new(),
                decision_id: format!("seeded-{task_id}"),
                failure_code: actingcommand_contract::scheduled_failure_code_str(&Outcome::new(
                    actingcommand_contract::codes::SharedCode::ContainedTaskPageUnknown,
                )),
                observed_at_unix_ms: latest_unix_ms,
                runner: None,
                runner_alone: false,
                in_a_row,
                until_unix_ms,
                succeeded: 0,
                against: u32::from(set_aside),
                threshold: if set_aside { 1 } else { u16::MAX },
                set_aside,
                ladder_until_unix_ms: 0,
                succeeded_at_release: None,
            },
        );
        Ok(())
    }

    /// #503 LADDER-HOLD, test only: the end of the cool-down window the latest failure of the pair
    /// of `task_id` on `instance_id` met the ladder in (`0`: none), if it has a pair.
    #[cfg(test)]
    pub(super) fn failure_pair_ladder_hold_for_test(
        &self,
        instance_id: InstanceId,
        task_id: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        Ok(
            lock(&self.failure_pairs, HostLocation::InstanceTaskFailurePacing)?
                .pair(instance_id, task_id)
                .map(|pair| pair.ladder_until_unix_ms),
        )
    }
}

/// The record `code` of the pair `pair` whose latest failure is `data`'s: its instance (the alias
/// the execution record names, as the candidates' reasons name it), its task, the latest failure's
/// dispatch, code (when the catalog registers it) and settlement.
fn pair_outcome(code: HostCode, data: &PolicyExecutionEventData, pair: &FailurePair) -> Outcome {
    let outcome = Outcome::new(code)
        .operation(HostLocation::InstanceTaskFailurePacing)
        .instance_id(data.instance_id.as_str())
        .task_id(data.task_id.as_str())
        .decision_id(pair.decision_id.as_str())
        .observed_at_unix_ms(pair.observed_at_unix_ms);
    match pair.failure_code.registered() {
        Some(failure_code) => outcome.failure_code(failure_code),
        None => outcome,
    }
}
