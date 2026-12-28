// SPDX-License-Identifier: AGPL-3.0-only

//! #503 PACE (0.12.100; `contracts/policy-suspension.md`, "A pair whose runs keep failing";
//! `contracts/scheduling-blackout.md`, "Order of the deferrals", position 4b; register §1.545): a
//! pair (instance, catalog task) whose scheduled runs keep failing waits a growing interval between
//! its dispatches from its second failure in a row on, and is set aside for its activity window once
//! it keeps failing although its instance lets other scheduled runs succeed.
//!
//! A failure that does not accumulate (its identity's `F` unique) never repeats the previous
//! identity, so its count stays 1: with a `retry_limit` of 1 or more every such failure schedules
//! an immediate rerun again (R22), and with none the pair is a candidate again at the next
//! evaluation while its trigger holds. Only the counts of its rule and its activity bounded it.
//! This bounds it with what counts no run of a day, as Workflow #490 ENTRY-A bounds a pair that
//! keeps failing at its entry, in the simplest form: no block, no stretch, no turn order.
//!
//! - **Which settlements count.** The live settlement of a scheduled run whose execution record is
//!   a failure with no `condition` and whose disposition leaves the pair unpaused
//!   (`retry_scheduled` or `continue`). A stop, a failure a condition settled (a configured one or
//!   one at the entry, each with its own pacing), a reconciled or interrupted settlement leave the
//!   pair as it is; a store update package's task is neither counted nor held. Since 0.12.195 a run
//!   that ended because its external runner was not registered, settled once it is, leaves the pair as
//!   it is too (`host/failure_pairs.rs`).
//! - **The count in a row and the wait.** A failure is one more in a row when the pair's previous
//!   one was in the same activity window and named the same packages (SETASIDE-KEEP), else the
//!   first. After the first nothing is added (R22:
//!   the first rerun is as immediate as before). After the n-th, n ≥ 2, the pair is not
//!   dispatched on its instance before `scheduling.unavailable_probe`'s interval for n − 1 has
//!   passed since that failure's settlement, never past the window's end
//!   (`instance_task_failure_waiting`, the candidate's reason; the same code is the one record
//!   under the instance that the settlement setting the wait writes, never an evaluation).
//! - **Set aside.** A failure counts against the pair when the wait it sets is
//!   `scheduling.unavailable_probe`'s longest interval (fix round 2: the seventh failure in a row
//!   and every later one with the shipped values, from the second when the longest interval is the
//!   first), a scheduled run (not a store update task's) succeeded on the instance since the pair's
//!   previous failure and its record is not `performance_tax_exempt`; once that count reaches the
//!   rule's `escalation_threshold` and the window is known the pair waits until the window's end
//!   (`instance_task_failure_set_aside`) and a person is told once
//!   (`instance_task_failure_set_aside_reported`). A pair set aside so kept failing after it had
//!   waited through every shorter interval while other runs succeeded: a fault of a few minutes
//!   that hits some tasks and not others sets nothing aside. A failure settled at or after its
//!   window's end (a run that overran it) is the pair's latest, but nothing follows from it: it
//!   counts nothing against the pair, sets nothing aside and writes no record.
//! - **Its end.** A success of the pair, a settlement that pauses it, the window's end, a store
//!   update task's success on the instance (every pair of it), a catalogue in which its task is no
//!   more, and a restart (memory only).
//! - **Released, not forgotten** (SETASIDE-KEEP). A catalogue's activation releases a pair whose
//!   task it binds otherwise than the catalogue before it did, and the scheduler workbench's check
//!   releases each pair of an instance whose game's packages it found changed; a pair either cannot
//!   tell apart is released too ([`PairChange`]). Released, the pair's wait ends and it is set
//!   aside no more, but what it saw stays: its window, its packages, its failures in a row and those
//!   against it. Its next failure with the same packages in the same window goes on from there;
//!   with other packages it is a first. Fix round 1 (the coordinator's correction of K3): the
//!   release leaves its wait for the ladder (below), the instance's state; and a released pair is
//!   set aside again (and said again), the count against it at its threshold, only by a failure
//!   after another scheduled run succeeded on its instance since the release
//!   (`FailurePair::succeeded_at_release`); before that its failures wait as its count in a row
//!   says. External runners E4: an external runner registered, new or with another entry, releases so
//!   each pair that waits or is set aside and whose latest failure is that this very runner was not
//!   registered or a file of it was not the registered one ([`unusable_runner`],
//!   [`FailurePairs::release_of_runners`]), and no other; External runners R2: this very runner is the
//!   one of its kind attached to the pair's own instance, so another instance's pairs over the same
//!   kind stay as they are. Since 0.12.195 a pair released so whose failures in a row all ended over
//!   that runner ([`FailurePair::runner_alone`]) counts none of them any more: what they told of was
//!   the runner's absence, which has ended. One other failure among them keeps them all.
//! - **A failure that met the recovery ladder** (#503 LADDER-HOLD). A counted failure whose lease
//!   end started a ladder, or had it suppressed by the instance's cool-down window, keeps the pair
//!   off its instance until that window ends (`FailurePair::ladder_until_unix_ms`), the first
//!   failure in a row too, so the package that just left the screen broken does not run again
//!   while the window allows no ladder. It waits as above (`instance_task_failure_waiting`, its
//!   end the later of the window's and the pacing's, the record written at that settlement), and
//!   the activity window's end does not cut it. Fix round 1: that end is its lower bound only.
//!   Each evaluation reads the instance again where the lease sweep reads it: while a cool-down
//!   window is in force there the pair waits on to its end, and while the instance keeps a
//!   recovery the cool-down suppressed it waits for that recovery to be taken up (its wake the
//!   recovery's due time, none once that has come), so a ladder the window's end lets in, and the
//!   window it opens, come before the pair runs again. Nothing is recorded for that; the
//!   settlement's record stays as it is. Fix round 2: and while a ladder holds or waits for the
//!   instance (no wake of its own). The wait is the latest failure's alone: each counted failure
//!   sets it afresh (`0` when it met no ladder), and it ends for good at the first evaluation that
//!   finds its fixed end passed and the instance with no window in force, no kept recovery and no
//!   ladder holding or waiting ([`FailurePairs::end_ladder_waits`]), so a window a later ladder
//!   opens holds the pair no more. The pair's other ends end it too.
//!
//! The host keeps the pairs (`host/failure_pairs.rs`) and hands the evaluation each pair by alias
//! as the cycle's inputs are read; this is the memory and what the evaluation answers. The Runtime
//! names no game, package or page here.

use crate::codes::HostCode;
use crate::failure_identity::FailureIdentity;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{CodeStr, Outcome};
use actingcommand_contract::{
    InstanceId, PolicyExecutionEventData, PolicyExecutionOutcome, PolicyFailureDisposition,
};
use actingcommand_policy::{CandidateEligibility, DecisionReason};
use actingcommand_runtime_config::UnavailableProbeConfig;
use std::collections::{BTreeMap, BTreeSet};

/// What the policy knows of a settled scheduled run's dispatch and task, which its pair reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PacingRule {
    /// The end of the activity window the run's admission was committed in (`0`: unknown).
    pub(crate) window_end: u64,
    /// The task's `on_failure.escalation_threshold` in the dispatch's catalog generation
    /// (`u16::MAX` when the generation holds no such task: nothing is set aside then).
    pub(crate) threshold: u16,
    /// The task is a store update package's: its runs are neither counted nor held.
    pub(crate) store_task: bool,
}

/// What one live settlement of a scheduled run tells its pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PacedSettlement {
    /// A success: the pair starts from nothing, and (but for a store update task's) its instance
    /// counts one more scheduled run that succeeded.
    Succeeded,
    /// A failure with no condition whose disposition leaves the pair unpaused: it counts.
    Failed {
        /// The run's dispatch.
        decision_id: String,
        /// Its failure's code.
        failure_code: CodeStr,
        /// Its execution record's observation time: its settlement.
        observed_at_unix_ms: u64,
        /// Its record is `performance_tax_exempt`: it never counts against the pair.
        exempt: bool,
        /// SETASIDE-KEEP: the packages its failure identity names ([`FailureIdentity::packages`];
        /// empty for a record without one).
        packages: String,
        /// External runners E4: the external runner it ended over ([`unusable_runner`]).
        runner: Option<String>,
    },
    /// A failure whose disposition pauses the pair: the pair starts from nothing.
    Paused,
    /// A stop or a failure a condition settled: the pair stays as it is.
    Untouched,
}

impl PacedSettlement {
    /// What the execution record `data`, recorded now by a live settlement, tells its pair.
    pub(crate) fn of(data: &PolicyExecutionEventData) -> Self {
        match &data.outcome {
            PolicyExecutionOutcome::Succeeded { .. } => Self::Succeeded,
            PolicyExecutionOutcome::Stopped { .. } => Self::Untouched,
            PolicyExecutionOutcome::Failed { failure } if failure.condition.is_some() => {
                Self::Untouched
            }
            PolicyExecutionOutcome::Failed { failure } => {
                if failure.disposition == PolicyFailureDisposition::PausedTask {
                    Self::Paused
                } else {
                    Self::Failed {
                        decision_id: data.decision_id.clone(),
                        failure_code: actingcommand_contract::scheduled_failure_code_str(
                            &failure.outcome,
                        ),
                        observed_at_unix_ms: data.observed_at_unix_ms,
                        exempt: failure.performance_tax_exempt,
                        packages: failure
                            .failure_identity
                            .as_deref()
                            .and_then(FailureIdentity::parse)
                            .map(|identity| identity.packages())
                            .unwrap_or_default(),
                        runner: unusable_runner(&failure.outcome).map(str::to_owned),
                    }
                }
            }
        }
    }
}

/// External runners E4: the external runner a run that failed with `outcome` could not use as it was
/// registered: one that was not registered (`external_runner_unknown`), or whose program or a file of
/// it was not the registered one (`external_runner_hash_mismatch`). `None` for every other failure,
/// every other end of an external step included. External runners R2: named by its kind, as the run's
/// package names it; which entry that is, the run's application says.
pub(crate) fn unusable_runner(outcome: &Outcome) -> Option<&str> {
    if !outcome.is(SharedCode::ExternalRunnerUnknown)
        && !outcome.is(SharedCode::ExternalRunnerHashMismatch)
    {
        return None;
    }
    outcome
        .value("external_runner")
        .and_then(serde_json::Value::as_str)
}

/// Since 0.12.195: the external runner a run that failed with `outcome` found not registered
/// (`external_runner_unknown`); `None` for every other failure, a file that was not the registered one
/// included.
pub(crate) fn unregistered_runner(outcome: &Outcome) -> Option<&str> {
    if outcome.is(SharedCode::ExternalRunnerUnknown) {
        unusable_runner(outcome)
    } else {
        None
    }
}

/// One pair whose latest scheduled runs failed, as the host keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FailurePair {
    /// The end of the activity window its failures' admissions were committed in (`0`: unknown).
    pub(crate) window_end: u64,
    /// SETASIDE-KEEP: the packages its latest failure's identity named; a failure naming others is
    /// a first in a row.
    pub(crate) packages: String,
    /// The latest failure: its dispatch, its code and its execution record's observation time.
    pub(crate) decision_id: String,
    pub(crate) failure_code: CodeStr,
    pub(crate) observed_at_unix_ms: u64,
    /// External runners E4: the external runner the latest failure ended over ([`unusable_runner`]).
    pub(crate) runner: Option<String>,
    /// Since 0.12.195: every one of its failures in a row ended over `runner`.
    pub(crate) runner_alone: bool,
    /// Its failures in a row in the window (`0` once [`Self::release_of_runner`] counts them no
    /// more), and the time before which it is not dispatched on its instance (`0` after the first).
    pub(crate) in_a_row: u32,
    pub(crate) until_unix_ms: u64,
    /// The scheduled runs that had succeeded on its instance when the latest failure settled, and
    /// the failures that came although that count had grown since the pair's previous one, each
    /// setting a wait of the longest interval and settled before the window's end.
    pub(crate) succeeded: u64,
    pub(crate) against: u32,
    /// The rule's `escalation_threshold`, and whether `against` reached it with the window known,
    /// which sets the pair aside until `window_end`.
    pub(crate) threshold: u16,
    pub(crate) set_aside: bool,
    /// #503 LADDER-HOLD: the end of the cool-down window its latest failure started a ladder in
    /// or was suppressed by, before which it is not dispatched on its instance (`0`: none, or its
    /// wait for the ladder has ended, fix round 2).
    pub(crate) ladder_until_unix_ms: u64,
    /// SETASIDE-KEEP fix round 1 (the coordinator's correction of K3 (b)): the scheduled runs that
    /// had succeeded on its instance when the pair was last released, kept until one of its
    /// failures comes after another succeeded there since; `None` for a pair never released and
    /// once such a failure came. While it is kept no failure sets the pair aside
    /// ([`FailurePairs::settle`]).
    pub(crate) succeeded_at_release: Option<u64>,
}

impl FailurePair {
    /// The end of its wait as the evaluation reads it: the pacing's, never past its window's end,
    /// or (#503 LADDER-HOLD) the cool-down window's when that is later.
    pub(crate) fn wait_end(&self) -> u64 {
        wait_end(self.until_unix_ms, self.window_end).max(self.ladder_until_unix_ms)
    }

    /// SETASIDE-KEEP: what may have changed under the pair (its task's binding, its game's
    /// packages) releases it: its wait ends and it is set aside no more; its evidence stays (its
    /// window, its packages, its failures in a row, the successes it saw and the failures against
    /// it). Fix round 1 (the coordinator's correction of K3): its wait for the ladder stays (the
    /// cool-down window is the instance's state, not the binding's evidence), so the run after
    /// the release comes once the instance can take it; and `succeeded`, the scheduled runs that
    /// have succeeded on its instance now, is kept as `succeeded_at_release`: the pair is set aside
    /// again only by a failure after another run succeeded there since.
    fn release(&mut self, succeeded: u64) {
        self.until_unix_ms = 0;
        self.set_aside = false;
        self.succeeded_at_release = Some(succeeded);
    }

    /// Since 0.12.195: [`Self::release`] over the external runner its latest failure ended over,
    /// registered now. When every failure in a row ended over it, none of them counts any more, in a
    /// row or against the pair: its next failure is a first, as after a restart. Its wait for the
    /// ladder stays, as in every release. With another failure among them its evidence stays whole.
    fn release_of_runner(&mut self, succeeded: u64) {
        self.release(succeeded);
        if self.runner_alone {
            self.in_a_row = 0;
            self.against = 0;
            self.succeeded_at_release = None;
        }
    }
}

/// SETASIDE-KEEP: what a catalogue's activation or the scheduler workbench's check that finds a
/// game's packages changed does to one pair (ENTRY-A's or #503 PACE's), by its instance and task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PairChange {
    /// Nothing the pair's runs take changed: it stays as it is, set aside if it was.
    Kept,
    /// What its runs take may have changed, or which it is cannot be told: it is released, its
    /// evidence kept.
    Released,
    /// The catalogue now active holds its task no more: the pair goes.
    Gone,
}

/// The end of a wait until `until_unix_ms` in the activity window ending at `window_end` (`0`:
/// unknown): never past the window's end.
fn wait_end(until_unix_ms: u64, window_end: u64) -> u64 {
    if window_end > 0 {
        until_unix_ms.min(window_end)
    } else {
        until_unix_ms
    }
}

/// Fix round 2 (F1): whether the wait the `in_a_row`-th failure in a row sets is `config`'s longest
/// interval, one no later failure lengthens: `max_interval_ms`, reached at the seventh failure with
/// the shipped values, or the first interval from the second failure on when that is the longest
/// (a `factor` of 1, or a first interval not below the cap). The first failure sets no wait.
fn sets_longest_wait(config: UnavailableProbeConfig, in_a_row: u32) -> bool {
    in_a_row > 1 && config.interval_ms(in_a_row) <= config.interval_ms(in_a_row.saturating_sub(1))
}

/// What a settlement tells a person of its pair (the owner's ruling on this slice: the situation
/// has its code, which says the result and the operation that follows): one record
/// under the instance for each failure that sets a wait, or, in its place, for the failure that
/// sets the pair aside. The first failure in a row writes none: its execution record already says
/// its rerun.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PacedRecord {
    /// The failure, the second in a row or later, set a wait (`instance_task_failure_waiting`).
    Waits(FailurePair),
    /// The failure set the pair aside for its window
    /// (`instance_task_failure_set_aside_reported`).
    SetAside(FailurePair),
}

/// The pairs whose scheduled runs keep failing, and the scheduled runs that succeeded on each
/// instance (memory only; a restart starts with none).
#[derive(Debug, Default)]
pub(crate) struct FailurePairs {
    succeeded: BTreeMap<InstanceId, u64>,
    pairs: BTreeMap<(InstanceId, String), FailurePair>,
}

impl FailurePairs {
    /// Workflow #513 B1-3a: every pair of `instance_id`, an instance removed while the Runtime
    /// runs, and its successes, as a start (with none) holds nothing of it. Hot slice 6
    /// (`host/instance_rebind.rs`): of a handset bound anew alike, and since 0.12.200 of an instance a
    /// changed file puts on another emulator (`host/instance_edit.rs`).
    pub(crate) fn forget_instance(&mut self, instance_id: InstanceId) {
        self.succeeded.remove(&instance_id);
        self.pairs
            .retain(|(instance, _), _| *instance != instance_id);
    }

    /// The pair of `task_id` on `instance_id` settled as `settlement` under `rule`; `config` gives
    /// the intervals. Returns the record the settlement writes: the wait a failure after the first
    /// in a row set, or the pair's being set aside, said once per window.
    pub(crate) fn settle(
        &mut self,
        instance_id: InstanceId,
        task_id: &str,
        settlement: PacedSettlement,
        rule: PacingRule,
        config: UnavailableProbeConfig,
    ) -> Option<PacedRecord> {
        if rule.store_task {
            // A store update task's run is neither counted nor held; its success starts every
            // pair of its instance from nothing (the game is another version) and is no evidence
            // that the instance lets tasks succeed.
            if matches!(settlement, PacedSettlement::Succeeded) {
                self.pairs
                    .retain(|(pair_instance, _), _| *pair_instance != instance_id);
            }
            return None;
        }
        let key = (instance_id, task_id.to_owned());
        match settlement {
            PacedSettlement::Succeeded => {
                let counted = self.succeeded.entry(instance_id).or_insert(0);
                *counted = counted.saturating_add(1);
                self.pairs.remove(&key);
                None
            }
            PacedSettlement::Paused => {
                self.pairs.remove(&key);
                None
            }
            PacedSettlement::Untouched => None,
            PacedSettlement::Failed {
                decision_id,
                failure_code,
                observed_at_unix_ms,
                exempt,
                packages,
                runner,
            } => {
                let succeeded = self.succeeded.get(&instance_id).copied().unwrap_or(0);
                // Fix round 2 (F2): a failure settled at or after the end of the window its
                // admission was committed in (a run that overran the end) is the pair's latest and
                // one more in a row, but nothing follows from it (the gate lets the pair through
                // at that end): it counts nothing against the pair, sets nothing aside and writes
                // no record.
                let after_end = rule.window_end > 0 && observed_at_unix_ms >= rule.window_end;
                // SETASIDE-KEEP: and with the same packages, as ENTRY-A's pair compares them, so
                // a pair a release kept goes on only while its packages are the same.
                let previous = self
                    .pairs
                    .get(&key)
                    .filter(|pair| pair.window_end == rule.window_end && pair.packages == packages);
                let in_a_row = previous.map_or(1, |pair| pair.in_a_row.saturating_add(1));
                let runner_alone = runner.is_some()
                    && previous.is_none_or(|pair| {
                        pair.in_a_row == 0 || (pair.runner_alone && pair.runner == runner)
                    });
                // Fix round 2 (F1): only a failure whose wait is the longest interval can count
                // against the pair, so the evidence spans every shorter wait.
                let counts = !exempt && !after_end && sets_longest_wait(config, in_a_row);
                let (against, was_set_aside) = previous.map_or((0, false), |pair| {
                    (
                        pair.against
                            .saturating_add(u32::from(counts && succeeded > pair.succeeded)),
                        pair.set_aside,
                    )
                });
                // SETASIDE-KEEP fix round 1 (the coordinator's correction of K3 (b)): a released
                // pair is set aside again only by a failure after another scheduled run succeeded
                // on its instance since the release; until then it waits as its count in a row
                // says, the release's count carried on.
                let succeeded_at_release = previous.and_then(|pair| pair.succeeded_at_release);
                let succeeded_since_release = succeeded_at_release.is_none_or(|at| succeeded > at);
                let set_aside = !after_end
                    && rule.window_end > 0
                    && against > 0
                    && against >= u32::from(rule.threshold)
                    && succeeded_since_release;
                let until_unix_ms = if in_a_row > 1 {
                    observed_at_unix_ms
                        .saturating_add(config.interval_ms(in_a_row.saturating_sub(1)))
                } else {
                    0
                };
                let pair = FailurePair {
                    window_end: rule.window_end,
                    packages,
                    decision_id,
                    failure_code,
                    observed_at_unix_ms,
                    runner,
                    runner_alone,
                    in_a_row,
                    until_unix_ms,
                    succeeded,
                    against,
                    threshold: rule.threshold,
                    set_aside,
                    // #503 LADDER-HOLD fix round 2: the wait for the ladder is this failure's
                    // alone, none unless its lease end met the ladder ([`Self::hold_for_ladder`]);
                    // an earlier failure's is not carried on.
                    ladder_until_unix_ms: 0,
                    succeeded_at_release: succeeded_at_release.filter(|_| !succeeded_since_release),
                };
                let record = if after_end {
                    None
                } else if set_aside {
                    // In place of the wait's record: a pair set aside waits for its window's end.
                    (!was_set_aside).then(|| PacedRecord::SetAside(pair.clone()))
                } else {
                    (in_a_row > 1).then(|| PacedRecord::Waits(pair.clone()))
                };
                self.pairs.insert(key, pair);
                record
            }
        }
    }

    /// #503 LADDER-HOLD: the failure of the pair of `task_id` on `instance_id` that [`Self::settle`]
    /// counted just now started a ladder at its lease end, or had it suppressed by the instance's
    /// cool-down window, which ends at `until_unix_ms`: the pair is not dispatched on the instance
    /// before then (fix round 2: that failure's window alone, in place of any earlier one).
    /// `record` is what that settlement returned; the record it writes instead names the wait's
    /// end with the hold: a set-aside report stays as it is, and a failure that set no wait of its
    /// own (the first in a row, one settled after its activity window's end) now sets one and is
    /// said as a wait. Nothing changes for a pair the settlement did not keep.
    pub(crate) fn hold_for_ladder(
        &mut self,
        instance_id: InstanceId,
        task_id: &str,
        until_unix_ms: u64,
        record: Option<PacedRecord>,
    ) -> Option<PacedRecord> {
        let Some(pair) = self.pairs.get_mut(&(instance_id, task_id.to_owned())) else {
            return record;
        };
        pair.ladder_until_unix_ms = until_unix_ms;
        match record {
            Some(PacedRecord::SetAside(_)) => record,
            Some(PacedRecord::Waits(_)) | None => (pair.wait_end() > pair.observed_at_unix_ms)
                .then(|| PacedRecord::Waits(pair.clone())),
        }
    }

    /// #503 LADDER-HOLD fix round 2: the wait for the ladder of each pair of an instance of
    /// `instances` (each as the evaluation read it, [`LadderInstanceGate`]) ends for good at
    /// `now_unix_ms` once nothing holds it any more there: its fixed end has passed and the
    /// instance has no cool-down window in force, keeps no recovery the cool-down suppressed and
    /// has no ladder holding or waiting for it. From then on a window a later ladder opens on the
    /// instance (another task's) holds the pair no more. A pair of an instance not in `instances`
    /// is left as it is.
    pub(crate) fn end_ladder_waits(
        &mut self,
        instances: &BTreeMap<InstanceId, LadderInstanceGate>,
        now_unix_ms: u64,
    ) {
        for ((instance_id, _), pair) in &mut self.pairs {
            let Some(instance) = instances.get(instance_id) else {
                continue;
            };
            if instance
                .hold(pair.ladder_until_unix_ms, now_unix_ms)
                .is_none()
            {
                pair.ladder_until_unix_ms = 0;
            }
        }
    }

    /// SETASIDE-KEEP: a catalogue became active, or the scheduler workbench's check found a
    /// game's packages changed: each pair as `change` says of it (its instance and task), kept,
    /// released with its evidence ([`FailurePair::release`], with the scheduled runs that have
    /// succeeded on its instance now) or gone.
    pub(crate) fn change(&mut self, change: &dyn Fn(InstanceId, &str) -> PairChange) {
        let succeeded = &self.succeeded;
        self.pairs.retain(|(instance_id, task_id), pair| {
            match change(*instance_id, task_id.as_str()) {
                PairChange::Kept => true,
                PairChange::Released => {
                    pair.release(succeeded.get(instance_id).copied().unwrap_or(0));
                    true
                }
                PairChange::Gone => false,
            }
        });
    }

    /// External runners E4: the external runners `runners` were registered, new or with another
    /// entry (External runners R2: each the instance it is attached to and the kind that instance's
    /// packages name it by): each pair of that instance that waits or is set aside and whose latest
    /// failure ended over that kind is released ([`FailurePair::release_of_runner`]: with its
    /// evidence, but for failures in a row that all ended over it), one whose wait has just run out as
    /// well; every other pair stays as it is.
    pub(crate) fn release_of_runners(&mut self, runners: &BTreeSet<(InstanceId, String)>) {
        let succeeded = &self.succeeded;
        for ((instance_id, _), pair) in &mut self.pairs {
            let held = pair.until_unix_ms > 0 || pair.set_aside;
            if held
                && pair
                    .runner
                    .as_ref()
                    .is_some_and(|runner| runners.contains(&(*instance_id, runner.clone())))
            {
                pair.release_of_runner(succeeded.get(instance_id).copied().unwrap_or(0));
            }
        }
    }

    /// The pairs, by instance and catalog task.
    pub(crate) fn pairs(&self) -> &BTreeMap<(InstanceId, String), FailurePair> {
        &self.pairs
    }

    /// Test only: the pair of `task_id` on `instance_id`, if it has one.
    #[cfg(test)]
    pub(crate) fn pair(&self, instance_id: InstanceId, task_id: &str) -> Option<&FailurePair> {
        self.pairs.get(&(instance_id, task_id.to_owned()))
    }

    /// Test only: `pair` stands for `task_id` on `instance_id`, in place of its own.
    #[cfg(test)]
    pub(crate) fn seed(&mut self, instance_id: InstanceId, task_id: &str, pair: FailurePair) {
        self.pairs.insert((instance_id, task_id.to_owned()), pair);
    }
}

/// One pair as the evaluation reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FailurePacingGate {
    /// The pair's latest failure: its dispatch, its code and its settlement.
    pub(crate) decision_id: String,
    pub(crate) failure_code: CodeStr,
    pub(crate) observed_at_unix_ms: u64,
    /// Its failures in a row in the window.
    pub(crate) in_a_row: u32,
    /// The pair is not dispatched on the instance before this time (`0`: no wait).
    pub(crate) until_unix_ms: u64,
    /// The end of the activity window its failures were in (`0`: unknown).
    pub(crate) window_end_unix_ms: u64,
    /// Set aside until the window's end, with the failures against it and the rule's
    /// `escalation_threshold`.
    pub(crate) set_aside: Option<(u32, u16)>,
    /// #503 LADDER-HOLD: the pair is not dispatched on the instance before the end of the cool-down
    /// window its latest failure met the ladder in (`0`: none), whatever its activity window.
    pub(crate) ladder_until_unix_ms: u64,
}

impl FailurePacingGate {
    /// The gate of `pair`.
    pub(crate) fn of(pair: &FailurePair) -> Self {
        Self {
            decision_id: pair.decision_id.clone(),
            failure_code: pair.failure_code.clone(),
            observed_at_unix_ms: pair.observed_at_unix_ms,
            in_a_row: pair.in_a_row,
            until_unix_ms: pair.until_unix_ms,
            window_end_unix_ms: pair.window_end,
            set_aside: pair.set_aside.then_some((pair.against, pair.threshold)),
            ladder_until_unix_ms: pair.ladder_until_unix_ms,
        }
    }
}

/// #503 LADDER-HOLD fix round 1: what an instance holds a pair of it that waits for the ladder
/// with, as the evaluation reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LadderInstanceGate {
    /// The end of the instance's cool-down window in force (`0`: none was opened).
    pub(crate) cooldown_until_unix_ms: u64,
    /// When the recovery the cool-down suppressed that the instance keeps is due at the earliest
    /// (`None`: it keeps none). Fix round 2: one the lease sweep is admitting is still kept.
    pub(crate) kept_recovery_unix_ms: Option<u64>,
    /// Fix round 2: a ladder holds the instance or waits for it (its claim queued).
    pub(crate) ladder_active: bool,
}

impl LadderInstanceGate {
    /// The hold at `now_unix_ms` of a pair of the instance whose latest failure met the ladder in
    /// a cool-down window ending at `ladder_until_unix_ms` (`0`: none, or its wait has ended): the
    /// hold's end, the latest of that end, the instance's window in force and its kept recovery's
    /// due time, and whether the hold has no end of its own (a kept recovery, a ladder that holds
    /// or waits for the instance: the pair waits past that end, waking nothing of its own, until
    /// the recovery is taken up and its ladder's lease end wakes the driver). `None` for a pair that
    /// met no ladder, or once its end has passed with neither.
    pub(crate) fn hold(&self, ladder_until_unix_ms: u64, now_unix_ms: u64) -> Option<(u64, bool)> {
        if ladder_until_unix_ms == 0 {
            return None;
        }
        let open_ended = self.kept_recovery_unix_ms.is_some() || self.ladder_active;
        let until = ladder_until_unix_ms
            .max(self.cooldown_until_unix_ms)
            .max(self.kept_recovery_unix_ms.unwrap_or(0));
        (open_ended || now_unix_ms < until).then_some((until, open_ended))
    }
}

/// The pairs that may wait or be set aside, by instance alias and catalog task, as the evaluation
/// reads them.
#[derive(Debug, Clone, Default)]
pub(crate) struct FailurePacingGates {
    pairs: BTreeMap<(String, String), FailurePacingGate>,
    /// #503 LADDER-HOLD fix round 1: by alias, each instance a pair of which waits for the ladder.
    ladder_instances: BTreeMap<String, LadderInstanceGate>,
}

impl FailurePacingGates {
    pub(crate) fn new(pairs: BTreeMap<(String, String), FailurePacingGate>) -> Self {
        Self {
            pairs,
            ladder_instances: BTreeMap::new(),
        }
    }

    /// #503 LADDER-HOLD fix round 1: the gates with what each instance, by alias, holds its pairs
    /// that wait for the ladder with.
    pub(crate) fn with_ladder_instances(
        mut self,
        instances: BTreeMap<String, LadderInstanceGate>,
    ) -> Self {
        self.ladder_instances = instances;
        self
    }

    /// #503 LADDER-HOLD: the hold of `pair` on the instance `instance_id` (its alias) at
    /// `now_unix_ms`, while its latest failure's meeting with the ladder holds it: the hold's end,
    /// and whether it has no end of its own. Its end is the cool-down window's that failure met at
    /// the earliest, and (fix round 1) the instance's window in force, or its kept recovery's due
    /// time, when that is later; while the recovery is kept, or (fix round 2) a ladder holds or
    /// waits for the instance, the pair is held even past that time
    /// ([`LadderInstanceGate::hold`]). `None` for a pair that met no ladder or once its hold has
    /// passed.
    fn ladder_hold(
        &self,
        instance_id: &str,
        pair: &FailurePacingGate,
        now_unix_ms: u64,
    ) -> Option<(u64, bool)> {
        self.ladder_instances
            .get(instance_id)
            .copied()
            .unwrap_or_default()
            .hold(pair.ladder_until_unix_ms, now_unix_ms)
    }

    /// Position 4b, after the entry's pairs: the deferral of the task `task_id`'s candidate on the
    /// instance `instance_id` (its alias) at `now_unix_ms`, when its pair is set aside until its
    /// activity window's end (`instance_task_failure_set_aside`) or waits after its latest failure
    /// (`instance_task_failure_waiting`); each wakes at its end, and neither holds once the window
    /// has ended. #503 LADDER-HOLD: the wait lasts at least to the end of the cool-down window its
    /// latest failure met the ladder in, which the activity window's end does not cut; fix round 1:
    /// and on while the instance has a cool-down window in force (to its end) or keeps a recovery
    /// the cool-down suppressed (until it is taken up: its due time is the wake, and once that has
    /// come the wait wakes nothing of its own, the recovery's ladder ending in a lease end that
    /// wakes the driver); fix round 2: and while a ladder holds or waits for the instance (no wake
    /// of its own either). `None` for any other candidate. A fact refresh's names the code as its
    /// gate.
    pub(crate) fn deferral(
        &self,
        instance_id: &str,
        task_id: &str,
        now_unix_ms: u64,
        fact_refresh: bool,
    ) -> Option<CandidateEligibility> {
        let pair = self
            .pairs
            .get(&(instance_id.to_owned(), task_id.to_owned()))?;
        let window_end = pair.window_end_unix_ms;
        let window_open = window_end == 0 || now_unix_ms < window_end;
        let ladder = self.ladder_hold(instance_id, pair, now_unix_ms);
        if !window_open && ladder.is_none() {
            return None;
        }
        let pair_outcome = |code: HostCode| {
            let outcome = Outcome::new(code)
                .instance_id(instance_id)
                .task_id(task_id)
                .decision_id(pair.decision_id.as_str())
                .observed_at_unix_ms(pair.observed_at_unix_ms);
            match pair.failure_code.registered() {
                Some(failure_code) => outcome.failure_code(failure_code),
                None => outcome,
            }
        };
        let (code, outcome, wake) = match pair.set_aside {
            Some((count, threshold)) if window_end > 0 && window_open => {
                let code = HostCode::InstanceTaskFailureSetAside;
                let outcome = pair_outcome(code)
                    .count(count)
                    .limit_count(threshold)
                    .window_end_unix_ms(window_end);
                (code, outcome, Some(window_end))
            }
            _ => {
                let paced = if window_open {
                    wait_end(pair.until_unix_ms, window_end)
                } else {
                    0
                };
                let (until, open_ended) = ladder.map_or((paced, false), |(held, open_ended)| {
                    (paced.max(held), open_ended)
                });
                if now_unix_ms >= until && !open_ended {
                    return None;
                }
                let code = HostCode::InstanceTaskFailureWaiting;
                let outcome = pair_outcome(code)
                    .count(pair.in_a_row)
                    .next_eligible_unix_ms(until);
                // A wake that has come would be the evaluation's own time: a kept recovery past
                // its due time, or a ladder that holds or waits for the instance, wakes nothing of
                // its own.
                (code, outcome, (until > now_unix_ms).then_some(until))
            }
        };
        let reason = DecisionReason {
            outcome,
            detail: format!("Runtime instance task failure paced: instance_id={instance_id}"),
        };
        Some(if fact_refresh {
            CandidateEligibility::Refresh {
                reason,
                next_wake_unix_ms: wake,
                gate: code.code(),
                limit: None,
            }
        } else {
            CandidateEligibility::Deferred {
                reason,
                next_wake_unix_ms: wake,
            }
        })
    }
}
