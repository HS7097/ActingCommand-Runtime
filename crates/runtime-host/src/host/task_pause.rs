// SPDX-License-Identifier: AGPL-3.0-only

//! PAUSE-LOUD (`contracts/policy-suspension.md`, "Telling a pause"): a pair (task, instance) that a
//! settlement holds paused waits for a person, so the host tells it once, as it tells a remedy
//! round's stop (`contracts/remedies.md` section 5.5).
//!
//! - A settlement whose execution record holds its pair queues the pause's `goal_missed` planning
//!   signal `signal:task_pause:held:<hex>` (`PolicyHost::commit_execution`); its recorder (the live
//!   settlement, the policy evaluation for an online reconciliation's, the start for its own
//!   reconciliation's) writes it after checking the planning-signal projection, so once per
//!   paused dispatch across restarts too, and tells it where the record is new: the daemon's log
//!   and one Warning `runtime.failed` under the instance's links.
//! - A start then reads each pair its restored decision memory holds paused, and writes and tells
//!   the pause whose record the projection lacks (a pause settled before this build, or one a
//!   stop cut off before its record), from the execution record the dispatch journal holds. A
//!   pause whose record is there is not told again. A projection that cannot be read tells
//!   nothing, its failure handed to the daemon's log as a skipped step's; a journal without the
//!   execution record tells nothing either and writes one info `policy_task_pause_unread`.
//! - A lift writes and tells nothing. The pair paused again after a lift is another dispatch,
//!   another record, told once more.
//!
//! Nothing is kept in memory but the queue: whether a pause was told is its record in the ledger.

use super::*;
use crate::policy_host::HeldPause;
use actingcommand_contract::outcome::CauseRelation;

/// The category of the detail of a pause's `runtime.failed` records.
const DETAIL_CATEGORY: &str = "task_pause";

#[cfg(test)]
thread_local! {
    /// PAUSE-LOUD, test builds only: while set on this thread, a live settlement writes and tells
    /// no pause, as a build before PAUSE-LOUD settled: the ledger then holds a paused pair whose
    /// record is missing, as an installation's ledger of before this build does.
    pub(crate) static SETTLE_UNTOLD_FOR_TEST: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

impl HostShared {
    /// PAUSE-LOUD: writes and tells the pause signals the policy queued since they were last
    /// taken ([`PolicyHost::take_pause_signals`]).
    pub(super) fn record_pause_signals(&self) -> RuntimeHostResult<()> {
        let signals =
            lock(self.policy()?, HostLocation::RecordPolicyPlanningSignal)?.take_pause_signals();
        self.record_pause_signal_list(signals)
    }

    /// PAUSE-LOUD: writes each of `signals`, a pair's `signal:task_pause:held:` record, after the
    /// planning-signal projection's check (an equal record there writes nothing), and tells the
    /// ones this call wrote: their outcome in the daemon's log and in one Warning `runtime.failed`
    /// under the instance's links, as a remedy stop is told.
    pub(super) fn record_pause_signal_list(
        &self,
        signals: Vec<PolicyPlanningSignalEventData>,
    ) -> RuntimeHostResult<()> {
        for signal in signals {
            let instance_alias = signal.instance_id.clone();
            let outcome = signal.outcome.clone();
            if self.append_policy_planning_signal(signal)? {
                self.record_told_outcome(
                    EventSeverity::Warning,
                    DETAIL_CATEGORY,
                    &instance_alias,
                    outcome,
                )?;
            }
        }
        Ok(())
    }

    /// PAUSE-LOUD: at a start, after its reconciliation's pauses are written, each pair the
    /// restored decision memory holds paused ([`PolicyHost::held_pauses`]) whose record the
    /// planning-signal projection lacks is written and told from its paused dispatch's execution
    /// record. A record there tells nothing again. A projection read that fails without stopping
    /// the Runtime tells nothing: its outcome (the pause's linked when the journal holds it) goes
    /// to the daemon's log as a skipped step's, and the next start reads again; a fatal one is
    /// returned. A pause the journal holds no execution record of tells nothing and writes one
    /// info `policy_task_pause_unread` under the instance's links, also in the daemon's log.
    pub(super) fn tell_held_pauses_on_start(&self) -> RuntimeHostResult<()> {
        let held = lock(self.policy()?, HostLocation::RecordPolicyPlanningSignal)?.held_pauses();
        for pause in held {
            let recorded = lock(self.policy()?, HostLocation::RecordPolicyPlanningSignal)?
                .planning_signal(&pause.signal_id);
            match recorded {
                Ok(Some(_)) => {}
                Ok(None) => self.tell_untold_pause(pause)?,
                Err(error) if !error.is_fatal() => {
                    let skipped = match &pause.signal {
                        Some(signal) => error
                            .outcome()
                            .link(CauseRelation::Related, signal.outcome.clone()),
                        None => error.outcome(),
                    };
                    self.fatal.report_skipped(&skipped);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// PAUSE-LOUD: a held pause whose record the projection lacks: written and told from the
    /// execution record of its paused dispatch, or, when the dispatch journal holds none, the
    /// info `policy_task_pause_unread` (`task_id`, `instance_id`, `decision_id`).
    fn tell_untold_pause(&self, pause: HeldPause) -> RuntimeHostResult<()> {
        let HeldPause {
            task_id,
            instance_id,
            decision_id,
            signal,
            ..
        } = pause;
        match signal {
            Some(signal) => self.record_pause_signal_list(vec![signal]),
            None => self.record_told_outcome(
                EventSeverity::Info,
                DETAIL_CATEGORY,
                &instance_id,
                Outcome::new(HostCode::PolicyTaskPauseUnread)
                    .task_id(task_id)
                    .instance_id(instance_id.as_str())
                    .decision_id(decision_id),
            ),
        }
    }
}
