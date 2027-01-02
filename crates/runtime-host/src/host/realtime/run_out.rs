// SPDX-License-Identifier: AGPL-3.0-only

//! A realtime takeover handed over (since 0.12.196, `runtime-client` 44; the owner's direction of
//! 12-27 that an application handed back while its battle still runs is resumed and marked as being
//! operated; the coordinator's rulings of 12-27 on it): the action `hand_over` of `RealtimeControl`,
//! and the looks at the battle while it runs out. `contracts/scheduling-pause.md`, "A battle that runs
//! out".
//!
//! **The hand-over** ([`HostShared::hand_over_realtime`]). Under a realtime takeover the request
//! judges the resume as the action `resume` does, with its confirmation and under a lease of its own:
//!
//! | the judgement | pressed | the takeover's holds | the request |
//! |---|---|---|---|
//! | paused, resumed and seen running | the resume | replaced | completed |
//! | running at the start | nothing | replaced | completed |
//! | another page of the package at the start | nothing | stand, as before | completed, no `run_out` |
//! | another page after the resume's press | the resume | replaced: the battle may come after it | completed |
//! | the resume not pressed, or not confirmed | nothing, or the resume | replaced | completed, `realtime_hand_over_unresumed` the cause, caused by that shortfall |
//! | no frame could be taken before a press | nothing | stand | that failure |
//!
//! Since 0.12.205 `realtime_hand_over_unresumed` of a request is a record of the ledger too
//! (`device_state_observed`, as every moment of a pause), so that what reads the ledger learns of it
//! as it does of one at a deadline.
//!
//! Holds that stand are released by the caller as they always were (`ResumeScheduling`). Under a
//! normal takeover the action answers `normal` at once: nothing is read, pressed or replaced.
//!
//! **The holds replaced.** Every application of the device the takeover holds (its pause of the same
//! reason and deadline) gets, in the place of that pause, one of the reason `takeover.running_out` that
//! ends `scheduling.realtime.run_out_within_ms` later, so that no other application of the device takes
//! the game from the front meanwhile. The rows of `host.scheduling_pause` are recorded first; then the
//! live table changes under one lock, so no application is without a pause in between and nothing is
//! dispatched to it (the precedent is `start_pause.rs`). The row of `host.realtime_holds` follows with the
//! new reason and deadline and no new member. A row that cannot be written changes nothing of the
//! pauses: the request is completed, `realtime_hand_over_unwatched` its warning and the answer's
//! `run_out.watched` false, and the battle has only the deadline; a start that finds the pause without
//! its row waits for the deadline too. A terminal record that cannot be written is the warning
//! `realtime_hand_over_unrecorded`, and the looks go on. Either is said in the daemon's log. A hold
//! whose own request still hands the device back (not yet `released`) refuses the hand-over before
//! anything is pressed, with the code a resume of it is refused with.
//!
//! What the new pause is: an instance pause like any other. The scheduler, the idle planner, the
//! ladder and the probes leave the application alone, a person's resume lifts it, a person's pause
//! takes its place, and the Runtime lifts it at its deadline (`pause_expiry.rs`), counted on after a
//! restart. No `RealtimeControl` names it as a hold: nobody holds that takeover any more.
//!
//! **The looks** ([`HostShared::look_at_run_outs`], [`HostShared::run_run_out_look`]). The lease sweep
//! queues a look at the battle every `scheduling.realtime.look_interval_ms` on a self-check claim (no
//! new claim kind), only while nothing holds or waits for the device, no blackout covers the
//! application, no fence and no global pause holds it; one that finds the device in use is none, and
//! stays due. A look is one frame (the package's own capture transaction) and one evaluation, and at
//! most one press on that frame, whose effect the next look sees. That look comes the set's
//! `confirm_within_ms` after the press, where the interval is longer, so that a battle that took the
//! resume is seen running before a person could pause it again. The package is loaded, after a restart,
//! with the device let go:
//!
//! | the frame shows | what follows |
//! |---|---|
//! | another page of the package | the second such look one after another ends the pause |
//! | a battle page | the battle runs: its resume is never pressed again |
//! | the paused page | the resume is pressed, while rounds are left and it was never seen running |
//! | nothing, or pages that tell no one reading apart | nothing |
//!
//! A round is one that pressed: the hand-over's own and the looks' together are at most
//! `scheduling.realtime.resume_rounds`, and none comes once the battle was seen running, so that the
//! Runtime never presses against a person who pauses the game. Two looks one after another must show a
//! page outside the battle before the pause ends, since ending it early loses the battle: a look that
//! shows anything else, and one that failed, starts the count again. The pauses then end as at their
//! deadline, by the same step, claim and reconnect (`HostShared::end_pauses_early`).
//!
//! **Fault isolation.** A failure of a look is said once per code in the daemon's log and the next look
//! comes an interval later; the deadline ends the pause whatever the looks do. One that poisons is
//! contained at the worker's root as every payload's.
//!
//! Memory only: what the looks saw and the rounds left. After a restart the looks go on and press
//! nothing (whether the battle was seen running is not known then), and the count starts again.
//!
//! Since 0.12.197:
//!
//! - A takeover nobody handed over is handed over at its deadline (`at_deadline.rs`), its holds replaced
//!   by the same step ([`HostShared::begin_run_out`]). Where that came first, a `hand_over` still under
//!   way finds that pause in the place of its hold and answers it as its own
//!   ([`HostShared::run_out_begun_already`]).
//! - An application the takeover only held beside the battle's is let go with it: once the battle's own
//!   application has no pause any more, or a person's, the pause of every other one ends too
//!   ([`HostShared::let_go_with_their_battles`]), its record `realtime_battle_let_go`. Which application
//!   had the battle is its row of `host.realtime_holds`; without one (`realtime_hand_over_unwatched`)
//!   the deadline ends them.
//! - An agent's new takeover (a tool's hold with a deadline) takes the place of the pause
//!   (`policy_dispatch.rs`, `pause_scheduling`): the looks end with it, and the pauses beside it stand,
//!   until that takeover takes those applications too or their deadline comes, so that none of them
//!   takes the agent's game from the front. One that cannot hold the device gives the place back
//!   ([`HostShared::put_run_out_back`]): the pause it displaced comes back in the step that would have
//!   lifted its hold, with its reason, its start and its deadline, and the battle's row where another
//!   write dropped it meanwhile. The looks go on as after a restart: they press nothing, and count anew.
//!
//! Since 0.12.205 so do they once a console's window had the device (`live_control.rs`,
//! [`HostShared::forget_run_out_counts`]): a person may have left the battle, entered another or paused
//! it there.

use super::super::host_claims::{HostClaimWork, HostKey};
use super::super::lease::HostClaim;
use super::super::pause_expiry::{EarlyEnd, ExpiringPause, sweep_error};
use super::super::policy_dispatch::KeptPause;
use super::super::scheduling_pause::PauseOrigin;
use super::*;
use crate::codes::HostLocation;
use crate::time::RuntimeClockSample;
use actingcommand_contract::{InstancePauseStage, LeasePriority, RealtimeRunOut};
use actingcommand_runtime_config::RealtimeRunOutConfig;

/// How many looks one after another must show a page outside the battle before its pause ends: never
/// one frame alone, since ending it early loses the battle. Since 0.12.197 also before a realtime
/// takeover's hold ends at its deadline.
pub(super) const CLEAR_LOOKS: u32 = 2;

/// The reason of the pause under which a battle handed over runs out.
fn running_out_reason() -> RuntimeHostResult<SchedulingPauseReason> {
    SchedulingPauseReason::new(TAKEOVER_RUNNING_OUT_PAUSE_REASON).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::SchedulingPauseStateInvalid,
            OPERATION,
            RuntimeErrorCode::RuntimeHalted,
        )
    })
}

/// The pause of a battle that runs out until `due_unix_ms`, as the rows of `host.realtime_holds` name
/// it.
fn running_out_until(due_unix_ms: u64) -> RuntimeHostResult<Hold> {
    Ok(Hold {
        reason: running_out_reason()?,
        due_unix_ms,
    })
}

/// Every pause in `table` under which a battle runs out, by alias.
fn running_out(table: &SchedulingPauseTable) -> Vec<ExpiringPause> {
    table
        .expiring()
        .into_iter()
        .filter(|pause| {
            table
                .instance_state(&pause.alias)
                .is_some_and(|held| held.pause_reason.as_str() == TAKEOVER_RUNNING_OUT_PAUSE_REASON)
        })
        .collect()
}

/// The applications of `device` that `hold` holds in `table`, `alias` first: a takeover holds every
/// application of its device by one reason and one deadline. `realtime_hold_missing` when it does not
/// hold `alias`; one of them whose own request still runs its stages refuses them all with the code a
/// resume of it is refused with (`scheduling_pause_draining`, `scheduling_pause_releasing`).
pub(super) fn takeover_holds(
    table: &SchedulingPauseTable,
    alias: &str,
    device: &[String],
    hold: &Hold,
) -> Result<Vec<String>, RequestFailure> {
    let held_by = |member: &str| hold_of(&seen_pause(table, member), &hold.reason);
    if held_by(alias).as_ref() != Some(hold) {
        return Err(hold_missing(alias, &hold.reason, &seen_pause(table, alias)));
    }
    let mut held = vec![alias.to_owned()];
    held.extend(
        device
            .iter()
            .filter(|member| {
                member.as_str() != alias && held_by(member.as_str()).as_ref() == Some(hold)
            })
            .cloned(),
    );
    for member in &held {
        let refusal = match table.instance_state(member).map(|state| state.stage) {
            Some(InstancePauseStage::Draining) => HostCode::SchedulingPauseDraining,
            Some(InstancePauseStage::Paused) => HostCode::SchedulingPauseReleasing,
            Some(InstancePauseStage::Released) | None => continue,
        };
        return Err(denied(RuntimeHostError::request(
            refusal,
            OPERATION,
            RuntimeErrorCode::InvalidRequest,
        )));
    }
    Ok(held)
}

/// `realtime_hand_over_unwatched`: nothing looks at the battle of `alias`, whose pause ends at
/// `due_unix_ms` and not before.
fn unwatched_warning(alias: &str, due_unix_ms: u64) -> Outcome {
    Outcome::new(RealtimeCode::HandOverUnwatched)
        .alias(alias)
        .due_at_unix_ms(due_unix_ms)
}

/// The pause that takes the place of a takeover's holds.
struct RunOutPause {
    reason: SchedulingPauseReason,
    since_unix_ms: u64,
    expires_at_unix_ms: u64,
    origin: PauseOrigin,
}

/// The pause of every application of `held` replaced by `pause` in `table`, each lift and each hold at
/// the scope's next revision, stage `released` as the pause it replaces.
fn replace_holds(
    table: &mut SchedulingPauseTable,
    held: &[String],
    pause: &RunOutPause,
) -> RuntimeHostResult<()> {
    for member in held {
        table.lift_instance(member)?;
        table.hold_named_instance_at_start(
            member,
            pause.reason.clone(),
            pause.since_unix_ms,
            pause.origin.clone(),
        )?;
        table.set_expiry(member, pause.expires_at_unix_ms);
    }
    Ok(())
}

/// Since 0.12.197: the pause of one application under which a battle runs out, as a new takeover that took
/// its place found it: the pause, and the row the looks go by where the battle is this application's
/// own.
pub(in crate::host) struct RunOutGivenWay {
    kept: KeptPause,
    row: Option<HoldRow>,
}

/// What one look at a battle that runs out saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// A page of the package that is no set's: outside the battle.
    Elsewhere,
    /// A battle page: it runs.
    Running,
    /// A set's paused page.
    Paused,
    /// No page, or pages that tell no one reading apart.
    Unclear,
}

/// What the Runtime saw and pressed so far under one application's pause while a battle runs out
/// (memory only): the pause's deadline, which tells it from another one; when the next look is due (the
/// Runtime's monotonic clock); the rounds left that may press the resume, none once the battle was
/// seen running or a window had the device; the looks one after another that showed a page outside the
/// battle; whether a claim of a look is queued or runs; whether the battle is over; and the failures
/// already said.
#[derive(Debug, Default)]
pub(in crate::host) struct RunOutWatch {
    due_unix_ms: u64,
    next_look_monotonic_ms: u64,
    rounds_left: u32,
    clear_looks: u32,
    in_flight: bool,
    over: bool,
    said: BTreeSet<&'static str>,
}

impl RunOutWatch {
    /// The watch of the pause that ends at `due_unix_ms`, its first look due at
    /// `next_look_monotonic_ms`, with `rounds_left` to press the resume in.
    fn new(due_unix_ms: u64, next_look_monotonic_ms: u64, rounds_left: u32) -> Self {
        Self {
            due_unix_ms,
            next_look_monotonic_ms,
            rounds_left,
            ..Self::default()
        }
    }

    /// `sight` counted; whether the battle is over by it.
    fn saw(&mut self, sight: Sight) -> bool {
        match sight {
            Sight::Elsewhere => self.clear_looks = self.clear_looks.saturating_add(1),
            Sight::Running => {
                self.clear_looks = 0;
                self.rounds_left = 0;
            }
            Sight::Paused | Sight::Unclear => self.clear_looks = 0,
        }
        self.over = self.clear_looks >= CLEAR_LOOKS;
        self.over
    }

    /// One of the rounds left taken, before its press is sent; `false` when none is left.
    fn take_round(&mut self) -> bool {
        let left = self.rounds_left.checked_sub(1);
        self.rounds_left = left.unwrap_or(0);
        left.is_some()
    }

    /// Since 0.12.205: a person has the device. No look before counts as one of two, and the resume is
    /// not pressed again: a battle found paused from now on may be that person's pause.
    fn person_took_the_device(&mut self) {
        self.rounds_left = 0;
        self.clear_looks = 0;
    }
}

/// By the alias of the paused application, [`RunOutWatch`].
pub(in crate::host) type RunOutWatches = BTreeMap<String, RunOutWatch>;

/// One look at a battle that runs out, on a self-check claim of its device's queue.
pub(in crate::host) struct PendingRunOutLook {
    instance_alias: String,
    instance_id: InstanceId,
    /// The deadline of the pause the look was queued under.
    due_unix_ms: u64,
    /// The instance and the look's causation: what a worker failure is recorded under.
    pub(in crate::host) links: EventLinksDraft,
}

/// The mark that a claim of a look is queued or runs, ended when the claim's run ends, however it
/// ends (a panic of the worker included), so that the sweep queues the next one.
struct LookInFlight<'a> {
    watches: &'a Mutex<RunOutWatches>,
    pending: &'a PendingRunOutLook,
}

impl Drop for LookInFlight<'_> {
    fn drop(&mut self) {
        if let Ok(mut watches) = self.watches.lock()
            && let Some(watch) = watches.get_mut(&self.pending.instance_alias)
            && watch.due_unix_ms == self.pending.due_unix_ms
        {
            watch.in_flight = false;
        }
    }
}

impl HostShared {
    /// `hand_over` of the realtime takeover of `alias` under `hold`, whose row is `row` (the module's
    /// description). Its holds are read before anything is looked at and again under the persist gate
    /// that replaces them; a hold gone meanwhile (a person's pause, a resume) replaces nothing, and
    /// after a press the request is then the resume's `realtime_unconfirmed` with that its `caused_by`.
    /// Since 0.12.197 a hold its deadline replaced meanwhile is answered as replaced: it is.
    /// Once the holds were replaced the request is completed: a row or a terminal record that could not
    /// be written is a warning of it, said in the daemon's log too. Only a failure that stops the
    /// Runtime ends it then, Failed and without an answer: the reason of the application's pause says
    /// that it was handed over.
    pub(super) fn hand_over_realtime(
        &self,
        context: RealtimeRequest<'_>,
        (alias, hold): (&str, &Hold),
        row: &HoldRow,
    ) -> Result<OperationSuccess, RequestFailure> {
        let action = RealtimeAction::HandOver;
        let config = self.realtime_run_out_config()?;
        let device = self.aliases_on_device_of(alias)?;
        {
            let table = lock(&self.scheduling_pause, OPERATION)?;
            takeover_holds(&table, alias, &device, hold)?;
        }
        let mut declared = self.realtime_observer(alias, row)?;
        let judged = self.judged_under_lease(context, (alias, hold), &mut declared, &action);
        let package_id = declared.package_id.clone();
        self.keep_realtime_observer(alias, declared)?;
        let LeaseJudged {
            mut judgements,
            instance_id,
            lease_id,
            mut fault,
            ran,
        } = judged?;
        let mut run_out = None;
        let mut unwatched = None;
        let mut replaced_here = false;
        if !judgements.found_no_battle() {
            let pressed = judgements.pressed();
            #[cfg(test)]
            self.at_hand_over_moment_for_test(HandOverMoment::LeaseLetGo)?;
            let _persist = lock(&self.scheduling_pause_persist_gate, OPERATION)?;
            #[cfg(test)]
            self.at_hand_over_moment_for_test(HandOverMoment::GateTaken)?;
            match self.begin_run_out(row, &device, (pressed, ran), &config) {
                Ok((begun, warning)) => {
                    run_out = Some(begun);
                    unwatched = warning;
                    replaced_here = true;
                }
                Err(failure) if ends_request(&action, &failure) => return Err(failure),
                Err(failure) => {
                    // The takeover's deadline came first and did all this request does.
                    if let Some(begun) =
                        self.run_out_begun_already(alias, &device, (pressed, ran))?
                    {
                        unwatched = (!begun.watched)
                            .then(|| unwatched_warning(alias, begun.expires_at_unix_ms));
                        run_out = Some(begun);
                    } else if pressed {
                        judgements.unconfirm_last_press();
                        fault = Some(match fault {
                            Some(first) => followed_by(first, &failure),
                            None => failure,
                        });
                    } else {
                        return Err(failure);
                    }
                }
            }
        }
        let mut answer = judgements.into_answer(alias, None);
        answer.run_out = run_out;
        let outcome = match (judged_failure(&answer, fault)?, &answer.run_out) {
            (Some(shortfall), Some(run_out)) => Some(
                Outcome::new(RealtimeCode::HandOverUnresumed)
                    .alias(alias)
                    .due_at_unix_ms(run_out.expires_at_unix_ms)
                    .caused_by(shortfall.outcome()),
            ),
            (Some(shortfall), None) => Some(shortfall.receipt_outcome()),
            (None, _) => None,
        };
        // The receipt's one warning: the resume's leads.
        let outcome = match (outcome, unwatched) {
            (Some(first), Some(unwatched)) => Some(first.link(CauseRelation::Secondary, unwatched)),
            (first, unwatched) => first.or(unwatched),
        };
        // Since 0.12.205 the ledger says it too, under this request's links: the terminal record holds
        // the answer, not its warning. Where the deadline replaced the holds, its own record says it.
        if replaced_here
            && let Some(unresumed) = outcome
                .as_ref()
                .filter(|outcome| outcome.is(RealtimeCode::HandOverUnresumed))
        {
            self.record_pause_moment(
                Ok(context
                    .request
                    .event_links(Some(instance_id), Some(lease_id), None)),
                unresumed.clone(),
            );
        }
        self.recorded(
            context,
            (instance_id, lease_id, package_id),
            &action,
            answer,
            outcome,
        )
    }

    /// The holds of the takeover `row` names on `device` replaced by the pause under which its battle runs
    /// out, and that battle watched; `pressed` and `ran` say whether its resume was pressed and the battle
    /// seen running already. Called under the persist gate: by a hand-over's request and, since
    /// 0.12.197, at the takeover's deadline (`at_deadline.rs`). Answers the pause and, where the row the
    /// looks go by could not be written, the warning that nothing looks at the battle, which the daemon's
    /// log says too: the deadline ends that pause, and no look does before it. A refusal to replace the
    /// holds leaves every one as it was; once they were replaced only a failure that stops the Runtime is
    /// returned, Failed.
    pub(super) fn begin_run_out(
        &self,
        row: &HoldRow,
        device: &[String],
        (pressed, ran): (bool, bool),
        config: &RealtimeRunOutConfig,
    ) -> Result<(RealtimeRunOut, Option<Outcome>), RequestFailure> {
        let alias = row.instance_alias.as_str();
        let mut begun =
            self.replace_takeover_holds((alias, &row.hold), device, config.run_out_within_ms)?;
        // Seen running once, the battle's resume is never pressed again.
        let rounds_left = if ran {
            0
        } else {
            config.resume_rounds.saturating_sub(u32::from(pressed))
        };
        match self.watch_running_battle(row, &begun, (config.look_interval_ms, rounds_left)) {
            Ok(()) => Ok((begun, None)),
            Err(failure) if ends_request(&RealtimeAction::HandOver, &failure) => {
                Err(unanswered(failure))
            }
            Err(failure) => {
                begun.watched = false;
                let warning = unwatched_warning(alias, begun.expires_at_unix_ms)
                    .caused_by(failure.error.outcome());
                self.fatal.report_warning(&warning);
                Ok((begun, Some(warning)))
            }
        }
    }

    /// Since 0.12.197: the pause under which the battle of `alias` runs out already, put in the place of
    /// the takeover's holds by its deadline while a request to hand it over was under way; `None` where
    /// `alias` has another pause or none. What that request pressed and saw counts for the looks too.
    /// Called under the persist gate.
    fn run_out_begun_already(
        &self,
        alias: &str,
        device: &[String],
        (pressed, ran): (bool, bool),
    ) -> Result<Option<RealtimeRunOut>, RequestFailure> {
        let reason = running_out_reason()?;
        let (hold, instance_aliases) = {
            let table = lock(&self.scheduling_pause, OPERATION)?;
            let Some(hold) = hold_of(&seen_pause(&table, alias), &reason) else {
                return Ok(None);
            };
            let held = takeover_holds(&table, alias, device, &hold)?;
            (hold, held)
        };
        let watched = self.realtime_row(alias, &hold)?.is_some();
        self.with_run_out_watch(alias, hold.due_unix_ms, |watch| {
            if ran {
                watch.rounds_left = 0;
            } else if pressed {
                watch.take_round();
            }
        })?;
        Ok(Some(RealtimeRunOut {
            pause_reason: hold.reason,
            expires_at_unix_ms: hold.due_unix_ms,
            instance_aliases,
            watched,
        }))
    }

    /// Since 0.12.197: what a new takeover of `alias` takes the place of: `kept`, its pause under which a
    /// battle runs out until `due_unix_ms`. Called under the persist gate, before the change. Rows that
    /// cannot be read give no row: no look reads them either, and the look says why.
    pub(in crate::host) fn run_out_giving_way(
        &self,
        alias: &str,
        due_unix_ms: u64,
        kept: KeptPause,
    ) -> Result<RunOutGivenWay, RequestFailure> {
        let row = match self.realtime_row(alias, &running_out_until(due_unix_ms)?) {
            Ok(row) => row,
            Err(failure) if failure.poison_runtime => return Err(failure),
            Err(_) => None,
        };
        Ok(RunOutGivenWay { kept, row })
    }

    /// Since 0.12.197: the new takeover of `alias` whose hold has `revision` could not hold the device:
    /// `gave_way`, the pause it took the place of, takes its place again (the module's description).
    /// `false` where that hold is gone already, ended by a person's pause or its deadline: nothing is
    /// changed then. A row that cannot be written is the warning of every such row, said in the daemon's
    /// log: the pause then ends at its deadline.
    pub(in crate::host) fn put_run_out_back(
        &self,
        alias: &str,
        revision: u64,
        gave_way: &RunOutGivenWay,
    ) -> RuntimeHostResult<bool> {
        // A watch the sweep has not forgotten yet may have rounds left; the one it begins for the pause
        // that comes back has none.
        lock(&self.realtime_run_outs, OPERATION)?.remove(alias);
        if !self.lift_failed_instance_pause(alias, revision, Some(&gave_way.kept))? {
            return Ok(false);
        }
        let Some(row) = &gave_way.row else {
            return Ok(true);
        };
        match self.write_realtime_holds(alias, &row.hold, Some(row.clone())) {
            Ok(()) => Ok(true),
            Err(failure) if ends_request(&RealtimeAction::HandOver, &failure) => {
                Err(sweep_error(failure))
            }
            // The pause that came back ended meanwhile, and its battle's row counts for nothing.
            Err(failure) if failure.error.code() == RealtimeCode::HoldMissing.as_str() => Ok(true),
            Err(failure) => {
                self.fatal.report_warning(
                    &unwatched_warning(alias, row.hold.due_unix_ms)
                        .caused_by(failure.error.outcome()),
                );
                Ok(true)
            }
        }
    }

    /// The aliases of the applications of `alias`'s device, itself among them.
    pub(super) fn aliases_on_device_of(&self, alias: &str) -> Result<Vec<String>, RequestFailure> {
        let instance_id = self.resolve_instance(alias)?.instance_id();
        Ok(self.device_aliases(instance_id)?)
    }

    /// The holds of the takeover `hold` on `device`, `alias`'s among them, replaced by the pause under
    /// which its battle runs out, `within_ms` at most (the module's description, "The holds
    /// replaced"). Called under the persist gate. A refusal leaves every hold as it was.
    fn replace_takeover_holds(
        &self,
        (alias, hold): (&str, &Hold),
        device: &[String],
        within_ms: u64,
    ) -> Result<RealtimeRunOut, RequestFailure> {
        let since_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let pause = RunOutPause {
            reason: running_out_reason()?,
            since_unix_ms,
            expires_at_unix_ms: since_unix_ms.saturating_add(within_ms),
            origin: PauseOrigin::set_in(self.owner_epoch)?,
        };
        let mut prospective = lock(&self.scheduling_pause, OPERATION)?.clone();
        let held = takeover_holds(&prospective, alias, device, hold)?;
        replace_holds(&mut prospective, &held, &pause)?;
        self.persist_scheduling_pauses(&prospective)?;
        // One lock from the first hold lifted to the last pause set: no reader of the table finds one
        // of these applications without a pause.
        let mut table = lock(&self.scheduling_pause, OPERATION)?;
        replace_holds(&mut table, &held, &pause)?;
        Ok(RealtimeRunOut {
            pause_reason: pause.reason,
            expires_at_unix_ms: pause.expires_at_unix_ms,
            instance_aliases: held,
            watched: true,
        })
    }

    /// The battle of `row`'s application watched under `run_out`, the pause that has just taken the
    /// place of its holds, in the same hold of the persist gate: its row of `host.realtime_holds`
    /// written for that pause, the package kept for the takeover, with its last press, kept for the
    /// looks, and the first look due `look_interval_ms` from now, `rounds_left` rounds left to press the
    /// resume in. A row that cannot be written is the failure answered: it leaves the pause to its
    /// deadline, and nothing looks at the battle.
    fn watch_running_battle(
        &self,
        row: &HoldRow,
        run_out: &RealtimeRunOut,
        (look_interval_ms, rounds_left): (u64, u32),
    ) -> Result<(), RequestFailure> {
        let alias = row.instance_alias.as_str();
        let next = HoldRow {
            hold: Hold {
                reason: run_out.pause_reason.clone(),
                due_unix_ms: run_out.expires_at_unix_ms,
            },
            ..row.clone()
        };
        self.write_realtime_holds_under_gate(alias, &next.hold, Some(next.clone()))?;
        if let Some(kept) = lock(&self.realtime_observers, OPERATION)?.get_mut(alias)
            && kept.row == *row
        {
            kept.row = next;
        }
        let next_look = self.monotonic_ms()?.saturating_add(look_interval_ms);
        lock(&self.realtime_run_outs, OPERATION)?.insert(
            alias.to_owned(),
            RunOutWatch::new(run_out.expires_at_unix_ms, next_look, rounds_left),
        );
        Ok(())
    }

    /// The lease sweep's step (the module's description, "The looks"): a look queued at every battle
    /// that runs out whose next look is due. What was kept for a pause that ended is forgotten; a pause
    /// a restart brought back is watched with no round left. An application's own failure is
    /// contained here; only one of the whole is returned.
    pub(in crate::host) fn look_at_run_outs(&self) -> RuntimeHostResult<()> {
        if self.fatal.is_shutdown_requested() {
            return Ok(());
        }
        let (held, all_held) = {
            let table = lock(&self.scheduling_pause, HostLocation::QueueRealtimeLooks)?;
            (running_out(&table), table.holds_global())
        };
        lock(&self.realtime_run_outs, HostLocation::QueueRealtimeLooks)?.retain(|alias, watch| {
            held.iter()
                .any(|pause| pause.alias == *alias && pause.expires_at_unix_ms == watch.due_unix_ms)
        });
        // No battle runs out: the step reads not even the clock.
        if held.is_empty() {
            return Ok(());
        }
        self.let_go_with_their_battles(&held)?;
        if all_held {
            return Ok(());
        }
        let now = self.runtime_clock_sample()?;
        let interval_ms = self.realtime_run_out_config()?.look_interval_ms;
        let next_look = now.monotonic_ms.saturating_add(interval_ms);
        for pause in held {
            let due = {
                let mut watches = lock(&self.realtime_run_outs, HostLocation::QueueRealtimeLooks)?;
                let watch = watches
                    .entry(pause.alias.clone())
                    .or_insert_with(|| RunOutWatch::new(pause.expires_at_unix_ms, next_look, 0));
                !watch.in_flight && !watch.over && now.monotonic_ms >= watch.next_look_monotonic_ms
            };
            if !due {
                continue;
            }
            match self.queue_run_out_look(&pause, now, next_look) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => {
                    self.note_failed_look(&pause.alias, pause.expires_at_unix_ms, &error)?;
                }
            }
        }
        Ok(())
    }

    /// Since 0.12.205: a console's window has taken `instance_id`'s device under its lease, so the looks at
    /// the battles that run out on it start their counts again and press nothing
    /// ([`RunOutWatch::person_took_the_device`]). Nothing where none runs out.
    pub(in crate::host) fn forget_run_out_counts(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let device = self.device_aliases(instance_id)?;
        let mut watches = lock(&self.realtime_run_outs, HostLocation::RunRealtimeLook)?;
        for alias in &device {
            if let Some(watch) = watches.get_mut(alias) {
                watch.person_took_the_device();
            }
        }
        Ok(())
    }

    /// Since 0.12.197: each pause of `held` that only stood beside a battle whose own application a person
    /// let go or paused ends from the next tick on (the module's description). The battle's application
    /// is the one its row of `host.realtime_holds` names under that same pause; it was let go when it has
    /// no pause any more, or one without a deadline. One with a deadline keeps the others: the battle runs
    /// out still, or an agent took the application over again.
    fn let_go_with_their_battles(&self, held: &[ExpiringPause]) -> RuntimeHostResult<()> {
        let rows = match self.realtime_hold_rows() {
            Ok(rows) => rows,
            Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
            // Rows that cannot be read say of no battle whose it is; the look at it says why.
            Err(_) => return Ok(()),
        };
        let mut let_go = Vec::new();
        for pause in held {
            let hold = running_out_until(pause.expires_at_unix_ms)?;
            let device = match self.aliases_on_device_of(&pause.alias) {
                Ok(device) => device,
                Err(failure) if failure.poison_runtime => return Err(sweep_error(failure)),
                // An application no longer registered; its removal forgets its pause.
                Err(_) => continue,
            };
            let battle = rows.iter().find(|row| {
                row.hold == hold
                    && row.instance_alias != pause.alias
                    && device.contains(&row.instance_alias)
            });
            let Some(battle) = battle else {
                continue;
            };
            let now_held = {
                let table = lock(&self.scheduling_pause, HostLocation::QueueRealtimeLooks)?;
                seen_pause(&table, &battle.instance_alias)
            };
            if !matches!(now_held, Some((_, Some(_)))) {
                let_go.push(pause.clone());
            }
        }
        self.end_pauses_early(&let_go, EarlyEnd::BattleLetGo)
    }

    /// One due look at the battle of `pause`: its claim queued once nothing holds or waits for the
    /// device, the next look then due at `next_look`; a later tick tries again otherwise. An
    /// application the takeover only held beside the battle's has no row and no battle: its pause ends
    /// with that one's.
    fn queue_run_out_look(
        &self,
        pause: &ExpiringPause,
        now: RuntimeClockSample,
        next_look: u64,
    ) -> RuntimeHostResult<()> {
        let (alias, due_unix_ms) = (pause.alias.as_str(), pause.expires_at_unix_ms);
        let hold = running_out_until(due_unix_ms)?;
        if self
            .realtime_row(alias, &hold)
            .map_err(sweep_error)?
            .is_none()
        {
            self.with_run_out_watch(alias, due_unix_ms, |watch| {
                watch.next_look_monotonic_ms = next_look;
            })?;
            return Ok(());
        }
        let instance_id = self
            .resolve_instance(alias)
            .map_err(sweep_error)?
            .instance_id();
        if self.blackout_covering(instance_id, alias)?.is_some()
            || self.resource_fenced(instance_id)?
            || self.instance_occupancy(instance_id, now.unix_ms)?.is_some()
            || self.device_held_for(instance_id)?.is_some()
        {
            return Ok(());
        }
        self.with_run_out_watch(alias, due_unix_ms, |watch| {
            watch.in_flight = true;
            watch.next_look_monotonic_ms = next_look;
        })?;
        let queued = self.claim_run_out_look(alias, instance_id, due_unix_ms);
        if queued.is_err() {
            self.with_run_out_watch(alias, due_unix_ms, |watch| watch.in_flight = false)?;
        }
        queued
    }

    /// The claim of a look: a minted holder on the Runtime's fixed connection, the scheduler's lease
    /// time and the self-check's claim kind (no new one), as an unavailable instance's probe is
    /// claimed. Its payload goes to the device's worker ([`Self::run_run_out_look`]); a refusal of the
    /// queue is recorded as the claim's and returned.
    fn claim_run_out_look(
        &self,
        alias: &str,
        instance_id: InstanceId,
        due_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let resolved = self.resolve_instance(alias).map_err(sweep_error)?;
        let issuer = self.events.issuer();
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let request = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: alias.to_owned(),
                holder_id,
            },
        )
        .map_err(|_| look_request_invalid())?;
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::QueueRealtimeLooks, &error)
            })?;
        let lease_ttl_ms = lock(&self.scheduler, HostLocation::QueueRealtimeLooks)?
            .config()
            .lease_ttl_ms;
        let links = self
            .events
            .system_links()?
            .with_instance_id(issuer.issue_registered_instance(instance_id))
            .with_causation_id(causation_id);
        self.request_host_claim_work(
            HostClaim {
                request: &request,
                instance_alias: alias,
                holder_id,
                connection_id,
                kind: ClaimKind::SelfCheck,
                priority: LeasePriority::Normal,
                lease_ttl_ms,
            },
            HostClaimWork::RunOutLook(PendingRunOutLook {
                instance_alias: alias.to_owned(),
                instance_id,
                due_unix_ms,
                links,
            }),
        )
        .map_err(sweep_error)
    }

    /// A granted look on the device's worker: nothing at a shutdown, while a blackout covers the
    /// application, or once its pause ended or was displaced; else one look ([`Self::look_once`]), what
    /// it saw counted, and the key let go. After a restart the package is not in memory: the key is let
    /// go first, then the package is loaded, and the look is due again at once. Only a failure of the
    /// payload is returned.
    pub(in crate::host) fn run_run_out_look(
        &self,
        pending: &PendingRunOutLook,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        let _in_flight = LookInFlight {
            watches: &self.realtime_run_outs,
            pending,
        };
        let (alias, due_unix_ms) = (pending.instance_alias.as_str(), pending.due_unix_ms);
        if self.fatal.is_shutdown_requested()
            || self
                .blackout_covering(pending.instance_id, alias)?
                .is_some()
        {
            return self.release_host_key(&key);
        }
        let hold = running_out_until(due_unix_ms)?;
        let row = match self.row_of_running_battle(alias, &hold) {
            Ok(Some(row)) => row,
            Ok(None) => return self.release_host_key(&key),
            Err(failure) => return self.end_failed_look(pending, &key, failure),
        };
        let kept = lock(&self.realtime_observers, HostLocation::RunRealtimeLook)?
            .remove(alias)
            .filter(|kept| kept.row == row);
        let Some(mut declared) = kept else {
            self.release_host_key(&key)?;
            return match self.reloaded_observer(alias, &row) {
                Ok(loaded) => {
                    self.keep_realtime_observer(alias, loaded)
                        .map_err(sweep_error)?;
                    let now = self.monotonic_ms()?;
                    self.with_run_out_watch(alias, due_unix_ms, |watch| {
                        watch.next_look_monotonic_ms = now;
                    })
                    .map(|_| ())
                }
                Err(failure) if failure.poison_runtime => Err(*failure.error),
                Err(failure) => self.note_failed_look(alias, due_unix_ms, &failure.error),
            };
        };
        let looked = self.look_once(pending, &hold, &mut declared, &key);
        self.keep_realtime_observer(alias, declared)
            .map_err(sweep_error)?;
        let sight = match looked {
            Ok(sight) => sight,
            Err(failure) => return self.end_failed_look(pending, &key, failure),
        };
        let over = self
            .with_run_out_watch(alias, due_unix_ms, |watch| watch.saw(sight))?
            .unwrap_or(false);
        let released = self.release_host_key(&key);
        if over {
            self.end_run_out(alias, due_unix_ms)?;
        }
        released
    }

    /// The row of `alias` under `hold`, the pause its battle runs out under, while that pause still
    /// holds it.
    fn row_of_running_battle(
        &self,
        alias: &str,
        hold: &Hold,
    ) -> Result<Option<HoldRow>, RequestFailure> {
        let seen = {
            let pauses = lock(&self.scheduling_pause, HostLocation::RunRealtimeLook)?;
            seen_pause(&pauses, alias)
        };
        if hold_of(&seen, &hold.reason).as_ref() != Some(hold) {
            return Ok(None);
        }
        self.realtime_row(alias, hold)
    }

    /// One look under `key`: one frame, one evaluation of the package and, on a set's paused page while
    /// a round is left, one press of its resume on that frame, under every rule a judgement presses by.
    /// The round is taken before the press is sent, so a press that failed counts too. Once it was sent
    /// the next look is due when the set's own time to confirm it is over, the interval at the latest.
    fn look_once(
        &self,
        pending: &PendingRunOutLook,
        hold: &Hold,
        declared: &mut RealtimeObserver,
        key: &HostKey,
    ) -> Result<Sight, RequestFailure> {
        let alias = pending.instance_alias.as_str();
        let request = key.request.validate().map_err(|_| look_request_invalid())?;
        let action = RealtimeAction::HandOver;
        let mut judging = Judging {
            host: self,
            action: &action,
            context: RealtimeRequest {
                original: &key.request,
                request: &request,
                named: None,
                holder_id: key.token.holder_id(),
                connection_id: key.connection_id,
            },
            alias,
            hold,
            token: &key.token,
            instance_id: pending.instance_id,
            provenance: self.resolve_instance(alias)?.provenance(),
            declared,
            first_round_ms: None,
            bound_at: 0,
            last_round_begun: None,
            fault: None,
        };
        let round = judging.round()?;
        let set = match seen(&judging.declared.entry, round.complete, &round.pages) {
            Seen::Elsewhere => return Ok(Sight::Elsewhere),
            Seen::Battle(_) => return Ok(Sight::Running),
            Seen::Ambiguous | Seen::Nothing => return Ok(Sight::Unclear),
            Seen::Paused(set) => set,
        };
        let click = resolved_click(&round, set, RealtimePress::Resume)
            .filter(|_| !judging.repress_waits(&round, set, RealtimePress::Resume));
        if let Some(click) = click {
            judging.check_hold()?;
            let round_taken = self
                .with_run_out_watch(alias, hold.due_unix_ms, RunOutWatch::take_round)?
                .unwrap_or(false);
            if round_taken {
                let returned = judging.press(&round, set, RealtimePress::Resume, click)?;
                let confirmed_by =
                    returned.saturating_add(judging.declared.entry.sets[set].confirm_within_ms);
                self.with_run_out_watch(alias, hold.due_unix_ms, |watch| {
                    watch.next_look_monotonic_ms = watch.next_look_monotonic_ms.min(confirmed_by);
                })?;
            }
        }
        Ok(Sight::Paused)
    }

    /// The battle of `alias` is over: the pauses it kept on its device are lifted from the next tick
    /// on, before their deadline.
    fn end_run_out(&self, alias: &str, due_unix_ms: u64) -> RuntimeHostResult<()> {
        let device = self.aliases_on_device_of(alias).map_err(sweep_error)?;
        let kept = {
            let table = lock(&self.scheduling_pause, HostLocation::RunRealtimeLook)?;
            running_out(&table)
        };
        let ended = kept
            .into_iter()
            .filter(|pause| {
                pause.expires_at_unix_ms == due_unix_ms && device.contains(&pause.alias)
            })
            .collect::<Vec<_>>();
        self.end_pauses_early(&ended, EarlyEnd::BattleLeft)
    }

    /// A look that failed with `failure`: one that poisons is the payload's, contained at the worker's
    /// root, which leaves the key to it; any other lets the key go and is said
    /// ([`Self::note_failed_look`]).
    fn end_failed_look(
        &self,
        pending: &PendingRunOutLook,
        key: &HostKey,
        failure: RequestFailure,
    ) -> RuntimeHostResult<()> {
        if failure.poison_runtime {
            return Err(*failure.error);
        }
        let released = self.release_host_key(key);
        self.note_failed_look(&pending.instance_alias, pending.due_unix_ms, &failure.error)?;
        released
    }

    /// A look at the battle of `alias` failed with `error`: the daemon's log says it once per pause and
    /// code, as a skipped background step is said, no look before it counts as one of two, and the
    /// next comes an interval later.
    fn note_failed_look(
        &self,
        alias: &str,
        due_unix_ms: u64,
        error: &RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        let interval_ms = self.realtime_run_out_config()?.look_interval_ms;
        let next_look = self.monotonic_ms()?.saturating_add(interval_ms);
        let say = self
            .with_run_out_watch(alias, due_unix_ms, |watch| {
                watch.clear_looks = 0;
                watch.next_look_monotonic_ms = next_look;
                watch.said.insert(error.code())
            })?
            .unwrap_or(false);
        if say {
            self.fatal.report_skipped(&error.outcome());
        }
        Ok(())
    }

    /// `change` made to the watch of `alias`'s pause that ends at `due_unix_ms`; `None` when there is
    /// none any more.
    fn with_run_out_watch<T>(
        &self,
        alias: &str,
        due_unix_ms: u64,
        change: impl FnOnce(&mut RunOutWatch) -> T,
    ) -> RuntimeHostResult<Option<T>> {
        let mut watches = lock(&self.realtime_run_outs, HostLocation::RunRealtimeLook)?;
        Ok(watches
            .get_mut(alias)
            .filter(|watch| watch.due_unix_ms == due_unix_ms)
            .map(change))
    }
}

/// A claim of a look whose own request its contract check refuses: a failure of the Runtime.
pub(super) fn look_request_invalid() -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::HostKeyRequestInvalid,
        HostLocation::RunRealtimeLook,
        RuntimeErrorCode::RuntimeHalted,
    )
}

/// Since 0.12.197, tests only: where a hand-over, its battle judged, runs the hook a test set.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandOverMoment {
    /// Its lease let go, before the persist gate is taken.
    LeaseLetGo,
    /// The persist gate taken, before the holds are read again.
    GateTaken,
    /// The look at a takeover's deadline judged its battle: its claim still holds the device, and
    /// nothing follows from the look yet (`at_deadline.rs`).
    LookedAtDeadline,
}

/// Since 0.12.197, tests only: a hook and the moment of a hand-over it runs at.
#[cfg(test)]
pub(in crate::host) type HandOverHook = (HandOverMoment, Box<dyn FnOnce() + Send>);

#[cfg(test)]
impl HostShared {
    /// Runs, once, the hook a test set for `moment` of a hand-over.
    pub(super) fn at_hand_over_moment_for_test(
        &self,
        moment: HandOverMoment,
    ) -> RuntimeHostResult<()> {
        let hook = lock(&self.hand_over_hook_for_test, OPERATION)?.take_if(|(at, _)| *at == moment);
        if let Some((_, hook)) = hook {
            hook();
        }
        Ok(())
    }
}

/// Since 0.12.196, tests only.
#[cfg(test)]
impl RuntimeHost {
    /// Since 0.12.197: `hook` run once, on the thread that gets there, when the next hand-over reaches
    /// `moment` (a request's only with its battle on).
    pub(crate) fn run_in_hand_over_for_test(
        &self,
        moment: HandOverMoment,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        *lock(
            &self.shared_ref(OPERATION)?.hand_over_hook_for_test,
            OPERATION,
        )? = Some((moment, hook));
        Ok(())
    }

    /// What the looks at the battle of `alias` that runs out know: the rounds left, the looks one after
    /// another that showed a page outside it, and whether one is queued or runs; `None` when no battle
    /// of it runs out.
    pub(crate) fn run_out_watch_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<(u32, u32, bool)>> {
        Ok(
            lock(&self.shared_ref(OPERATION)?.realtime_run_outs, OPERATION)?
                .get(alias)
                .map(|watch| (watch.rounds_left, watch.clear_looks, watch.in_flight)),
        )
    }

    /// When the next look at the battle of `alias` that runs out is due, on the Runtime's monotonic
    /// clock: a look queued moves it on; `None` when no battle of it runs out.
    pub(crate) fn run_out_next_look_for_test(&self, alias: &str) -> RuntimeHostResult<Option<u64>> {
        Ok(
            lock(&self.shared_ref(OPERATION)?.realtime_run_outs, OPERATION)?
                .get(alias)
                .map(|watch| watch.next_look_monotonic_ms),
        )
    }

    /// One tick of the looks at the battles that run out, as the lease sweep runs it (the sweep's own
    /// ticks go on beside it): a look that is due and has nothing in its way is queued when it returns.
    pub(crate) fn run_out_look_tick_for_test(&self) -> RuntimeHostResult<()> {
        self.shared_ref(OPERATION)?.look_at_run_outs()
    }
}
