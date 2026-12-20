// SPDX-License-Identifier: AGPL-3.0-only

//! A pause lifted by hand (`runtime-client` 36, since 0.12.183; the owner's direction of 12-20
//! that a paused task a person checked may be lifted; the coordinator's rulings of 12-20 on
//! lifting a pause by hand; `contracts/policy-suspension.md`, "Lifting (R19)"):
//!
//! - `LiftTaskPause` names a pair (task, application) and, optionally, the dispatch whose pause it
//!   lifts. Under the policy outcome gate, which keeps every settlement out until the lift is in
//!   memory, the pair's own streak is read: the fact refresh (`policy_task_pause_fact_refresh`), a
//!   pair no pause holds (`policy_task_pause_not_held`), another dispatch than the one named
//!   (`policy_task_pause_decision_mismatch`) and a pause whose execution record the dispatch
//!   journal does not hold (`policy_task_pause_unidentified`) are refused, nothing written.
//! - Otherwise the lift is written once as a `goal_missed` planning signal
//!   `signal:task_pause:released:<hex>` (the `<hex>` of the pause's own record), checked against
//!   the planning-signal projection first, so a second request for the same pause writes nothing
//!   and answers the first lift's word; where it is new, its outcome goes to the daemon's log (no
//!   `runtime.failed`). The pause is then lifted in memory ([`PolicyHost::note_pause_lifted`]), and
//!   the pair is admitted again at its next due evaluation.
//! - A start lifts again each pause it restores whose record the projection holds, before the
//!   pauses it restores are told ([`HostShared::restore_lifted_pauses_on_start`]).
//!
//! Nothing else is kept: whether a pause was lifted is its record in the ledger.

use super::planning::planning_request_failure;
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::policy_control::{pause_released_signal, pause_released_signal_id};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::{TaskPauseLift, TaskPauseLiftReason};
use actingcommand_policy::FACT_REFRESH_TASK_ID;

const OPERATION: ContractLocation = ContractLocation::TaskPauseLift;

impl HostShared {
    /// `LiftTaskPause` (see the module's description): Completed with the pause lifted, or Denied
    /// with its refusal and nothing written; a failure that stops the Runtime poisons it.
    pub(super) fn lift_task_pause(
        &self,
        instance_alias: &str,
        task_id: &str,
        decision_id: Option<&str>,
        reason: TaskPauseLiftReason,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.lift_task_pause_recorded(instance_alias, task_id, decision_id, reason)
            .map(|lifted| OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::TaskPauseLifted { lifted },
                failure_outcome: None,
            })
            .map_err(planning_request_failure)
    }

    fn lift_task_pause_recorded(
        &self,
        instance_alias: &str,
        task_id: &str,
        decision_id: Option<&str>,
        reason: TaskPauseLiftReason,
    ) -> RuntimeHostResult<TaskPauseLift> {
        let refused = |code: HostCode, paused: Option<&str>| {
            RuntimeHostError::request(code, OPERATION, RuntimeErrorCode::InvalidRequest)
                .with_outcome_values(|outcome| {
                    let outcome = outcome.task_id(task_id).instance_id(instance_alias);
                    match paused {
                        Some(paused) => outcome.decision_id(paused),
                        None => outcome,
                    }
                })
        };
        if task_id == FACT_REFRESH_TASK_ID {
            return Err(refused(HostCode::PolicyTaskPauseFactRefresh, None));
        }
        let observed_at_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let _outcome_gate = lock(&self.policy_outcome_gate, OPERATION)?;
        let pause = lock(self.policy()?, OPERATION)?.pair_pause(task_id, instance_alias);
        let Some(pause) = pause else {
            return Err(refused(HostCode::PolicyTaskPauseNotHeld, None));
        };
        if decision_id.is_some_and(|named| named != pause.decision_id) {
            return Err(refused(
                HostCode::PolicyTaskPauseDecisionMismatch,
                Some(pause.decision_id.as_str()),
            ));
        }
        let Some(pause_cause) = pause.pause_cause else {
            return Err(refused(
                HostCode::PolicyTaskPauseUnidentified,
                Some(pause.decision_id.as_str()),
            ));
        };
        let signal_id = pause_released_signal_id(task_id, instance_alias, &pause.decision_id);
        let found = lock(self.policy()?, OPERATION)?.planning_signal(&signal_id)?;
        let (lift_reason, recorded) = match found {
            // Lifted once already: nothing is written again, and the answer gives that lift's
            // word.
            Some(existing) => (
                existing
                    .outcome
                    .value("lift_reason")
                    .cloned()
                    .and_then(|word| serde_json::from_value::<TaskPauseLiftReason>(word).ok())
                    .unwrap_or(reason),
                false,
            ),
            None => {
                let signal = pause_released_signal(
                    task_id,
                    instance_alias,
                    &pause,
                    pause_cause,
                    reason,
                    observed_at_unix_ms,
                );
                let outcome = signal.outcome.clone();
                let recorded = self.append_policy_planning_signal(signal)?;
                if recorded {
                    // The daemon's log at the outcome's own category (info); no record of a
                    // failure.
                    self.fatal.report_warning(&outcome);
                }
                (reason, recorded)
            }
        };
        lock(self.policy()?, OPERATION)?.note_pause_lifted(&pause.decision_id);
        Ok(TaskPauseLift {
            instance_alias: instance_alias.to_owned(),
            task_id: task_id.to_owned(),
            failure_code: pause.failure_code.registered().map(Into::into),
            decision_id: pause.decision_id,
            pause_cause: pause_cause.as_str().to_owned(),
            lift_reason,
            recorded,
        })
    }

    /// A pause lifted by hand (the coordinator's rulings of 12-20 on lifting a pause by hand, item
    /// 8): at a start, after its decision memory is restored (loaded from the value records or
    /// replayed from the dispatch records) and before the pauses it restores are told, each pause
    /// whose `signal:task_pause:released:` record the planning-signal projection holds is lifted
    /// again ([`PolicyHost::restore_lifted_pauses`]). A read of the projection that fails without
    /// stopping the Runtime leaves that pause held and goes to the daemon's log as a skipped
    /// step's; the next start reads again. A fatal one is returned.
    pub(super) fn restore_lifted_pauses_on_start(&self) -> RuntimeHostResult<()> {
        lock(self.policy()?, HostLocation::RecordPolicyPlanningSignal)?
            .restore_lifted_pauses(|error| self.fatal.report_skipped(&error.outcome()))
    }
}
