// SPDX-License-Identifier: AGPL-3.0-only

//! IDLE-1 (Alice's ruling 41 of 10-24 and her ruling of 10-25; Workflow #386 comment
//! 6393646823) and IDLE-2 (the owed wake, after v0.12.13 in production on 10-26): the idle
//! planner. It decides, for one instance at one idle check, whether the instance's idle action
//! runs now or whether an idle instance is brought back now, from what the instance shows
//! ([`IdleView`]), the scheduler's latest plan for it ([`IdlePlan`]: the latest policy
//! evaluation's due candidates and next wake for the instance, the evaluator's own; no other
//! estimate) and its idle keys in effect. It is pure: no clock, no device, no ledger. The host
//! (`host/idle.rs`) gathers the inputs at every policy cycle and every lease sweep, carries the
//! steps out and reports their ends ([`IdlePlanner::finished`]).
//!
//! The rule (ruling 41): close the application when there is no task, and bring it back through
//! the startup package when a task is due.
//!
//! - **The action** runs only when the instance is in no one's use (no lease, no queued request,
//!   no keyless manual, Lab or ladder work), no scheduling pause holds it, its emulator runs (the
//!   state both actions leave), it can be brought back (a startup package, and for
//!   `stop_emulator` its configured emulator start), and the plan, one that counts the end of the
//!   instance's last run, has no due task or fact-refresh reading and none closer than
//!   `idle.min_gap_ms`. IDLE-3 (#447, register §1.332): a plan counts the end of the instance's
//!   last run when its evaluation counted the end of every run the policy dispatched on the
//!   instance (as it read its inputs the policy held no dispatch of the instance that was still
//!   open, from its intent to its completion, and none has been opened since:
//!   [`IdleView::run_uncounted`] is false) and, for work the policy does not dispatch (manual,
//!   direct, Lab, ladder and host runs), it was evaluated after the last check that found the
//!   instance in use. On the action's key the host reads the latest plan again by the same rule
//!   ([`stands_on_key`]). It runs once: the instance is `Acting` until the host reports the end
//!   ([`IdleEnd`]). Done, it is
//!   `Idle` and owes its wake. Sent and failed with its result unknown (a `close_app` whose stop
//!   request failed: the application may be closed), it is `Idle` and owes its wake all the
//!   same. Not performed, it is `Failed`: it is left as it is, with no wake; only work on it
//!   again ends the wait, so the next due task goes through the normal path.
//! - **An action that cannot work** (Fail Loud): an instance that could not be brought back after
//!   its action in effect (no startup package, or for `stop_emulator` no configured emulator
//!   start) never acts, and the planner says so once per action in effect
//!   ([`IdleStep::Unsupported`], naming what is missing), not silently at every check.
//! - **An owed wake survives everything until it is queued.** The wake is an `Idle` instance's
//!   only exit. It comes:
//!   - at its time: the next due task's time minus the action's wake lead, the earlier of the one
//!     planned at the action and the one every later plan gives;
//!   - at once, when a plan shows a task of the instance due (a task that waits for a
//!     fact-refresh reading too: the wake's claim is queued before the reading's dispatch is
//!     admitted, so the reading does not meet a closed application). IDLE-WG (0.12.27): due means
//!     dispatchable now; a task a blackout or a closed activity window holds back is not due,
//!     also when a hold of the instance hides those gates in its decision, and it moves the wake
//!     only to the time they let it through (minus the lead). #484 IDLE-W2 (0.12.75): so is a
//!     task that a pause or a held key defers while a later gate of the order of the deferrals
//!     would hold it back (a spent budget, a backoff, the activity interval among them): the
//!     plan counts it as that gate answers it (`schedule_explanation::IdleHeldAhead`);
//!   - at once, when the action in effect is no longer the one taken (the switch).
//!
//!   #484 IDLE-W2: the wake says why it came ([`IdlePlanner::woken_by`], the vocabulary
//!   `idle_wake_cause`), the first that holds of a task due, the switch, a wake the start owed
//!   (restored woken, or with no usable record, [`IdlePlanner::restore_owed`]) and its time.
//!
//!   IDLE-1P (#405): a fact-refresh reading alone neither wakes an idle instance nor sets its
//!   wake: the scheduler holds a reading of a closed instance back until its next natural wake
//!   unless a task that needs it is due (`fact_refresh_pending`, gate `instance_idle_action`), so
//!   a status read never cold-starts a game.
//!
//!   Nothing in between cancels it: a claim, a queued request, a held admission guard (the
//!   emulator watch's status read, a keyless observe), the action's own claim, a person's run or
//!   a pause. A wake that comes due while the instance is held is queued all the same, and its
//!   claims wait behind the holder. `stop_emulator` wakes through the configured emulator start
//!   and the startup package, `close_app` through the startup package. PAUSE-AUTO (0.12.34,
//!   Alice's ruling 117 A): a `stop_emulator` wake is not queued while an automatic start may not
//!   start the emulator ([`IdleView::start_held`]); it stays owed ([`IdleStep::WakeHeld`]), and so
//!   does one whose configured start met that hold on its key ([`IdlePlanner::wake_held`]).
//! - **Never acted on again before the wake.** An `Idle` instance is never acted on. Work in
//!   between neither strands it (the owed wake follows at its time) nor cycles it: after the
//!   wake, the action runs again only once a plan that counts the instance's last work (by the
//!   rule above) shows a gap of at least `idle.min_gap_ms`, so a gap has at most one action and
//!   one wake.
//! - **A start keeps them** (IDLE-1P, #405; production 10-27: a restart at 17:32 forgot a game
//!   closed since 14:35 and its 17:54 wake, and its 18:01 task met the closed game). The host
//!   keeps the instances the action closed or is closing, each with its action and wake
//!   ([`IdlePlanner::closed`], the runtime fact `host.idle_state`), and the next start restores
//!   them as idle ([`IdlePlanner::restore`]): each owes its wake, which comes at once when its
//!   time has passed or a plan shows a task due. An action in flight at the stop, and an instance
//!   whose state the start does not know, are restored as closed too, never as open; the latter
//!   owes its wake at the start, so the start's first check wakes it once (review N-1).
//! - **Closed until the startup package has run** (#405 O-2, 0.12.25): a woken instance is not
//!   open yet. Its wake only queues claims (the startup package, after `stop_emulator` the
//!   configured emulator start first), which wait behind a pause or a deploy's hold in memory, so
//!   the instance stays closed and woken (`Woken`, kept as such) for as long as those claims hold
//!   it: until its startup package has run and the instance is free again. A start restores a
//!   woken instance as idle owing its wake at the time it was woken, so the start's first check
//!   queues its startup package again instead of finding a closed game counted as open. Once the
//!   instance is free, its wake's claims have ended (its startup package ran, or the claims ended
//!   without it: a claim an emulator control cancelled), and it is active again, as after every
//!   wake before. A wake's configured start that finds the emulator already running (a restart
//!   came after it had started the emulator) still queues the startup package (review M-1).
//! - **A startup package queued behind a pause is kept too** (W2-B, 0.12.26; review W1-6 M1):
//!   an emulator start (an operator's `start` / `restart`, or a configured start: the daemon
//!   start's, the emulator watch's) whose startup package's claim waits queued behind a scheduling
//!   pause is kept with the closed instances ([`KeptState::startup_queued`]), so a restart before
//!   the resume, which drops that claim, does not lose the package: the next start queues it
//!   again. It is kept until its claim is granted or an emulator control cancels it (a stop), so
//!   it runs once. A woken instance is not kept so: its wake's record already brings its startup
//!   package back.
//!
//! IDLE-2 (0.12.54; Alice's words of 11-11: 「根据任务间隔时间自动选择是关闭模拟器还是关闭应用还是回到主页面」; the
//! coordinator's rulings on Workflow #386, comment 6787682270): the action `auto`.
//!
//! - **One tier by the gap, directly.** When an active instance meets every condition above but
//!   the gap, `auto` reads the gap `g` to its next work (the plan's next task or reading, the
//!   earlier, as `idle.min_gap_ms` reads it) and takes one tier: below
//!   `idle.return_home_min_gap_ms` nothing; up to `idle.min_gap_ms` a rest at home; up to
//!   `idle.stop_emulator_min_gap_ms` `close_app`; from there on, or with no next work,
//!   `stop_emulator`. The tier never exceeds what the instance can be brought back from
//!   ([`IdleView::auto_cap`]): without its configured emulator start `close_app`, without a
//!   startup package a rest only (its `instance_idle_action_unsupported` once, as today; a rest
//!   needs no way back). `close_app` and `stop_emulator` are then exactly the actions above, with
//!   their own wakes.
//! - **A rest** ([`IdleStep::Rest`]) runs once per idle stretch: the instance rests
//!   (`Resting`) until the host reports its end, whatever it is, and is then `Rested`: it owes no
//!   wake, is not kept in `host.idle_state`, and is never rested again until work holds it. A
//!   later plan with a longer gap takes a higher tier from it as from an active instance.
//! - **The switch under `auto`.** An idle instance's wake comes at once for a switched action;
//!   under `auto` the action is switched only when the tier it took is no longer one `auto` allows
//!   on it, so a restart that restores a closed application under `auto` does not wake it.
//!
//! Workflow #526 A1 (`actingd-config` revision 57): the action `return_home`, `auto`'s rest alone.
//! From `idle.return_home_min_gap_ms` on, however far the next work is or with none, the instance
//! rests once per idle stretch by the rest above ([`IdleStep::Rest`]); no higher tier is ever
//! taken, so it never closes, never stops, owes no wake and is never kept. A rest needs no way
//! back, so nothing is missing for it ([`IdleView::missing`]); the ladder rung may not stop its
//! emulator ([`IdleView::may_stop_emulator`]), and relief only as its last resort (below); an
//! instance idle after another action is woken at once when its action becomes `return_home` (a
//! switched action).
//!
//! Relief's last resort (0.12.195, the owner's ruling of 12-27; `contracts/emulator-control.md`,
//! "Relief below the start gate"): `none`, `return_home` and (fix round 1) `close_app` keep an
//! instance's emulator always on, and no check here ever stops one. Relief may, when the host's
//! commit is short and no emulator an idle action may stop is left to stop: on every condition it
//! asks of those, and only where the instance can be brought back
//! ([`IdlePlanner::may_relieve_always_on`]). The instance then sleeps as after any `stop_emulator`,
//! and [`IdlePlanner::relieve_always_on`] marks that sleep, kept across a start: its action in effect
//! never was the one taken, so while it still is one of the three it is no switch, and the
//! instance's next due task wakes it, not the next check. Fix round 1: of either kind relief also
//! takes an instance asleep already whose emulator runs all the same (`close_app` leaves it on;
//! `InstanceIdle::sleeps_with_emulator_on`): the stop done, it sleeps on as after `stop_emulator`; not
//! carried out or not performed, it sleeps on as before, owing the same wake
//! (`InstanceIdle::relieved_from`). And a wake no scheduled run answered withholds relief's stop for
//! its hold counted from the wake itself (`UnansweredWake::withholds_relief`), not from a check or a
//! look of relief that met it, said once for the wake ([`IdlePlanner::take_relief_withheld`]).
//!
//! Workflow #526 A2: a handset alone on its device has no emulator ([`IdleView::handset`]).
//! `return_home` alone acts on it; every other action leaves it as it was (`close_app`, the
//! default, would stop its application). Its rest is decided on the conditions above with "it may
//! rest" ([`HandsetRest`]) in place of a running emulator. One that may not rest at the check that
//! would rest it gives this idle stretch up as if it had rested: no step, nothing recorded, no rest
//! later in the stretch, and only work on it starts the next one. So does one found unable to rest
//! again on the rest's key ([`IdlePlanner::rest_forgone`]).
//!
//! Workflow #526 A3a (`actingd-config` revision 58): a member of a device group of several, whose
//! members may name `none` or `return_home`. The device rests by its member in front alone
//! ([`IdleView::member`], [`MemberRest`]): the member the host holds in front of the device, by its
//! own action, on the plans of every member of the device read as one ([`device_plan`]), so that
//! any member's work due, closer than the threshold or not counted yet keeps the device from
//! resting, and the rest's next due time is the device's earliest. Fix round 1: the plan of another
//! member a scheduling pause holds is not among them (`HostShared::plan_aliases`): its work waits
//! for its pause, not for the device; nor (rest undispatchable, 0.12.188) is that of another member
//! whose instance the latest evaluation could dispatch nothing on
//! (`schedule_explanation::IdleNotRun::undispatchable`). Every other member, and every member while none is known in
//! front or a member of the device is fenced or held by a player, takes no step and keeps its
//! stretch as it is; work on any member ends every member's stretch, since the device's lease,
//! queue and admission guard are one ([`IdleView::in_use`]).
//!
//! #486 ASLEEP-1 (0.12.77; register §1.497): an instance whose emulator its idle action stops or
//! holds stopped ([`IdlePlanner::emulators_held_stopped`]) is asleep when nothing but that stop
//! withdrew its availability (`HostShared::asleep_for_policy`); the evaluation judges it as if it
//! were available, and the plan this module reads follows (fix round 1: on an instance whose idle
//! action can stop its emulator, a decision a gate without a time holds names no wake in it,
//! `schedule_explanation::IdleDraft`). Ruling 6, the
//! bound on what that foresaw not: a wake whose work started the instance's emulator stays
//! unanswered ([`IdlePlanner::check_with_due_task`]) until a scheduled run is admitted on the
//! instance after it ([`IdleView::latest_admission`]), another idle configuration of the
//! instance or a Runtime start ends it (#486 ASLEEP-3 fix round 2: a catalog's activation no
//! more, nor a reading's run); meanwhile the emulator is not stopped again (`auto` takes
//! `close_app` at most, a plain `stop_emulator` nothing) and the first check that would have
//! stopped it makes one warning due
//! ([`IdlePlanner::take_withheld`]).
//!
//! #486 ASLEEP-2 (0.12.78; register §1.506): so is an instance whose application its idle action
//! closes or holds closed ([`IdlePlanner::applications_held_closed`]), its startup package able to
//! bring it back, while nothing withdrew its availability; and a wake after `close_app` whose
//! startup package ran to its end ([`IdlePlanner::wake_started_application`]) stays unanswered as
//! above: meanwhile the application is not closed again (`auto` rests at home at most, a plain
//! `close_app` nothing), with the same one warning.
//!
//! #486 ASLEEP-3 (0.12.79; register §1.512; production v0.12.78 on 11-22: a wake no scheduled run
//! answered kept an emulator running with no end). Ruling 1: the withheld action expires by itself.
//! From the first check that withholds it, an unanswered wake holds the action back for its hold
//! ([`unanswered_hold_ms`]: the larger of twice the wake lead in effect of the action it brought the
//! instance back from and [`HOLD_FLOOR_MS`], doubled for each consecutive unanswered wake of the
//! instance before it, at most [`HOLD_CAP_MS`]; fix round 1, ruling 2: the bound depends on no
//! setting), and once the hold has passed the check takes the action as if no wake had been; an
//! answer (the admission of a scheduled task's run on the instance, another idle configuration)
//! ends the streak, and a Runtime start forgets it; fix round 2 (rulings 1 and 2): a catalog's
//! activation and a reading's run answer nothing. Ruling 3: a wake the start owes (an instance
//! restored woken, or with no usable record) waits for the start's first plan and comes, as a sleeping
//! instance's, for a task due, a switched action or the plan's own time, the time the start owed it
//! at being none. Fix round 1, ruling 1: a reading alone wakes it no more than a sleeping instance;
//! one none of whose tasks can be selected without a fresh reading sleeps until a task with a real
//! time comes due. Restored after `stop_emulator` with its emulator in fact running and no wake
//! come, the instance gets the ordinary check's action with no startup package first
//! ([`IdlePlanner::check_with_due_task`]), its readings left out of that judgement and of the
//! check on the action's key (fix round 2, ruling 4; [`IdlePlanner::readings_apart`]).
//!
//! #503 IDLE-AWAKE (0.12.113; production 0.12.111 on 12-01: an instance asleep after
//! `stop_emulator` had its emulator started by a person through the Runtime, its sleep was not
//! ended, and at its planned wake the startup package ran against the open game as a cold start
//! and failed). An instance asleep after `stop_emulator` whose wake the start does not owe, whose
//! emulator the Runtime knows stopped in this sleep (its own stop done, which returns the endpoint
//! to pending, or a check that found it not running) and which a later check finds running as the
//! Runtime's own registry shows it (on, its endpoint bound: [`IdleView::emulator_on`]), is awake:
//! the check turns it active again ([`IdleStep::Awake`]), queues no wake and no startup package,
//! and counts it in use at that check, so the next action waits for a plan made after it and comes
//! with a wake of its own. Also under a pause: only the planner's state and the record change. A
//! wake the start owes keeps its own branch (ASLEEP-3 above); so does an instance a start restored
//! whose emulator no check has found stopped since (one started outside the Runtime while it was
//! down shows running to the start), and an instance asleep after `close_app` is as before.
//!
//! EMU-HANG H2 (0.12.139; the coordinator's rulings of 12-06: an idle stop of a hung emulator
//! failed, the instance was used again, and the stop was sent again, round after round).
//! A `stop_emulator` the host reports not performed ([`IdlePlanner::finished_at`]; relief's stop
//! among them) holds every idle action of the instance back, and relief's stop of it, for a hold
//! counted from that failure: [`unanswered_hold_ms`] of `stop_emulator` under the idle keys in
//! effect, its streak the instance's idle stops that failed in a row before it (with a lead of 5
//! minutes or less: 10, 20, 40, 80, then 120 minutes); strictly after the hold's end the check
//! takes the action as before. The instance stays usable meanwhile (its failed phase ends with
//! work on it as before); only no Stop is sent. A stop done ends the streak, and a Runtime start
//! forgets it. The first check the hold holds back makes its one record due
//! ([`IdlePlanner::take_failed_stop_hold`]), once per failure.
//!
//! Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20; production: a device
//! set to `return_home` never rested, and with every way of not resting answered by the same
//! nothing, two rounds of reading were needed to find why). Every way an active instance's check
//! decides no step now says which it is ([`IdleHold`]; `decide`, `settled` and `take_rest` answer
//! the word beside the step they answered before, which is unchanged). On an instance whose idle
//! action in effect rests it (`return_home`, or `auto` that can only rest:
//! [`IdleView::auto_cap`]), each idle stretch is watched (`RestWatch`): from the first check that
//! finds the instance free, once it has been free for `idle.return_home_min_gap_ms` and a check
//! decides no rest, one record is due naming the word ([`IdlePlanner::take_rest_withheld`]), and
//! one more each time the word changes; a rest or an action decided ends the stretch for the watch
//! (a rest given up on its key opens it again), and so does work, which ends the planner's idle
//! stretch. A device group of several is watched once, by the member the host names
//! ([`IdleView::rest_told_by_other`]). Only the record is new.
//!
//! Workflow #526 rest quiet (0.12.189, the coordinator's ruling of 12-26): two ways of not resting
//! say nothing. A member of a device whose front the Runtime left down ([`MemberRest::Down`]) has
//! nothing to rest. And a task or (fix round 1) a reading due while work of the device is selected
//! ([`IdleView::work_selected`]) is about to end the stretch: `task_due` or `reading_due` is said of
//! it only once the instance has stayed free so for the rest's threshold
//! (`RestWatch::selected_since_unix_ms`), which a selection never dispatched does. Fix round 1 (the
//! review's M1): one its admission refuses each time too, although a refused dispatch leaves the
//! plan not counting it (`run_uncounted`) until the next evaluation, which selects it again: only a
//! plan that counts every run with nothing selected, or the stretch's end, starts the time anew. Fix
//! round 2: while that time runs and once the due word was said, `run_uncounted` and `plan_outdated`
//! are not said (`RestWatch::due_said`): such a selection would otherwise add two records at every
//! evaluation, the two words in turn. The steps are those of before.
//!
//! Workflow #526 standby (`actingd-config` revision 68; `contracts/runtime-config.md`, "The standby
//! package"): an instance may name a package its rests run in place of the return-home package, and
//! is then left on that package's last screen ([`IdlePlanner::designate`], told at each check with
//! how often the device was acted on since the start). A rest names what it runs
//! ([`IdlePlanner::resting_on`]); the conditions, the threshold and the one rest per stretch are the
//! rest's own. Four things differ, all only while a standby package is named. **Nothing runs again
//! for a look**: an observation, a monitor's probe or the emulator watch's read ends a stretch, as
//! any work does, but does not count as an act on the device, and an instance whose device was not
//! acted on since its standby package left it there counts as rested ([`rests_already`]). **An act
//! the check missed ends the stretch**: a count that moved while the instance was rested is work
//! between two checks. **Another package, or none, named is rested on at the next check**, within
//! the stretch too. **A standby package that did not complete, or that may not be one, is set
//! aside** ([`IdlePlanner::standby_failed`]): the stretch goes on and its next rest is at home, and
//! so are all until the hold has passed ([`doubling_hold_ms`], from 10 minutes), when it is tried
//! again; its completion, another designation or a start ends the row of failures.
//!
//! Workflow #526 rest here (`actingd-config` revision 70; `contracts/device-group.md`, "The member the
//! device rests on"): a device of several may be told to rest on one of its members
//! ([`RestHere`], read of that member at each of its checks). While another member is in front, that
//! member's check decides whether the device is moved to it now ([`IdlePlanner::rest_here`],
//! [`IdleStep::RestHere`]), before its ordinary check, which it takes the place of when it does: the
//! device has been in no one's use for the member's `idle.return_home_min_gap_ms`, and the device's
//! next work is at least its `idle.min_gap_ms` away, or none is planned. Neither gap met, nothing
//! changes: the member in front rests as it did. What counts as use is work: a claim held or queued
//! that is not a rest of this module's own, and any act on the device ([`RestHere::worked`]); a look
//! is none, but nothing is decided while one holds the device. The member's own `idle.action` is not
//! asked, nor the front member's. Moved, the member is in front and its next check rests it by its own
//! action. A move that failed is set aside as a standby package is ([`IdlePlanner::here_failed`],
//! [`doubling_hold_ms`]), one given up or left alone on its key starts the device's quiet time anew
//! ([`IdlePlanner::here_left`]). Fix round 1: one that met a dark or locked screen on its key is set
//! aside by the same holds, and said once until work holds the device
//! ([`IdlePlanner::here_unready`]). Fix round 3: in one idle stretch, from work on the device to the
//! next ([`RestHere::used`], which the connection's upkeep does not count in), at most
//! [`MOVES_FAILED_PER_STRETCH`] moves fail; the last of them gives the move up until the device's next
//! work. And a move tried again from a front one before it left down names the member that one had
//! stopped, so that a failure brings it back too. Without the key nothing here holds or decides
//! anything.
//!
//! Workflow #526 standby read (`runtime-client` revision 53; `contracts/runtime-config.md`, "Reading the
//! standby state"): a status that asks for it is answered what this planner holds of an instance's
//! standby ([`IdlePlanner::standby_shown`]). It reads and decides nothing. Two things are kept for it
//! alone: whether a rest at home got there, with how often the device had been acted on by then
//! ([`IdlePlanner::home_reached`]), and the plan the last check read
//! ([`IdlePlanner::note_device_plan`]), so that a status takes no lock of the scheduler's.

use crate::codes::{IdleHold, IdleWakeCause};
use actingcommand_contract::{
    InstanceId, InstanceStandby, StandbyDevice, StandbyMoveSetAside, StandbyPackageSetAside,
    StandbyPlace, StandbyPlan, StandbyRest,
};
use actingcommand_runtime_config::{AutoGaps, IdleAction, IdleConfig};
use std::collections::{BTreeMap, BTreeSet};

/// Workflow #526 rest here, fix round 3 (the coordinator's ruling of 12-27): how many moves of a device
/// to the member it is told to rest on may fail in one idle stretch before it is left where it is until
/// its next work. Each failed one stops and starts the member in front once more
/// (`HostShared::carry_out_rest_back`), so this bounds what a member that never starts sends to a
/// device nobody watches: in a stretch, per failed move, one stop and one start of either member.
pub(crate) const MOVES_FAILED_PER_STRETCH: u32 = 3;

/// What one instance shows to an idle check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct IdleView {
    /// A claim holds the instance's key.
    pub(crate) leased: bool,
    /// A request waits in the instance's queue.
    pub(crate) queued: bool,
    /// Keyless manual, direct, Lab or ladder work holds the instance (its admission guard).
    pub(crate) manual: bool,
    /// A scheduling pause holds the instance or the global gate.
    pub(crate) paused: bool,
    /// The instance's emulator runs, as the Runtime last read it.
    pub(crate) emulator_on: bool,
    /// The instance can be brought back after `close_app` (it has a startup package).
    pub(crate) app_wakeable: bool,
    /// The instance can be brought back after `stop_emulator` (it has a startup package and its
    /// emulator is configured to be started by the Runtime).
    pub(crate) emulator_wakeable: bool,
    /// PAUSE-AUTO (0.12.34, Alice's ruling 117 A): an automatic emulator start may not start the
    /// instance's emulator now (the host's `automatic_start_hold`: its own scheduling pause or,
    /// #480 PG-1, the global pause), so a wake that starts the emulator is not queued and stays
    /// owed ([`IdleStep::WakeHeld`]).
    pub(crate) start_held: bool,
    /// IDLE-3 (#447, register §1.332): the scheduler's latest plan does not count the end of
    /// every run the policy dispatched on the instance: as its evaluation read its inputs a
    /// dispatch of the instance was still open (from its intent to its completion), or one has
    /// been opened since ([`RunsRead::counts_every_run`]). No action and no rest is decided on
    /// such a plan; an owed wake reads it as it reads every plan.
    pub(crate) run_uncounted: bool,
    /// #486 ASLEEP-1 (register §1.497, ruling 6): the ledger sequence of the latest admission of a
    /// scheduled run on the instance that the policy's dispatch journal holds
    /// (`PolicyHost::idle_latest_admission`); none: it holds none. One later than a wake's
    /// answers that wake ([`IdlePlanner::check_with_due_task`]).
    pub(crate) latest_admission: Option<u64>,
    /// Workflow #526 A2: the instance is a handset, which has no emulator (`emulator_on` is false
    /// on it), with whether it may rest now; none: an emulator's instance. Only `return_home` acts
    /// on a handset.
    pub(crate) handset: Option<HandsetRest>,
    /// Workflow #526 A3a: the instance is a member of a device group of several, with whether the
    /// device's rest is its own to take now; none: an instance alone on its device.
    pub(crate) member: Option<MemberRest>,
    /// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): what the host read
    /// as holding the instance when `paused` holds it (a scheduling pause, a player's hold, a
    /// person's wait, a fence or a blackout), else when `member` withholds the device's rest from
    /// it (no member known in front, another member in front, a member held by a player or
    /// fenced): the word a withheld rest's record names. None: nothing more is known (relief's
    /// view, a test's), read as [`IdleHold::Paused`] and [`IdleHold::OtherInFront`]. It decides
    /// nothing.
    pub(crate) held_by: Option<IdleHold>,
    /// Workflow #526 rest withheld: the instance is a member of a device group of several whose
    /// withheld rest another member records (one record per device): its own check makes none
    /// due. It decides nothing.
    pub(crate) rest_told_by_other: bool,
    /// Workflow #526 rest quiet (0.12.189): the evaluation the plan comes from selected a task or a
    /// reading of the instance, or of a member of its device whose plan its rest reads: its
    /// dispatch takes the device next. It decides nothing.
    pub(crate) work_selected: bool,
}

/// Workflow #526 A3a (`contracts/device-group.md`, "Device-level actions", row 3): whether the
/// device's rest is a member's own to take now, as the host reads it from memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemberRest {
    /// The member the host holds in front of its device, while no member of the device is fenced
    /// or held by a player: it rests by its own action, on its device's plan ([`device_plan`]).
    InFront,
    /// Any other member, or every member while none is known in front or a member of the device is
    /// fenced or held by a player: no step, and its stretch is kept as it is.
    Withheld,
    /// Workflow #526 rest quiet (0.12.189): every member while the Runtime left the device's front
    /// down (it stopped the application in front, or a switch failed after its stops): no step as
    /// for `Withheld`, and nothing to say, since there is nothing to rest.
    Down,
}

/// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): what the
/// host reads, at a check of the member a device of several is told to rest on, for the move of the
/// device to it ([`IdlePlanner::rest_here`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RestHere {
    /// The member's `idle.return_home_min_gap_ms` in effect: how long the device has been in no one's
    /// use before it is moved.
    pub(crate) return_home_min_gap_ms: u64,
    /// The member's `idle.min_gap_ms` in effect: the least time to the device's next work.
    pub(crate) min_gap_ms: u64,
    pub(crate) front: HereFront,
    /// How often the device was acted on since the start, the idle check's own rests left out.
    pub(crate) worked: u64,
    /// Fix round 3: how often by work or a hand on it alone: the upkeep of its connection, and what a
    /// move itself stopped, left out too. It tells one idle stretch from the next.
    pub(crate) used: u64,
    /// A lease held on the device is a rest's, or a move's, of one of its members.
    pub(crate) resting: bool,
}

/// Workflow #526 rest here: what is in front of a device told to rest on a member, as that member's
/// check finds it, and so whether the device may be moved to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HereFront {
    /// The member itself.
    Own,
    /// Another member, whom nothing holds: the device may be moved.
    Other,
    /// The Runtime left the front down: only a move of its own that failed is tried again from there.
    Down,
    /// The device is left as it is: nothing is known in front, the member in front is paused or in a
    /// blackout, a member is held by a player or fenced, nothing could be dispatched on the member
    /// itself, or (fix round 1) it waits for its client's update or for a maintenance to end.
    Held,
}

/// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): whether a handset may
/// rest now, as the host reads it from memory: it is bound, no device-link or device-state hold
/// holds it, its stored self-check passes, no fence holds it, and an Android handset not taken as
/// awake by convention has its latest screen reading awake and fresh. Nothing reaches the handset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HandsetRest {
    /// It may rest.
    Ready,
    /// It may not: a rest decided now gives the idle stretch up instead.
    Unready,
}

impl IdleView {
    const fn in_use(&self) -> bool {
        self.leased || self.queued || self.manual
    }

    /// What stands for a running emulator in the conditions of an action ([`settled`]): the
    /// instance's emulator runs, or (Workflow #526 A2) it is a handset, which has none; whether a
    /// handset may rest is asked where its rest is decided ([`decide`]).
    const fn runs(&self) -> bool {
        self.emulator_on || self.handset.is_some()
    }

    /// What the instance lacks to be brought back after `action`; none when it can be (and for
    /// `none`, which never acts). IDLE-2: `auto` lacks only a startup package; without its
    /// configured emulator start its tier stops at `close_app` instead ([`Self::auto_cap`]).
    /// Workflow #526 A1: `return_home` lacks nothing, since a rest needs no way back.
    const fn missing(&self, action: IdleAction) -> Option<IdleRequirement> {
        let wakeable = match action {
            IdleAction::None | IdleAction::ReturnHome(_) => return None,
            IdleAction::CloseApp | IdleAction::Auto(_) => self.app_wakeable,
            IdleAction::StopEmulator => self.emulator_wakeable,
        };
        if wakeable {
            None
        } else if !self.app_wakeable {
            Some(IdleRequirement::StartupPackage)
        } else {
            Some(IdleRequirement::EmulatorStart)
        }
    }

    /// IDLE-2: the highest tier `auto` takes on the instance: `stop_emulator` when it can be
    /// brought back after it (a startup package and its configured emulator start), `close_app`
    /// when it can after that one (a startup package), a rest otherwise (a rest needs no way
    /// back).
    pub(crate) const fn auto_cap(&self) -> Tier {
        if self.emulator_wakeable {
            Tier::StopEmulator
        } else if self.app_wakeable {
            Tier::CloseApp
        } else {
            Tier::Rest
        }
    }

    /// IDLE-2: whether `auto` still allows the tier `taken` (`close_app` or `stop_emulator`) on
    /// the instance: it is not above [`Self::auto_cap`].
    const fn auto_allows(&self, taken: IdleAction) -> bool {
        let tier = match taken {
            IdleAction::CloseApp => Tier::CloseApp,
            IdleAction::StopEmulator => Tier::StopEmulator,
            IdleAction::None | IdleAction::Auto(_) | IdleAction::ReturnHome(_) => return false,
        };
        tier as u8 <= self.auto_cap() as u8
    }

    /// #503 MEM-R (register §1.561): whether the idle action `action` in effect may stop the
    /// instance's emulator, by the planner's own rules: `stop_emulator` when the instance can be
    /// brought back after it ([`Self::missing`]), `auto` when it allows that tier
    /// ([`Self::auto_allows`]); never `none` or `close_app`, nor (Workflow #526 A1) `return_home`.
    pub(crate) const fn may_stop_emulator(&self, action: IdleAction) -> bool {
        match action {
            IdleAction::StopEmulator => self.missing(action).is_none(),
            IdleAction::Auto(_) => self.auto_allows(IdleAction::StopEmulator),
            IdleAction::None | IdleAction::CloseApp | IdleAction::ReturnHome(_) => false,
        }
    }

    /// Relief's last resort (0.12.195, the owner's ruling of 12-27): whether the idle action `action`
    /// in effect keeps the instance's emulator always on ([`keeps_always_on`]) while the instance
    /// could be brought back after a stop of it, as after `stop_emulator`: relief may stop it once
    /// no emulator [`Self::may_stop_emulator`] names is left to stop. Never both on one instance.
    pub(crate) const fn may_stop_always_on(&self, action: IdleAction) -> bool {
        keeps_always_on(action) && self.emulator_wakeable
    }
}

/// Relief's last resort: whether no check under the idle action `action` ever stops the instance's
/// emulator: `none`, `return_home` and (fix round 1, the coordinator's ruling) `close_app`, which
/// closes the application and leaves the emulator on. `auto` is none of them, whatever its tier.
const fn keeps_always_on(action: IdleAction) -> bool {
    matches!(
        action,
        IdleAction::None | IdleAction::CloseApp | IdleAction::ReturnHome(_)
    )
}

/// IDLE-2: the tiers of `auto`, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Tier {
    /// The game's declared return-home package runs once; the instance stays open.
    Rest,
    /// `close_app`.
    CloseApp,
    /// `stop_emulator`.
    StopEmulator,
}

/// IDLE-2: the tier `auto` takes for the gap `gap_ms` to the instance's next work (none: no work
/// planned) with its thresholds `gaps` and `min_gap_ms` (the `close_app` tier's), no higher than
/// `cap`; none below `gaps.return_home_min_gap_ms`. Each threshold belongs to its own tier: a gap
/// of exactly a threshold takes the tier that starts there.
pub(crate) fn auto_tier(
    gaps: AutoGaps,
    min_gap_ms: u64,
    gap_ms: Option<u64>,
    cap: Tier,
) -> Option<Tier> {
    let wanted = match gap_ms {
        Some(gap) if gap < gaps.return_home_min_gap_ms => return None,
        Some(gap) if gap < min_gap_ms => Tier::Rest,
        Some(gap) if gap < gaps.stop_emulator_min_gap_ms => Tier::CloseApp,
        _ => Tier::StopEmulator,
    };
    Some(wanted.min(cap))
}

/// What an instance lacks for its idle action to work: the wake needs it to bring the instance
/// back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdleRequirement {
    /// Its startup package (both actions' wake runs it).
    StartupPackage,
    /// Its configured emulator start (the wake after `stop_emulator` starts the emulator).
    EmulatorStart,
}

impl IdleRequirement {
    /// The member of the instance's `instances[]` entry that configures it.
    pub(crate) const fn member(self) -> &'static str {
        match self {
            Self::StartupPackage => "startup_package",
            Self::EmulatorStart => actingcommand_runtime_config::START_EMULATOR,
        }
    }
}

/// The scheduler's plan for one instance, from its latest evaluated policy cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IdlePlan {
    /// When the evaluation ran.
    pub(crate) evaluated_at_unix_ms: u64,
    /// A task of the instance is due: selected, or due and waiting. The fact-refresh reading is
    /// no task here (`reading_due_unix_ms`); a task that waits for it is. IDLE-WG (0.12.27): only
    /// a task that could be dispatched now is due: none while a blackout covers the instance or
    /// its activity window is closed (`schedule_explanation::idle_held_back`), even when a hold of
    /// the instance (a pause, a claim on its key) is what its decision names; such a task wakes at
    /// the time those gates let it through (`next_wake_unix_ms`). #484 IDLE-W2 (0.12.75): nor one
    /// such a hold defers while a later gate of the order would hold it back (a spent budget, a
    /// backoff, the activity interval among them); it wakes at that gate's release.
    pub(crate) due_now: bool,
    /// The earliest wake of the instance's tasks in the evaluation; none: no task of the instance
    /// wakes.
    pub(crate) next_wake_unix_ms: Option<u64>,
    /// IDLE-1P (#405): when the instance's fact-refresh reading is due: the evaluation's time when
    /// it is due now, otherwise its wake; none when no reading is planned. It keeps an active
    /// instance from its action as a task does, but it never wakes an idle instance nor sets its
    /// wake: a reading alone is no reason for a cold start.
    pub(crate) reading_due_unix_ms: Option<u64>,
}

impl IdlePlan {
    /// The instance's next due task in this plan: the evaluation's time when a task is due,
    /// otherwise its next wake.
    pub(crate) const fn next_due_unix_ms(&self) -> Option<u64> {
        if self.due_now {
            Some(self.evaluated_at_unix_ms)
        } else {
            self.next_wake_unix_ms
        }
    }

    /// What keeps an active instance from its action: its next due task or reading, the
    /// earlier.
    fn next_work_unix_ms(&self) -> Option<u64> {
        match (self.next_due_unix_ms(), self.reading_due_unix_ms) {
            (Some(task), Some(reading)) => Some(task.min(reading)),
            (due, None) | (None, due) => due,
        }
    }

    /// #486 ASLEEP-3 fix round 2 (register §1.512, ruling 4): this plan with its fact-refresh
    /// reading left out, its tasks alone, as the ordinary check of an instance the start restored
    /// closed reads it.
    pub(crate) const fn without_reading(self) -> Self {
        Self {
            reading_due_unix_ms: None,
            ..self
        }
    }

    /// Whether a task or a reading is due in this plan: a task due now, or a reading due at the
    /// evaluation's time.
    fn work_due(&self) -> bool {
        self.due_now
            || self
                .reading_due_unix_ms
                .is_some_and(|at| at <= self.evaluated_at_unix_ms)
    }

    /// Workflow #526 A3a: this plan and `other`, another member's of the same device, read as one
    /// ([`device_plan`]): the earlier evaluation, a task due when either's is, the earlier next wake
    /// and the earlier reading, a reading due at its own evaluation staying due at the earlier one.
    fn joined(self, other: Self) -> Self {
        let evaluated_at_unix_ms = self.evaluated_at_unix_ms.min(other.evaluated_at_unix_ms);
        let reading = |plan: Self| {
            plan.reading_due_unix_ms.map(|at| {
                if at <= plan.evaluated_at_unix_ms {
                    evaluated_at_unix_ms
                } else {
                    at
                }
            })
        };
        Self {
            evaluated_at_unix_ms,
            due_now: self.due_now || other.due_now,
            next_wake_unix_ms: earlier(self.next_wake_unix_ms, other.next_wake_unix_ms),
            reading_due_unix_ms: earlier(reading(self), reading(other)),
        }
    }
}

/// Workflow #526 A3a: the earlier of two times, either of which may be none.
fn earlier(one: Option<u64>, other: Option<u64>) -> Option<u64> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (at, None) | (None, at) => at,
    }
}

/// Workflow #526 A3a (`contracts/device-group.md`, "Device-level actions", row 3): the plans of
/// the members of one device read as one, each member's `(plan, run_uncounted)` as the idle check
/// reads them of one instance ([`IdlePlan`], [`IdleView::run_uncounted`]), so that the device rests
/// only when no member has work: no plan when any member has none yet (nothing is known of its
/// work); otherwise the earliest evaluation, a task due when any member's is, the earliest next
/// wake (the rest's next due time) and the earliest reading ([`IdlePlan::joined`]); and uncounted
/// when any member's plan does not count the end of its last run. One member's plan and flag come
/// back as they are, so an instance alone on its device reads as before.
pub(crate) fn device_plan(members: &[(Option<IdlePlan>, bool)]) -> (Option<IdlePlan>, bool) {
    let run_uncounted = members.iter().any(|(_, uncounted)| *uncounted);
    let mut joined: Option<IdlePlan> = None;
    for (plan, _) in members {
        let Some(plan) = *plan else {
            return (None, run_uncounted);
        };
        joined = Some(joined.map_or(plan, |so_far| so_far.joined(plan)));
    }
    (joined, run_uncounted)
}

/// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): of the members of a
/// device of several whose plans its rest read as one (`members`: each member's alias, plan and
/// whether that plan fails to count its last run, as [`device_plan`] read them), the member whose
/// plan gave `hold`, the word that held the device's rest: the first with no plan for `no_plan`,
/// the first uncounted for `run_uncounted`, the one evaluated earliest for `plan_outdated` (the
/// device's evaluation is the earliest), the first with a task due for `task_due`, the first with a
/// reading due at its own evaluation for `reading_due`, and the one whose next task or reading is
/// the earliest for `next_work_close`; none for every other word, which no plan gives.
pub(crate) fn plan_holder<'a>(
    members: &[(&'a str, Option<IdlePlan>, bool)],
    hold: IdleHold,
) -> Option<&'a str> {
    // The first member whose plan and flag `holds` answers for.
    let first = |holds: fn(Option<IdlePlan>, bool) -> bool| {
        members
            .iter()
            .find(|&&(_, plan, uncounted)| holds(plan, uncounted))
            .map(|&(alias, _, _)| alias)
    };
    // The member whose plan gives the least time `by`, the first of equals.
    let least = |by: fn(IdlePlan) -> Option<u64>| {
        members
            .iter()
            .filter_map(|&(alias, plan, _)| plan.and_then(by).map(|at| (at, alias)))
            .min_by_key(|&(at, _)| at)
            .map(|(_, alias)| alias)
    };
    match hold {
        IdleHold::NoPlan => first(|plan, _| plan.is_none()),
        IdleHold::RunUncounted => first(|_, uncounted| uncounted),
        IdleHold::PlanOutdated => least(|plan| Some(plan.evaluated_at_unix_ms)),
        IdleHold::TaskDue => first(|plan, _| plan.is_some_and(|plan| plan.due_now)),
        IdleHold::ReadingDue => first(|plan, _| {
            plan.is_some_and(|plan| {
                plan.reading_due_unix_ms
                    .is_some_and(|at| at <= plan.evaluated_at_unix_ms)
            })
        }),
        IdleHold::NextWorkClose => least(|plan| plan.next_work_unix_ms()),
        IdleHold::Paused
        | IdleHold::PlayerHeld
        | IdleHold::PersonWait
        | IdleHold::Fenced
        | IdleHold::Blackout
        | IdleHold::EmulatorOff
        | IdleHold::FrontUnknown
        | IdleHold::OtherInFront
        | IdleHold::DeviceCannotRest
        | IdleHold::HandsetUnready
        | IdleHold::FailedStopHold
        | IdleHold::AbandonedOnKey
        | IdleHold::OutsideInFront => None,
    }
}

/// IDLE-3 (#447, register §1.332): what an evaluation read of the runs the policy dispatched on
/// one instance, kept with its plan: whether one of them was still open as it read its inputs
/// (from its intent to its completion, whose record is what the next task of a chain reads: its
/// predecessor's terminal state and outcome), and the ledger position it read them at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunsRead {
    pub(crate) open: bool,
    pub(crate) through: u64,
}

impl RunsRead {
    /// Whether the plan counts the end of every run the policy dispatched on the instance, with
    /// `latest_intent` the ledger sequence of the latest intent of a dispatch of the instance the
    /// policy holds now (none: it holds none): no dispatch was open as the evaluation read its
    /// inputs, and none has been opened since (an intent after its read position).
    pub(crate) fn counts_every_run(self, latest_intent: Option<u64>) -> bool {
        !self.open && latest_intent.is_none_or(|intent| intent <= self.through)
    }
}

/// IDLE-3 (#447, register §1.332): whether an action or a rest asked for still stands on its
/// claim's key, by the scheduler's latest plan read there (`plan`) and whether that plan counts
/// the end of every run the policy dispatched on the instance (`run_uncounted`, as
/// [`IdleView::run_uncounted`]). It does not when the plan does not count them, shows a task or a
/// reading due, or its next work closer to `now_unix_ms` than `min_gap_ms`, the gap the step is
/// taken from ([`action_min_gap_ms`]; a rest's `idle.return_home_min_gap_ms`): the host then leaves
/// the instance alone, as for a pause that came meanwhile ([`IdlePlanner::abandoned`]). No plan (no
/// evaluated cycle since the start, which decides no step) leaves the step as it was decided.
pub(crate) fn stands_on_key(
    plan: Option<IdlePlan>,
    run_uncounted: bool,
    min_gap_ms: u64,
    now_unix_ms: u64,
) -> bool {
    let Some(plan) = plan else {
        return true;
    };
    !run_uncounted
        && !plan.work_due()
        && plan
            .next_work_unix_ms()
            .is_none_or(|due| due.saturating_sub(now_unix_ms) >= min_gap_ms)
}

/// IDLE-3 (#447): the gap from which `action` (`close_app` or `stop_emulator`), asked for under
/// `config`, is taken: under `auto` its tier's threshold (`close_app` from `idle.min_gap_ms`,
/// `stop_emulator` from `idle.stop_emulator_min_gap_ms`), otherwise `idle.min_gap_ms`.
pub(crate) fn action_min_gap_ms(config: &IdleConfig, action: IdleAction) -> u64 {
    match (config.action, action) {
        (IdleAction::Auto(gaps), IdleAction::StopEmulator) => gaps.stop_emulator_min_gap_ms,
        _ => config.min_gap_ms,
    }
}

/// IDLE-1P (#405): an instance the idle action closed, or is closing, as the Runtime keeps it
/// across a start (`host.idle_state`): the action taken and the wake in effect (none: no task
/// wakes, or the first plan after a start gives it). #405 O-2 (0.12.25): `woken`, the instance was
/// woken and its startup package has not run yet; its wake is then the time it was woken. Relief's
/// last resort (0.12.195): `always_on`, relief stopped its emulator though the idle action in effect
/// keeps it on ([`IdlePlanner::relieve_always_on`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeptIdle {
    pub(crate) action: IdleAction,
    pub(crate) wake_at_unix_ms: Option<u64>,
    pub(crate) woken: bool,
    pub(crate) always_on: bool,
}

/// What the Runtime keeps across a start (`host.idle_state`): the instances the idle action
/// closed or is closing ([`IdlePlanner::closed`]) and, W2-B (0.12.26), the instances whose startup
/// package waits queued behind a scheduling pause, by alias.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct KeptState {
    pub(crate) closed: BTreeMap<String, KeptIdle>,
    pub(crate) startup_queued: BTreeSet<String>,
}

/// IDLE-2: the `idle_action` of a rest's records: the tier. Workflow #526 A1: the same word under
/// `idle.action` `return_home`, whose rests are recorded as `auto`'s.
pub(crate) const REST_IDLE_ACTION: &str = "return_home";
/// IDLE-2: the `member` of the one `instance_idle_action_unsupported` of a rest whose game declares
/// no return-home package for the instance's server: the standard pack's `bundle.json` member
/// whose entry (`uses` holding `return_home`) it lacks.
pub(crate) const REST_DECLARATION_MEMBER: &str = "maintenance";

/// What a wake queues, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WakeWork {
    /// The instance's configured emulator start (the autostart claim).
    EmulatorStart,
    /// The instance's startup package.
    StartupPackage,
}

const STOP_EMULATOR_WAKE: &[WakeWork] = &[WakeWork::EmulatorStart, WakeWork::StartupPackage];
const CLOSE_APP_WAKE: &[WakeWork] = &[WakeWork::StartupPackage];

/// What a wake after `action` queues, in order. IDLE-2: `auto` is no tier an instance is idle
/// after, so it queues nothing; nor (Workflow #526 A1) is `return_home`.
pub(crate) const fn wake_work(action: IdleAction) -> &'static [WakeWork] {
    match action {
        IdleAction::StopEmulator => STOP_EMULATOR_WAKE,
        IdleAction::CloseApp => CLOSE_APP_WAKE,
        IdleAction::None | IdleAction::Auto(_) | IdleAction::ReturnHome(_) => &[],
    }
}

/// Since 0.12.201 (Workflow #513, an application between an emulator and a phone): [`wake_work`] on the
/// instance that shows `view`. One put to sleep by `stop_emulator` that is on a phone since has no emulator
/// to start, and the one it left is no one's of this instance: its startup package alone brings it back,
/// as after `close_app`.
const fn wake_work_on(action: IdleAction, view: IdleView) -> &'static [WakeWork] {
    match action {
        IdleAction::StopEmulator if view.handset.is_some() => CLOSE_APP_WAKE,
        _ => wake_work(action),
    }
}

/// One step the host takes for an instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdleStep {
    /// Run `action` now. The plan's next due time (none: no task wakes) and the planned wake.
    Act {
        action: IdleAction,
        next_due_unix_ms: Option<u64>,
        wake_at_unix_ms: Option<u64>,
    },
    /// Bring the instance back now after `action`: queue `work` in order.
    Wake {
        action: IdleAction,
        work: &'static [WakeWork],
    },
    /// PAUSE-AUTO (0.12.34): the wake is due, but its work starts the emulator (the wake after
    /// `stop_emulator`) and an automatic start may not start it now ([`IdleView::start_held`]):
    /// nothing is queued, the instance stays idle owing its wake, and the host records the skip
    /// once per hold revision. The next check that finds the start no longer held queues the wake.
    WakeHeld,
    /// Report once that `action`, the action in effect, cannot work on the instance: it lacks
    /// `missing`. The instance never acts while it does (IDLE-2: under `auto` it may still rest).
    Unsupported {
        action: IdleAction,
        missing: IdleRequirement,
    },
    /// IDLE-2: rest the instance at home now (`auto`'s first tier): the game's declared
    /// return-home package runs once, its run bounded by `within_ms` (the tier's threshold
    /// `idle.return_home_min_gap_ms`, so it ends before the next task is due). The plan's next
    /// due time (none: no task wakes). No wake follows.
    Rest {
        next_due_unix_ms: Option<u64>,
        within_ms: u64,
    },
    /// #503 IDLE-AWAKE: the instance slept after `action` (`stop_emulator`), its wake not owed to
    /// the start, and its emulator, known stopped in that sleep, runs again as the Runtime's
    /// registry shows it: it is active again and owes no wake; nothing is queued.
    /// `wake_at_unix_ms`, the wake it no longer owes (none: none was planned). The host records it
    /// once (`instance_idle_action`, `idle_wake_cause` `emulator_running`).
    Awake {
        action: IdleAction,
        wake_at_unix_ms: Option<u64>,
    },
    /// Workflow #526 rest here: move the device of several to this member, which it is told to rest
    /// on: stop the member in front, run this one's startup package and note it in front, all on this
    /// one's claim. `from`, what the check found in front ([`HereFront::Other`] or
    /// [`HereFront::Down`]), which must still hold on the key; the device's next due time (none: no
    /// task wakes); `min_gap_ms`, the gap the latest plan is held to again on the key; since when the
    /// device has been in no one's use, and (fix round 1) how often it had been acted on by then
    /// ([`RestHere::worked`]), both held to again there; fix round 3: from a front left down, the
    /// member a move before this one had stopped, which is not back (`stopped`). No wake follows.
    RestHere {
        from: HereFront,
        next_due_unix_ms: Option<u64>,
        min_gap_ms: u64,
        since_unix_ms: u64,
        worked: u64,
        stopped: Option<InstanceId>,
    },
}

/// How the action the planner asked for ended, as the host reports it
/// ([`IdlePlanner::finished`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdleEnd {
    /// The action was done: the instance owes its wake.
    Done,
    /// The action was not performed: it failed before its stop was sent, or it is a failed
    /// `stop_emulator`, which the host reports so (the emulator watch starts a stopped emulator
    /// again). The instance is left as it is, with no wake.
    NotPerformed,
    /// The action failed once its stop was sent (`close_app`'s stop request): what it left on the
    /// instance is not known, so the instance owes its wake as after one done.
    Indeterminate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The instance is in use, or may become idle.
    Active,
    /// The action was asked for; its end is not reported yet.
    Acting {
        action: IdleAction,
        wake_at_unix_ms: Option<u64>,
    },
    /// The action was done, or sent with its result unknown: the instance owes its wake,
    /// `wake_at_unix_ms` (the wake planned at the action, or an earlier one a later plan gave).
    /// The wake is its only exit.
    Idle {
        action: IdleAction,
        wake_at_unix_ms: Option<u64>,
    },
    /// #405 O-2: the wake after `action` was queued at `woken_at_unix_ms` and its claims still
    /// hold the instance: closed and woken until its startup package has run and the instance is
    /// free. Never acted on, never woken again meanwhile. #484 IDLE-W2: `cause`, why it was woken.
    Woken {
        action: IdleAction,
        woken_at_unix_ms: u64,
        cause: IdleWakeCause,
    },
    /// The action was not performed: the instance is left as it is until work holds it again.
    Failed,
    /// IDLE-2: a rest was asked for; its end is not reported yet.
    Resting,
    /// IDLE-2: the instance rested in this idle stretch (whatever the rest's end): it owes no
    /// wake and rests no more until work holds it; a later plan may take a higher tier.
    Rested,
    /// Workflow #526 rest here: its device was asked to be moved to it; the end is not reported yet.
    Fronting,
}

#[derive(Debug, Clone)]
struct InstanceIdle {
    phase: Phase,
    /// The last check that found the instance in use: an action waits for a plan made after it
    /// (the sampled rule, for work the policy does not dispatch; IDLE-3: the policy's own runs
    /// count through [`IdleView::run_uncounted`]).
    in_use_at_unix_ms: Option<u64>,
    /// The action in effect last reported as unable to work on the instance: it is reported
    /// once, and again only for another action.
    unsupported: Option<IdleAction>,
    /// #484 IDLE-W2: an idle instance owes its wake to the start that restored it (restored
    /// woken, or with no usable record), until the wake is queued (#486 ASLEEP-3: or the ordinary
    /// check takes its action, `act_on_restored`).
    owed_at_start: bool,
    /// #486 ASLEEP-1 (ruling 6): the wake that started the instance's emulator, while no scheduled
    /// run admitted on the instance since answered it.
    unanswered: Option<UnansweredWake>,
    /// #486 ASLEEP-3 fix round 2 (ruling 4): the action asked for is the ordinary check's on an
    /// instance the start restored closed, judged with its readings left out
    /// ([`IdlePlanner::readings_apart`]); until its end is reported.
    readings_apart: bool,
    /// #503 IDLE-AWAKE: in its present sleep after `stop_emulator`, the Runtime knows the
    /// instance's emulator was stopped: its own stop ended done ([`IdlePlanner::finished`]), or a
    /// check found the emulator not running. Each way into a sleep sets it anew; a start that
    /// restores the instance does not know it.
    stopped_seen: bool,
    /// Relief's last resort (0.12.195): its present sleep is a stop relief took though the idle
    /// action in effect keeps its emulator on ([`IdlePlanner::relieve_always_on`]). Each way into a
    /// sleep sets it anew; a start restores it with the sleep. Read only while it sleeps.
    always_on_stop: bool,
    /// Relief, fix round 1: what the instance was as relief took its stop, until that stop's end is
    /// reported; none while no stop of relief is under way.
    relieved_from: Option<RelievedFrom>,
    /// EMU-HANG H2: the instance's idle stops that failed in a row, while none is done since.
    failed_stops: Option<FailedStops>,
    /// Workflow #526 rest withheld: the watch of the present idle stretch, under an idle action
    /// that rests the instance.
    rest_watch: RestWatch,
    /// Workflow #526 standby: the instance's standby package, and where its last rest left it.
    standby: StandbyWatch,
    /// Workflow #526 rest here: the quiet time of the device told to rest on the instance, and the
    /// hold of its last failed move.
    here: HereWatch,
    /// Workflow #526 standby read: the plan of the instance's device as its last check read it
    /// ([`IdlePlanner::note_device_plan`]). Only [`IdlePlanner::standby_shown`] reads it.
    plan_read: Option<StandbyPlan>,
}

impl InstanceIdle {
    /// An instance in `phase` that no check found in use yet.
    const fn new(phase: Phase, owed_at_start: bool) -> Self {
        Self {
            phase,
            in_use_at_unix_ms: None,
            unsupported: None,
            owed_at_start,
            unanswered: None,
            readings_apart: false,
            stopped_seen: false,
            always_on_stop: false,
            relieved_from: None,
            failed_stops: None,
            rest_watch: RestWatch::new(),
            standby: StandbyWatch::new(),
            here: HereWatch::new(),
            plan_read: None,
        }
    }

    /// Workflow #526 standby read: whether the instance rests at `now_unix_ms`, and on what, as its
    /// phase and its last rest say it. A look ends an idle stretch but moves nothing, so an active
    /// instance still on the screen its standby package left it on (`StandbyWatch::stands`) rests
    /// there. One that got home rests there for as long as the last check found its device acted on
    /// no more often than by then: whoever pressed it, took it over or handed it back since may have
    /// left it elsewhere, though its stretch's rest stays spent. It changes nothing.
    fn rest_shown(&self, now_unix_ms: u64) -> StandbyRest {
        match self.phase {
            Phase::Fronting => StandbyRest::Moving,
            Phase::Resting => StandbyRest::Resting {
                place: place_shown(self.standby.resting_on.as_deref()),
            },
            Phase::Rested => match &self.standby.left_on {
                Some(LeftOn::Home {
                    reached: Some(acts),
                }) if self.standby.acts <= *acts => StandbyRest::Rested {
                    place: place_shown(None),
                },
                Some(LeftOn::Home { reached: Some(_) }) => StandbyRest::NotResting,
                Some(LeftOn::Standby { package_id, .. }) => StandbyRest::Rested {
                    place: place_shown(Some(package_id)),
                },
                Some(LeftOn::Home { reached: None }) | None => StandbyRest::Missed,
            },
            Phase::Active if self.standby.stands(now_unix_ms) => StandbyRest::Rested {
                place: place_shown(self.standby.designated.as_deref()),
            },
            Phase::Active
            | Phase::Acting { .. }
            | Phase::Idle { .. }
            | Phase::Woken { .. }
            | Phase::Failed => StandbyRest::NotResting,
        }
    }

    /// EMU-HANG H2: whether the hold of a failed idle stop holds the instance's idle actions back
    /// at `now_unix_ms` under `config`.
    fn stop_failure_holds(&self, config: &IdleConfig, now_unix_ms: u64) -> bool {
        self.failed_stops
            .is_some_and(|failed| now_unix_ms <= failed.hold_end(config))
    }

    /// Relief, fix round 1: whether the instance, asleep by its phase, may have its emulator on (the
    /// view says whether it runs): after `close_app`, which leaves it on, or after `stop_emulator` when
    /// the Runtime does not know it stopped in this sleep (one a start restored) or the start owes
    /// the wake, whose ordinary check would stop it too (`act_on_restored`). One known stopped and
    /// running again is awake at its next check (`turn_awake`), so it is not taken asleep.
    const fn sleeps_with_emulator_on(&self) -> bool {
        match self.phase {
            Phase::Idle {
                action: IdleAction::CloseApp,
                ..
            } => true,
            Phase::Idle {
                action: IdleAction::StopEmulator,
                ..
            } => self.owed_at_start || !self.stopped_seen,
            _ => false,
        }
    }

    /// Relief, fix round 1: the instance is again what it was before relief took its stop.
    fn back_from_relief(&mut self, from: RelievedFrom) {
        self.phase = from.phase;
        self.owed_at_start = from.owed_at_start;
        self.always_on_stop = from.always_on_stop;
    }
}

/// Relief, fix round 1: what an instance was as relief took the stop of its emulator
/// ([`IdlePlanner::relieve`], [`IdlePlanner::relieve_always_on`]): its phase (active, rested, or asleep
/// with its emulator on, owing its wake) and what the stop replaces of a sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RelievedFrom {
    phase: Phase,
    owed_at_start: bool,
    always_on_stop: bool,
}

/// Workflow #526 standby: what an instance rests on, as its last check was told
/// ([`IdlePlanner::designate`]), and what became of its rests. In memory only: a start knows none.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StandbyWatch {
    /// The standby package in effect; none: the instance rests at home.
    designated: Option<String>,
    /// How often the instance's device was acted on since the start.
    acts: u64,
    /// The standby package the rest under way runs; none: the return-home package, or no rest.
    resting_on: Option<String>,
    /// Where the instance's last rest left it, while that still stands; none before one, after one
    /// that was given up, and once the device was acted on.
    left_on: Option<LeftOn>,
    /// The hold of a standby package that did not complete or may not be one.
    set_aside: Option<SetAside>,
}

/// Workflow #526 standby read: what a rest runs, as a status says it: the standby package
/// `package_id`, else the game's return-home package.
fn place_shown(package_id: Option<&str>) -> StandbyPlace {
    package_id.map_or(StandbyPlace::ReturnHome, |package_id| {
        StandbyPlace::Standby {
            package_id: package_id.to_owned(),
        }
    })
}

/// Workflow #526 standby: where a rest left an instance.
#[derive(Debug, Clone, PartialEq, Eq)]
enum LeftOn {
    /// The return-home package ran, whatever its end, or could not. Workflow #526 standby read:
    /// `reached`, it got the instance home, with how often the device had been acted on by then, its
    /// own run counted; none, it did not. It decides nothing: only a status reads it.
    Home { reached: Option<u64> },
    /// The standby package `package_id` ran to its end, `acts` counting its own run.
    Standby { package_id: String, acts: u64 },
}

/// Workflow #526 standby: a standby package set aside after `failures` rests in a row that did not
/// complete: no rest runs it up to `until_unix_ms`. Workflow #526 rest here: the move of a device to
/// the member it is told to rest on, after `failures` moves in a row that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SetAside {
    failures: u32,
    until_unix_ms: u64,
}

impl SetAside {
    /// One more failure at `now_unix_ms` after `before` in a row: the hold [`doubling_hold_ms`] gives
    /// with no first hold of its own.
    fn again(before: Option<Self>, now_unix_ms: u64) -> Self {
        let before = before.map_or(0, |aside| aside.failures);
        Self {
            failures: before.saturating_add(1),
            until_unix_ms: now_unix_ms.saturating_add(doubling_hold_ms(0, before)),
        }
    }
}

/// Workflow #526 rest here: what the checks of the member a device is told to rest on keep of the
/// device. In memory only: a start knows none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HereWatch {
    /// Since when the device has been in no one's use: the first check that found it so; none before
    /// one and while it is used.
    quiet_since_unix_ms: Option<u64>,
    /// [`RestHere::worked`] at the last check; none before one.
    worked: Option<u64>,
    /// The hold of the last move that failed, while none succeeded since.
    set_aside: Option<SetAside>,
    /// Fix round 1: a move that met a dark or locked screen on its key was said since work last held
    /// the device ([`IdlePlanner::here_unready`]).
    unready_said: bool,
    /// Fix round 3: [`RestHere::used`] at the last check; none before one.
    used: Option<u64>,
    /// Fix round 3: the moves that failed in this idle stretch, at most [`MOVES_FAILED_PER_STRETCH`]:
    /// since work or a hand was last on the device (`used`), or it was moved here.
    failed: u32,
    /// Fix round 3: the member the last failed move had stopped, while no member was seen in front
    /// since.
    stopped: Option<InstanceId>,
}

impl HereWatch {
    /// A device not told to rest here, or just moved here.
    const fn new() -> Self {
        Self {
            quiet_since_unix_ms: None,
            worked: None,
            set_aside: None,
            unready_said: false,
            used: None,
            failed: 0,
            stopped: None,
        }
    }

    /// Workflow #526 standby read: the move of the device while it is held back at `now_unix_ms`, as
    /// [`IdlePlanner::rest_here`] holds it: up to the end of its hold, or, given up, until the
    /// device's next work, with no time; none otherwise.
    fn set_aside_shown(&self, now_unix_ms: u64) -> Option<StandbyMoveSetAside> {
        let aside = self.set_aside?;
        let given_up = self.failed >= MOVES_FAILED_PER_STRETCH;
        (given_up || now_unix_ms <= aside.until_unix_ms).then_some(StandbyMoveSetAside {
            failures: aside.failures,
            until_unix_ms: (!given_up).then_some(aside.until_unix_ms),
        })
    }
}

/// Workflow #526 rest here: what the one record of a move set aside says
/// ([`IdlePlanner::here_failed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HereSetAside {
    /// The moves in a row that failed, this one among them.
    pub(crate) failures: u32,
    /// Fix round 3: how many more may fail in this idle stretch; 0: the move is given up until the
    /// device's next work.
    pub(crate) left: u32,
    /// When it is tried again: a check strictly after it may move the device again; none once it is
    /// given up.
    pub(crate) next_eligible_unix_ms: Option<u64>,
}

/// Workflow #526 standby: what the one record of a standby package set aside says
/// ([`IdlePlanner::standby_failed`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StandbySetAside {
    pub(crate) package_id: String,
    /// The rests of it in a row that did not complete, this one among them.
    pub(crate) failures: u32,
    /// When it is tried again: a check strictly after it rests on it again.
    pub(crate) next_eligible_unix_ms: u64,
}

impl StandbyWatch {
    /// No standby package named and nothing rested.
    const fn new() -> Self {
        Self {
            designated: None,
            acts: 0,
            resting_on: None,
            left_on: None,
            set_aside: None,
        }
    }

    /// The standby package a rest at `now_unix_ms` runs; none: the return-home package.
    fn wanted(&self, now_unix_ms: u64) -> Option<&str> {
        self.designated.as_deref().filter(|_| {
            self.set_aside
                .as_ref()
                .is_none_or(|aside| now_unix_ms > aside.until_unix_ms)
        })
    }

    /// Whether the instance is still where the standby package it rests on now left it: that
    /// package ran to its end and the device was not acted on since.
    fn stands(&self, now_unix_ms: u64) -> bool {
        match &self.left_on {
            Some(LeftOn::Standby { package_id, acts }) => {
                *acts == self.acts && self.wanted(now_unix_ms) == Some(package_id.as_str())
            }
            Some(LeftOn::Home { .. }) | None => false,
        }
    }

    /// Workflow #526 standby read: the standby package in effect while its hold lasts at
    /// `now_unix_ms`, as [`Self::wanted`] reads it; none otherwise.
    fn set_aside_shown(&self, now_unix_ms: u64) -> Option<StandbyPackageSetAside> {
        let aside = self
            .set_aside
            .filter(|aside| now_unix_ms <= aside.until_unix_ms)?;
        Some(StandbyPackageSetAside {
            package_id: self.designated.clone()?,
            failures: aside.failures,
            until_unix_ms: aside.until_unix_ms,
        })
    }
}

/// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): the watch of one
/// instance's present idle stretch while its idle action in effect rests it
/// ([`rest_threshold_ms`]). It decides nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RestWatch {
    /// When the stretch began: the first check that found the instance free since work last held
    /// it (or since the planner first saw it); none before.
    free_since_unix_ms: Option<u64>,
    /// A rest or an action was decided in the stretch: nothing more is said in it.
    decided: bool,
    /// The stretch was given up: a handset that may not rest, at the check that would have rested
    /// it or on the rest's key. What holds the rest for the rest of the stretch.
    forgone: bool,
    /// The stretch's last rest was given up on its claim's key ([`IdlePlanner::abandoned`]).
    abandoned: bool,
    /// Workflow #526 rest quiet: since when work of the device has been selected
    /// ([`IdleView::work_selected`]) in the stretch and not dispatched: the first check that found a
    /// task or a reading due so. A check whose plan counts every run ([`counts_all_work`]) with
    /// nothing selected clears it; one whose plan does not count them says nothing of it, and
    /// leaves it as it is (fix round 1).
    selected_since_unix_ms: Option<u64>,
    /// Workflow #526 rest quiet, fix round 2: a task or a reading due was said in the stretch.
    /// While the time above runs, a plan that does not count every run ([`counts_all_work`]) says
    /// nothing after it. A check that clears that time clears this too, unless the work is still due
    /// there.
    due_said: bool,
    /// The word recorded last in the stretch.
    said: Option<IdleHold>,
    /// The record due for the host ([`IdlePlanner::take_rest_withheld`]).
    due: Option<RestWithheld>,
}

impl RestWatch {
    /// A watch with no stretch begun.
    const fn new() -> Self {
        Self {
            free_since_unix_ms: None,
            decided: false,
            forgone: false,
            abandoned: false,
            selected_since_unix_ms: None,
            due_said: false,
            said: None,
            due: None,
        }
    }
}

/// Workflow #526 rest withheld: what the one record of a withheld rest says
/// ([`IdlePlanner::take_rest_withheld`]): what held the instance, when its idle stretch began, and
/// the next work of the plan the check read (none: no plan, or none planned).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RestWithheld {
    pub(crate) hold: IdleHold,
    pub(crate) since_unix_ms: u64,
    pub(crate) next_occurrence_unix_ms: Option<u64>,
}

/// Workflow #526 rest withheld: the threshold `idle.return_home_min_gap_ms` in effect when the idle
/// action in effect `config.action` rests the instance that shows `view`: `return_home`, or `auto`
/// whose highest tier there is the rest ([`IdleView::auto_cap`], an instance with no startup
/// package); none under every other action, whose stretches are not watched.
pub(crate) fn rest_threshold_ms(config: &IdleConfig, view: IdleView) -> Option<u64> {
    match config.action {
        IdleAction::ReturnHome(threshold_ms) => Some(threshold_ms),
        IdleAction::Auto(gaps) if view.auto_cap() == Tier::Rest => {
            Some(gaps.return_home_min_gap_ms)
        }
        IdleAction::None
        | IdleAction::CloseApp
        | IdleAction::StopEmulator
        | IdleAction::Auto(_) => None,
    }
}

/// Workflow #526 rest withheld: what an active instance's check (`decided`: the step it decided,
/// or the word of what held it, none when there is nothing to say) teaches the watch of its idle
/// stretch at `now_unix_ms`, under `config` with `view` and the plan it read `plan`. The first
/// check that finds the instance free begins the stretch; a rest or an action decided ends it for
/// the watch. A word, once the instance has been free for the threshold
/// ([`rest_threshold_ms`]) and none was decided, makes one record due when it is not the word said
/// last in the stretch, unless another member of the instance's device records the device's
/// ([`IdleView::rest_told_by_other`]). Under an action that does not rest the instance the watch is
/// let go. It changes no step. Workflow #526 rest quiet (0.12.189): a task or a reading due with
/// work of the device selected ([`IdleView::work_selected`]) makes none due before work has been
/// selected so for the threshold (`RestWatch::selected_since_unix_ms`): the dispatch that takes the
/// device ends the stretch first, unless it never comes. Fix round 2: once a task or a reading due
/// was said, and while that time runs, `run_uncounted` and `plan_outdated` make none due
/// (`RestWatch::due_said`): a selection refused each time reads `run_uncounted` until the next
/// evaluation selects it again, and the two words would be recorded in turn for as long as that
/// lasts.
fn watch_rest(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    view: IdleView,
    plan: Option<IdlePlan>,
    now_unix_ms: u64,
    decided: Result<IdleStep, Option<IdleHold>>,
) {
    let Some(threshold_ms) = rest_threshold_ms(config, view) else {
        entry.rest_watch = RestWatch::new();
        return;
    };
    let counted = counts_all_work(entry, view, plan);
    let watch = &mut entry.rest_watch;
    let since_unix_ms = *watch.free_since_unix_ms.get_or_insert(now_unix_ms);
    let already_decided = watch.decided;
    let hold = match decided {
        // A rest decided again after the stretch's last one was given up on its key.
        Ok(IdleStep::Rest { .. } | IdleStep::Act { .. }) => {
            let hold = watch.abandoned.then_some(IdleHold::AbandonedOnKey);
            watch.decided = true;
            watch.abandoned = false;
            hold
        }
        Ok(_) => None,
        Err(hold) => hold,
    };
    // Workflow #526 rest quiet: whether the work due is about to be dispatched, and for how long it
    // has been so.
    let work_due = matches!(hold, Some(IdleHold::TaskDue | IdleHold::ReadingDue));
    let mut about_to_run = false;
    if counted && !view.work_selected {
        watch.selected_since_unix_ms = None;
        watch.due_said &= work_due;
    } else if view.work_selected && work_due {
        let selected_since_unix_ms = *watch.selected_since_unix_ms.get_or_insert(now_unix_ms);
        about_to_run = now_unix_ms.saturating_sub(selected_since_unix_ms) < threshold_ms;
    }
    let Some(hold) = hold else {
        return;
    };
    // Fix round 2: a plan that does not count every run says no more than the work due, said while
    // it is selected and not dispatched.
    let told_by_due = watch.due_said
        && watch.selected_since_unix_ms.is_some()
        && matches!(hold, IdleHold::RunUncounted | IdleHold::PlanOutdated);
    if already_decided
        || view.rest_told_by_other
        || now_unix_ms.saturating_sub(since_unix_ms) < threshold_ms
        || about_to_run
        || told_by_due
        || watch.said == Some(hold)
    {
        return;
    }
    watch.due_said |= work_due;
    watch.said = Some(hold);
    watch.due = Some(RestWithheld {
        hold,
        since_unix_ms,
        next_occurrence_unix_ms: plan.and_then(|plan| plan.next_work_unix_ms()),
    });
}

/// Workflow #526 rest quiet, fix round 1: whether the plan `plan` a check read counts every work of
/// the instance `entry` that shows `view`, by what [`settled`] asks of it: its evaluation counted
/// the end of every run the policy dispatched (not `run_uncounted`) and came no earlier than the
/// last check that found the instance in use (not `plan_outdated`). Only such a plan says that
/// nothing is selected. It decides nothing.
fn counts_all_work(entry: &InstanceIdle, view: IdleView, plan: Option<IdlePlan>) -> bool {
    plan.is_some_and(|plan| {
        !view.run_uncounted
            && entry
                .in_use_at_unix_ms
                .is_none_or(|at| at <= plan.evaluated_at_unix_ms)
    })
}

/// EMU-HANG H2 (the coordinator's rulings of 12-06): the idle stops of an instance that failed in a
/// row (`stop_emulator` reported not performed), until one is done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FailedStops {
    /// How many failed in a row, 1 or more.
    count: u32,
    /// When the latest one failed, as the host reported its end ([`IdlePlanner::finished_at`]).
    failed_at_unix_ms: u64,
    /// The one record of the latest failure's hold.
    warning: StopWarning,
    /// The action the first check the hold held back would have taken (its record's
    /// `idle_action`); none before.
    withheld: Option<&'static str>,
}

impl FailedStops {
    /// When the hold ends under `config`: from the latest failure, [`unanswered_hold_ms`] of
    /// `stop_emulator`, its streak the failures in a row before it.
    fn hold_end(&self, config: &IdleConfig) -> u64 {
        self.failed_at_unix_ms.saturating_add(unanswered_hold_ms(
            config,
            IdleAction::StopEmulator,
            self.count.saturating_sub(1),
        ))
    }
}

/// EMU-HANG H2: what the one record of a failed idle stop's hold says
/// ([`IdlePlanner::take_failed_stop_hold`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FailedStopHold {
    /// The action the check held back (`stop_emulator`, or under `auto` the tier it would have
    /// taken).
    pub(crate) action: &'static str,
    /// The instance's idle stops that failed in a row.
    pub(crate) failures: u32,
    /// When the hold ends: a check strictly after it takes the action again.
    pub(crate) next_eligible_unix_ms: u64,
}

/// #486 ASLEEP-1 (register §1.497, ruling 6; `contracts/runtime-config.md`, "What wakes an idle
/// instance"): what the one warning of a wake that started the instance's emulator says when the
/// idle check would have stopped that emulator again before a scheduled run was admitted on the
/// instance: why the wake came, the task it named (with `task_due`) and when it was queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WithheldStop {
    pub(crate) cause: IdleWakeCause,
    pub(crate) task_id: Option<String>,
    pub(crate) woken_at_unix_ms: u64,
}

/// #486 ASLEEP-3 (register §1.512, ruling 1): the first hold of an unanswered wake, in wake leads of
/// the action it brought the instance back from, when that is more than [`HOLD_FLOOR_MS`].
const HOLD_FIRST_LEADS: u64 = 2;
/// #486 ASLEEP-3 fix round 1 (ruling 2): the least first hold, 10 minutes, whatever the wake lead
/// (a lead of 0 included), so the bound on a loop of closing and waking depends on no setting.
const HOLD_FLOOR_MS: u64 = 600_000;
/// #486 ASLEEP-3 fix round 1 (ruling 2): the longest hold, two hours, whatever the wake lead.
const HOLD_CAP_MS: u64 = 7_200_000;

/// #486 ASLEEP-3 (register §1.512, ruling 1; fix round 1, ruling 2): how long the idle check
/// withholds the action after an unanswered wake back from `action` under `config`, `streak` the
/// consecutive unanswered wakes of the instance before it: the larger of [`HOLD_FIRST_LEADS`] wake
/// leads of `action` in effect and [`HOLD_FLOOR_MS`], doubled for each of them, at most
/// [`HOLD_CAP_MS`] (with a lead of 5 minutes or less: 10, 20, 40, 80, then 120 minutes). No key.
fn unanswered_hold_ms(config: &IdleConfig, action: IdleAction, streak: u32) -> u64 {
    doubling_hold_ms(
        config.wake_lead_ms(action).saturating_mul(HOLD_FIRST_LEADS),
        streak,
    )
}

/// The hold every idle back-off counts by: the larger of `first_ms` and [`HOLD_FLOOR_MS`], doubled
/// for each of the `streak` failures in a row before it, at most [`HOLD_CAP_MS`]. Workflow #526
/// standby: a standby package set aside has no first hold of its own (10, 20, 40, 80, then 120
/// minutes).
fn doubling_hold_ms(first_ms: u64, streak: u32) -> u64 {
    first_ms
        .max(HOLD_FLOOR_MS)
        .saturating_mul(2_u64.saturating_pow(streak))
        .min(HOLD_CAP_MS)
}

/// #486 ASLEEP-1 (ruling 6): where the one warning of an unanswered wake stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopWarning {
    /// No check would have stopped the emulator yet.
    Unsaid,
    /// A check withheld the stop; the host records the warning ([`IdlePlanner::take_withheld`]).
    Due,
    /// Recorded: not again for this wake.
    Said,
}

/// #486 ASLEEP-1 (register §1.497, ruling 6): a wake after `stop_emulator` (its configured emulator
/// start in effect), which no scheduled run admitted on the instance since has answered. Once its
/// configured start has started the instance's emulator ([`IdlePlanner::wake_started_emulator`];
/// a start that found the emulator running started nothing), the idle check does not stop that
/// emulator again while it stands: under `auto` the tier stops at `close_app`, under a plain
/// `stop_emulator` nothing is taken. The planner's, in memory only: a scheduled task's run admitted
/// on the instance after it, another idle configuration of the instance and a Runtime start (a new
/// planner) end it (#486 ASLEEP-3 fix round 2: a catalog's activation and a reading's run no
/// more).
///
/// #486 ASLEEP-2 (register §1.506, ruling 3): so is a wake after `close_app` (its startup package
/// in effect). Once its startup package has run to its end
/// ([`IdlePlanner::wake_started_application`]), the idle check does not close the application
/// again while it stands: under `auto` the tier stops at the rest, under a plain `close_app`
/// nothing is taken. The same ends end it.
///
/// #486 ASLEEP-3 (register §1.512, ruling 1): and it holds the action back for its hold alone,
/// counted from the first check that withholds it; once that hold has passed the wake withholds
/// nothing more, as if it had not been, and stays only to be answered or to pass its streak on to
/// the instance's next wake.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UnansweredWake {
    /// #486 ASLEEP-2: the action the wake brought the instance back from (`stop_emulator` or
    /// `close_app`), the action its warning names.
    action: IdleAction,
    withheld: WithheldStop,
    /// The latest admission of a scheduled run on the instance as the wake was queued
    /// ([`IdleView::latest_admission`]).
    admitted_through: Option<u64>,
    /// The instance's idle keys in effect as the wake was queued.
    config: IdleConfig,
    /// Whether the wake's configured start started the emulator (#486 ASLEEP-2: after
    /// `close_app`, whether its startup package ran to its end).
    started: bool,
    warning: StopWarning,
    /// #486 ASLEEP-3: the consecutive unanswered wakes of the instance before this one (each a
    /// wake that started what it woke, none answered since).
    streak: u32,
    /// #486 ASLEEP-3: how long the action is withheld once a check first withholds it
    /// ([`unanswered_hold_ms`] of the action, the idle keys and the streak as the wake was queued).
    hold_ms: u64,
    /// #486 ASLEEP-3: when the hold ends (the first withholding check's time plus `hold_ms`); none
    /// before a check withheld the action.
    hold_until_unix_ms: Option<u64>,
    /// Relief, fix round 1: that the wake withholds relief's stop was said
    /// ([`IdlePlanner::take_relief_withheld`]).
    relief_said: bool,
}

impl UnansweredWake {
    /// Whether a check with `config` and `latest_admission` finds the wake answered: a scheduled
    /// run was admitted on the instance after it, or the instance's idle keys changed.
    fn answered(&self, config: &IdleConfig, latest_admission: Option<u64>) -> bool {
        self.config != *config
            || latest_admission
                .is_some_and(|latest| self.admitted_through.is_none_or(|through| latest > through))
    }

    /// #486 ASLEEP-3 (ruling 1): whether the hold has passed at `now_unix_ms` (strictly after its
    /// end), so the wake withholds nothing more.
    fn hold_passed(&self, now_unix_ms: u64) -> bool {
        self.hold_until_unix_ms
            .is_some_and(|until| now_unix_ms > until)
    }

    /// Whether the wake withholds the stop of the instance's emulator at `now_unix_ms`: it started
    /// it and its hold has not passed (`withhold_stop`). Relief asks [`Self::withholds_relief`].
    fn withholds_stop(&self, now_unix_ms: u64) -> bool {
        self.started && !self.hold_passed(now_unix_ms)
    }

    /// A check at `now_unix_ms` withholds the action: the first time, the one warning is due and
    /// (#486 ASLEEP-3) the hold starts.
    fn withhold(&mut self, now_unix_ms: u64) {
        if self.warning == StopWarning::Unsaid {
            self.warning = StopWarning::Due;
            self.hold_until_unix_ms = Some(now_unix_ms.saturating_add(self.hold_ms));
        }
    }

    /// Relief, fix round 1 (0.12.195): when this wake's hold ends for relief's stop: the same length
    /// counted from the wake itself. The check's hold starts at the first check that withholds an
    /// action, and none ever may: the gap to the next work keeps the action from being decided, and
    /// an emulator that is always on has none.
    fn relief_hold_end(&self) -> u64 {
        self.withheld.woken_at_unix_ms.saturating_add(self.hold_ms)
    }

    /// Relief, fix round 1: whether the wake withholds relief's stop of the instance's emulator at
    /// `now_unix_ms`: it started it, and [`Self::relief_hold_end`] has not passed (strictly after it
    /// the wake withholds nothing more, as for the check).
    fn withholds_relief(&self, now_unix_ms: u64) -> bool {
        self.started && now_unix_ms <= self.relief_hold_end()
    }
}

/// The idle state of every instance, by alias. IDLE-1P (#405): the host keeps the closed
/// instances ([`Self::closed`]) and a start restores them ([`Self::restore`]); every other
/// instance begins active.
#[derive(Debug, Default)]
pub(crate) struct IdlePlanner {
    instances: BTreeMap<String, InstanceIdle>,
    /// W2-B (0.12.26): the instances whose startup package an emulator start queued behind a
    /// scheduling pause, until its claim is granted or cancelled.
    startup_queued: BTreeSet<String>,
    /// IDLE-1P: the state the host kept last (W2-B: with the queued startup packages); none
    /// before the first record.
    kept: Option<KeptState>,
    /// #405 N-2 (0.12.25): the start anchor the host keeps the closed instances under: this
    /// start's start event sequence, which its settlement records as `host.contained_settlement`;
    /// none before the start's restore binds it.
    start_anchor: Option<u64>,
    /// When the lease sweep's idle check last ran (monotonic milliseconds).
    last_sweep_ms: Option<u64>,
    /// IDLE-2: the instances whose game declares no return-home package for their server, as a
    /// rest found it, by alias: each is warned once per start.
    rest_undeclared: BTreeSet<String>,
    /// Test only: how many idle actions' workers ended, whatever their result.
    #[cfg(test)]
    pub(crate) ended_for_test: u64,
}

impl IdlePlanner {
    /// One idle check of the instance `alias` at `now_unix_ms`, with its idle keys in effect
    /// `config`, what it shows `view` and the scheduler's latest plan for it `plan` (none before
    /// the first evaluated cycle). The step to take, if any. Tests only (#486 ASLEEP-1: the host
    /// checks with [`Self::check_with_due_task`]), with no due task.
    #[cfg(test)]
    pub(crate) fn check(
        &mut self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> Option<IdleStep> {
        self.check_with_due_task(alias, config, view, plan, now_unix_ms, None)
    }

    /// One idle check of the instance `alias` at `now_unix_ms`, with its idle keys in effect
    /// `config`, what it shows `view` and the scheduler's latest plan for it `plan` (none before
    /// the first evaluated cycle), and `due_task` the task the plan counts due (#484 IDLE-W2),
    /// which a wake for it names. The step to take, if any. #486 ASLEEP-1 (register §1.497,
    /// ruling 6): a wake whose work starts the instance's emulator is kept unanswered
    /// ([`UnansweredWake`]) until a check finds a scheduled run admitted on the instance after it
    /// (`view.latest_admission`) or other idle keys (`config`); while it stands the instance's
    /// emulator is not stopped again, and the first check that would have stopped it makes its
    /// one warning due ([`Self::take_withheld`]). #486 ASLEEP-2 (register §1.506, ruling 3): so is
    /// a wake after `close_app` that queues the startup package, which binds the close once that
    /// package ran to its end. #486 ASLEEP-3 (register §1.512, ruling 1): it withholds the action
    /// for its hold alone, from the first check that withholds it ([`unanswered_hold_ms`], its
    /// streak the instance's consecutive unanswered wakes before it). Ruling 3: a wake the start owes
    /// waits for the start's first plan, which wakes the instance as it wakes a sleeping one (a
    /// reading alone wakes neither, fix round 1); an instance so restored after `stop_emulator` whose
    /// emulator in fact runs, and for which no wake comes, gets the action of an active instance's
    /// check instead, with no startup package first (`act_on_restored`). #503 IDLE-AWAKE: an
    /// instance asleep after `stop_emulator` whose wake the start does not owe, its emulator known
    /// stopped in this sleep and running again (`view.emulator_on`), is turned awake before its
    /// wake is judged (`turn_awake`).
    pub(crate) fn check_with_due_task(
        &mut self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
        due_task: Option<&str>,
    ) -> Option<IdleStep> {
        let entry = self
            .instances
            .entry(alias.to_owned())
            .or_insert_with(|| InstanceIdle::new(Phase::Active, false));
        if entry
            .unanswered
            .as_ref()
            .is_some_and(|wake| wake.answered(config, view.latest_admission))
        {
            entry.unanswered = None;
        }
        let phase = entry.phase;
        // Workflow #526 rest withheld: an active instance's check answers the step it decides or
        // the word of what held it (`decided`), which the watch of its stretch reads before the
        // step is returned as before; every other phase returns its step from its own branch.
        let decided = match phase {
            // The host reports the action's end (`finished`, `abandoned`) before the instance is
            // free again (IDLE-2: a rest's once its key is released).
            // Workflow #526 rest here: so is a move's.
            Phase::Acting { .. } | Phase::Resting | Phase::Fronting => return None,
            // IDLE-2: work on a rested instance ends its idle stretch, as on an active one.
            Phase::Active | Phase::Failed | Phase::Rested if view.in_use() => {
                entry.in_use_at_unix_ms = Some(now_unix_ms);
                entry.phase = Phase::Active;
                // Workflow #526 rest withheld: work ends the watched stretch too.
                entry.rest_watch = RestWatch::new();
                return None;
            }
            // Nothing to say: the stretch's action was decided, and work starts the next one.
            Phase::Failed => Err(None),
            Phase::Active => decide(entry, config, view, plan, now_unix_ms, false),
            // IDLE-2: rested in this stretch: a higher tier only.
            Phase::Rested => decide(entry, config, view, plan, now_unix_ms, true),
            // #405 O-2: the wake's claims (its startup package) still hold the instance.
            Phase::Woken { .. } if view.in_use() => {
                entry.in_use_at_unix_ms = Some(now_unix_ms);
                entry.rest_watch = RestWatch::new();
                return None;
            }
            // Free again: the wake's claims have ended, the startup package's run with them.
            Phase::Woken { .. } => {
                entry.phase = Phase::Active;
                decide(entry, config, view, plan, now_unix_ms, false)
            }
            // IDLE-2: a hold neither ends an idle instance's wait nor cancels its wake.
            Phase::Idle {
                action,
                wake_at_unix_ms,
            } => {
                if view.in_use() {
                    // After the wake, an action waits for a plan made after this work.
                    entry.in_use_at_unix_ms = Some(now_unix_ms);
                    entry.rest_watch = RestWatch::new();
                }
                // #503 IDLE-AWAKE: asleep after `stop_emulator`, its emulator known stopped in
                // this sleep and running again, its wake not the start's: awake, with no wake and
                // no startup package.
                if action == IdleAction::StopEmulator {
                    if !view.emulator_on {
                        entry.stopped_seen = true;
                    } else if entry.stopped_seen && !entry.owed_at_start {
                        return Some(turn_awake(entry, action, wake_at_unix_ms, now_unix_ms));
                    }
                }
                // #486 ASLEEP-3 (register §1.512, ruling 3): a wake the start owes waits for the
                // start's first plan; nothing else judges whether a task wakes the instance.
                if entry.owed_at_start && plan.is_none() {
                    return None;
                }
                let step = wake(
                    entry,
                    config,
                    action,
                    wake_at_unix_ms,
                    plan,
                    now_unix_ms,
                    view,
                );
                // #486 ASLEEP-1 (ruling 6): a wake whose work starts the emulator (its configured
                // start in effect) is unanswered until a scheduled run is admitted after it.
                // #486 ASLEEP-2 (ruling 3): so is a wake after `close_app` (its startup package in
                // effect).
                if let (
                    Some(IdleStep::Wake {
                        action: woken_from,
                        work,
                    }),
                    Phase::Woken { cause, .. },
                ) = (step, entry.phase)
                    && binds_wake(woken_from, work, view)
                {
                    // #486 ASLEEP-3 (ruling 1): the instance's consecutive unanswered wakes before
                    // this one: an earlier wake still standing unanswered passes its streak on,
                    // counting itself when it started what it woke.
                    let streak = entry.unanswered.as_ref().map_or(0, |earlier| {
                        if earlier.started {
                            earlier.streak.saturating_add(1)
                        } else {
                            earlier.streak
                        }
                    });
                    entry.unanswered = Some(UnansweredWake {
                        action: woken_from,
                        withheld: WithheldStop {
                            cause,
                            task_id: due_task
                                .filter(|_| cause == IdleWakeCause::TaskDue)
                                .map(str::to_owned),
                            woken_at_unix_ms: now_unix_ms,
                        },
                        admitted_through: view.latest_admission,
                        config: *config,
                        started: false,
                        warning: StopWarning::Unsaid,
                        streak,
                        hold_ms: unanswered_hold_ms(config, woken_from, streak),
                        hold_until_unix_ms: None,
                        relief_said: false,
                    });
                }
                // #486 ASLEEP-3 (ruling 3): restored by the start after `stop_emulator` while its
                // emulator in fact runs, with no wake come: the ordinary check's action.
                if step.is_none()
                    && entry.owed_at_start
                    && action == IdleAction::StopEmulator
                    && view.emulator_on
                    && !view.in_use()
                {
                    return act_on_restored(entry, config, view, plan, now_unix_ms);
                }
                return step;
            }
        };
        watch_rest(entry, config, view, plan, now_unix_ms, decided);
        decided.ok()
    }

    /// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): the one record of
    /// the withheld rest of `alias` that a check made due (what held it, when its stretch began,
    /// the plan's next work); none otherwise, and none again for the same word in the same
    /// stretch. The host records it (`instance_idle_rest_withheld`).
    pub(crate) fn take_rest_withheld(&mut self, alias: &str) -> Option<RestWithheld> {
        self.instances.get_mut(alias)?.rest_watch.due.take()
    }

    /// Workflow #526 standby (`contracts/runtime-config.md`, "The standby package"): what the check
    /// of `alias` at `now_unix_ms` that follows rests it on: the standby package in effect
    /// `package_id` (none: the return-home package), with `acts`, how often its device was acted on
    /// since the start. Another package than before ends the hold of the one before. A rested
    /// instance is active again when its device was acted on since its standby package left it there
    /// (work no check saw held it: a rest waits for a plan made after this check, as after any
    /// work), and, its stretch going on, when it was left by another package than the one it rests
    /// on now (another one named, none any more, or one set aside whose hold has passed). With no
    /// standby package named, now or at its last rest, nothing changes.
    pub(crate) fn designate(
        &mut self,
        alias: &str,
        package_id: Option<&str>,
        acts: u64,
        now_unix_ms: u64,
    ) {
        let entry = self
            .instances
            .entry(alias.to_owned())
            .or_insert_with(|| InstanceIdle::new(Phase::Active, false));
        let standby = &mut entry.standby;
        standby.acts = acts;
        if standby.designated.as_deref() != package_id {
            standby.designated = package_id.map(str::to_owned);
            standby.set_aside = None;
        }
        let acted_since = matches!(
            &standby.left_on,
            Some(LeftOn::Standby { acts: left, .. }) if *left != acts
        );
        if acted_since {
            standby.left_on = None;
        }
        if entry.phase != Phase::Rested {
            return;
        }
        if acted_since {
            entry.phase = Phase::Active;
            entry.in_use_at_unix_ms = Some(now_unix_ms);
            entry.rest_watch = RestWatch::new();
            return;
        }
        let elsewhere = match &standby.left_on {
            None => false,
            Some(LeftOn::Home { .. }) => standby.wanted(now_unix_ms).is_some(),
            Some(LeftOn::Standby { package_id, .. }) => {
                standby.wanted(now_unix_ms) != Some(package_id.as_str())
            }
        };
        if elsewhere {
            entry.phase = Phase::Active;
            entry.rest_watch.decided = false;
        }
    }

    /// Workflow #526 standby read: `plan`, the plan of the device of `alias` as the check that
    /// follows finds it (its own alone on its device, [`device_plan`] of a device of several, none
    /// before the first evaluation), kept for [`Self::standby_shown`]. It decides nothing; an
    /// instance [`Self::designate`] was not told of keeps none.
    pub(crate) fn note_device_plan(&mut self, alias: &str, plan: Option<IdlePlan>) {
        if let Some(entry) = self.instances.get_mut(alias) {
            entry.plan_read = plan.map(|plan| StandbyPlan {
                evaluated_at_unix_ms: plan.evaluated_at_unix_ms,
                next_work_unix_ms: plan.next_work_unix_ms(),
            });
        }
    }

    /// Workflow #526 standby read (`contracts/runtime-config.md`, "Reading the standby state"): what a
    /// status that asks for it says of `alias` at `now_unix_ms`, whose device of several is told to
    /// rest on `rests_on` (none: on no member): whether it rests and on what, its standby package set
    /// aside, the plan its last check read, and the move of its device held back. It changes nothing.
    pub(crate) fn standby_shown(
        &self,
        alias: &str,
        rests_on: Option<&str>,
        now_unix_ms: u64,
    ) -> InstanceStandby {
        let entry = self.instances.get(alias);
        InstanceStandby {
            rest: entry.map_or(StandbyRest::NotResting, |entry| {
                entry.rest_shown(now_unix_ms)
            }),
            set_aside: entry.and_then(|entry| entry.standby.set_aside_shown(now_unix_ms)),
            plan: entry.and_then(|entry| entry.plan_read),
            device: rests_on.map(|member| StandbyDevice {
                rests_on: member.to_owned(),
                set_aside: self
                    .instances
                    .get(member)
                    .and_then(|entry| entry.here.set_aside_shown(now_unix_ms)),
            }),
        }
    }

    /// Workflow #526 standby: the standby package the rest under way of `alias` runs, which the host
    /// reads as it takes the rest; none: its game's return-home package.
    pub(crate) fn resting_on(&self, alias: &str) -> Option<String> {
        self.instances.get(alias)?.standby.resting_on.clone()
    }

    /// Workflow #526 standby: the standby package the rest of `alias` ran completed: the instance is
    /// rested, left on its last screen for as long as its device is acted on no more often than
    /// `acts`, which counts the run itself; the package's failures in a row are over.
    pub(crate) fn standby_left(&mut self, alias: &str, acts: u64) {
        let Some(entry) = self.instances.get_mut(alias) else {
            return;
        };
        if entry.phase != Phase::Resting {
            return;
        }
        let Some(package_id) = entry.standby.resting_on.take() else {
            return;
        };
        entry.phase = Phase::Rested;
        entry.standby.left_on = Some(LeftOn::Standby { package_id, acts });
        entry.standby.set_aside = None;
    }

    /// Workflow #526 standby: the rest of `alias` on its standby package did not complete, or the
    /// package may not be one, as the host reports at `now_unix_ms`: the package is set aside for
    /// the hold ([`doubling_hold_ms`], its streak the failures in a row before this one) and the
    /// stretch goes on, so that the next check rests the instance at home. What the one record says;
    /// none, and nothing changed, for a rest at home or no rest under way.
    pub(crate) fn standby_failed(
        &mut self,
        alias: &str,
        now_unix_ms: u64,
    ) -> Option<StandbySetAside> {
        let entry = self.instances.get_mut(alias)?;
        if entry.phase != Phase::Resting {
            return None;
        }
        let standby = &mut entry.standby;
        let package_id = standby.resting_on.take()?;
        entry.phase = Phase::Active;
        entry.rest_watch.decided = false;
        standby.left_on = None;
        // The package named by now may be another, which has failed nothing.
        let named = standby.designated.as_deref() == Some(package_id.as_str());
        let aside = SetAside::again(standby.set_aside.filter(|_| named), now_unix_ms);
        if named {
            standby.set_aside = Some(aside);
        }
        Some(StandbySetAside {
            package_id,
            failures: aside.failures,
            next_eligible_unix_ms: aside.until_unix_ms,
        })
    }

    /// Workflow #526 standby: a person's pause stopped the run of the rest of `alias` on its standby
    /// package, which failed nothing: the instance is active again, nowhere known, its idle stretch
    /// begun anew, and a hold or a row of failures of the package stays as it was, so that it is
    /// rested on again once the instance is free. Nothing changes for a rest at home or no rest
    /// under way.
    pub(crate) fn standby_paused(&mut self, alias: &str) {
        let Some(entry) = self.instances.get_mut(alias) else {
            return;
        };
        if entry.phase != Phase::Resting || entry.standby.resting_on.take().is_none() {
            return;
        }
        entry.phase = Phase::Active;
        entry.standby.left_on = None;
        entry.rest_watch = RestWatch::new();
    }

    /// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): the
    /// check of `alias`, which its device of several is told to rest on as `here` says (none: it is
    /// not, and nothing is kept of it), before its ordinary check: with what the member shows `view`
    /// and the plans of the device read as one `plan` ([`device_plan`], `view.run_uncounted` theirs).
    /// The step that moves the device to it, when every condition holds: another member is in front
    /// and nothing holds the device as it is ([`HereFront::Other`]; [`HereFront::Down`] only while a
    /// move of its own failed); no hold of a failed move lasts; the device has been in no one's use
    /// for `here.return_home_min_gap_ms`; the member itself meets what a rest asks ([`settled`], but
    /// for the device's rest being its own) and may rest as a handset; and no work of the device is
    /// due, nor any closer than `here.min_gap_ms`. The member is then being moved to until the host
    /// reports the end ([`Self::here_in_front`], [`Self::here_left`], [`Self::here_failed`],
    /// [`Self::here_unready`]). The member in front ends the row of failures, however it came there,
    /// but not while it is being moved to: its own startup run notes it there before that run ended.
    /// Fix round 3: once [`MOVES_FAILED_PER_STRETCH`] of them failed since work or a hand was last on
    /// the device (`here.used`), none is decided until the next.
    ///
    /// The device's quiet time begins at the first check that finds it in no one's use: no claim held
    /// but a rest's or a move's own (`here.resting`), none queued, and no act on it since the check
    /// before (`here.worked`). A look, which holds the admission guard alone, does not end it.
    pub(crate) fn rest_here(
        &mut self,
        alias: &str,
        here: Option<RestHere>,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> Option<IdleStep> {
        let Some(here) = here else {
            if let Some(entry) = self.instances.get_mut(alias) {
                entry.here = HereWatch::new();
            }
            return None;
        };
        let entry = self
            .instances
            .entry(alias.to_owned())
            .or_insert_with(|| InstanceIdle::new(Phase::Active, false));
        let watch = &mut entry.here;
        if watch
            .used
            .replace(here.used)
            .is_some_and(|used| used != here.used)
        {
            watch.failed = 0;
        }
        let in_work = view.queued || (view.leased && !here.resting);
        let worked = watch.worked.replace(here.worked);
        if in_work || worked.is_some_and(|worked| worked != here.worked) {
            watch.quiet_since_unix_ms = None;
            watch.unready_said = false;
        }
        if in_work {
            return None;
        }
        let since_unix_ms = *watch.quiet_since_unix_ms.get_or_insert(now_unix_ms);
        let may_move = match here.front {
            // A move under way notes the member in front itself, as its startup package starts the
            // application, and that run may fail yet: only the end the host reports says it came.
            HereFront::Own if entry.phase == Phase::Fronting => false,
            HereFront::Own => {
                watch.set_aside = None;
                watch.failed = 0;
                watch.stopped = None;
                false
            }
            HereFront::Other => {
                watch.stopped = None;
                true
            }
            HereFront::Down => watch.set_aside.is_some(),
            HereFront::Held => false,
        };
        let stopped = watch.stopped;
        let held_back = watch.failed >= MOVES_FAILED_PER_STRETCH
            || watch
                .set_aside
                .is_some_and(|aside| now_unix_ms <= aside.until_unix_ms);
        if !may_move
            || held_back
            || now_unix_ms.saturating_sub(since_unix_ms) < here.return_home_min_gap_ms
            || view.handset == Some(HandsetRest::Unready)
        {
            return None;
        }
        let device = IdleView {
            member: None,
            ..view
        };
        let plan = settled(entry, device, plan, now_unix_ms).ok()?.plan;
        let close = plan
            .next_work_unix_ms()
            .is_some_and(|due| due.saturating_sub(now_unix_ms) < here.min_gap_ms);
        if plan.work_due() || close {
            return None;
        }
        entry.phase = Phase::Fronting;
        Some(IdleStep::RestHere {
            from: here.front,
            next_due_unix_ms: plan.next_wake_unix_ms,
            min_gap_ms: here.min_gap_ms,
            since_unix_ms,
            worked: here.worked,
            stopped,
        })
    }

    /// Workflow #526 rest here: whether one of `aliases`, the members of one device, is resting or
    /// being moved to: a lease held on the device is then that rest's or that move's.
    pub(crate) fn rests_one_of(&self, aliases: &[String]) -> bool {
        aliases.iter().any(|alias| {
            self.instances
                .get(alias)
                .is_some_and(|entry| matches!(entry.phase, Phase::Resting | Phase::Fronting))
        })
    }

    /// Workflow #526 rest here: the entry of `alias` while its device is being moved to it, active
    /// again now that the move ended, the device's quiet time to begin anew; none otherwise.
    fn end_move(&mut self, alias: &str) -> Option<&mut InstanceIdle> {
        let entry = self
            .instances
            .get_mut(alias)
            .filter(|entry| entry.phase == Phase::Fronting)?;
        entry.phase = Phase::Active;
        entry.here.quiet_since_unix_ms = None;
        Some(entry)
    }

    /// Workflow #526 rest here: the device was moved to `alias`: an idle stretch of its own begins,
    /// which its next check rests by its own action.
    pub(crate) fn here_in_front(&mut self, alias: &str) {
        if let Some(entry) = self.end_move(alias) {
            entry.rest_watch = RestWatch::new();
            entry.here = HereWatch::new();
        }
    }

    /// Workflow #526 rest here: the move of the device to `alias` was given up on its key, or its
    /// switch left the device as it was, or a person's pause stopped it: no failure.
    pub(crate) fn here_left(&mut self, alias: &str) {
        self.end_move(alias);
    }

    /// Workflow #526 rest here: the move of the device to `alias` failed, as the host reports at
    /// `now_unix_ms`: no other is decided up to the end of its hold ([`SetAside::again`]), nor (fix
    /// round 3) in this idle stretch once [`MOVES_FAILED_PER_STRETCH`] failed in it. `stopped`, the
    /// member it, or one before it, had stopped and that is to be brought back, kept for the next one
    /// from a front left down; none when it stopped none. What the one record says; none, and nothing
    /// changed, when none is under way.
    pub(crate) fn here_failed(
        &mut self,
        alias: &str,
        now_unix_ms: u64,
        stopped: Option<InstanceId>,
    ) -> Option<HereSetAside> {
        let (watch, aside) = self.set_move_aside(alias, now_unix_ms)?;
        watch.failed = watch.failed.saturating_add(1);
        if stopped.is_some() {
            watch.stopped = stopped;
        }
        let left = MOVES_FAILED_PER_STRETCH.saturating_sub(watch.failed);
        Some(HereSetAside {
            failures: aside.failures,
            left,
            next_eligible_unix_ms: (left > 0).then_some(aside.until_unix_ms),
        })
    }

    /// Workflow #526 rest here: the move of the device to `alias` ended at `now_unix_ms` and is held
    /// back by the next hold of its row; the watch, with that hold; none when none is under way.
    fn set_move_aside(
        &mut self,
        alias: &str,
        now_unix_ms: u64,
    ) -> Option<(&mut HereWatch, SetAside)> {
        let watch = &mut self.end_move(alias)?.here;
        let aside = SetAside::again(watch.set_aside, now_unix_ms);
        watch.set_aside = Some(aside);
        Some((watch, aside))
    }

    /// Workflow #526 rest here, fix round 1 (the review's S5): the move of the device to `alias` found
    /// its screen dark or locked on its key, as the host reports at `now_unix_ms`: set aside as a move
    /// that failed is, one more of the same row. Whether it is the first so since work last held the
    /// device, which the host records; the next ones say nothing. Fix round 3: nothing was sent, so it
    /// is none of the failed moves an idle stretch may have.
    pub(crate) fn here_unready(&mut self, alias: &str, now_unix_ms: u64) -> bool {
        self.set_move_aside(alias, now_unix_ms)
            .is_some_and(|(watch, _)| !std::mem::replace(&mut watch.unready_said, true))
    }

    /// Whether the lease sweep's idle check is due at `now_ms` (monotonic): at most once per
    /// `interval_ms`. A due check is counted.
    pub(crate) fn sweep_due(&mut self, now_ms: u64, interval_ms: u64) -> bool {
        if self
            .last_sweep_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < interval_ms)
        {
            return false;
        }
        self.last_sweep_ms = Some(now_ms);
        true
    }

    /// The host's report of the end of the action it was asked for: one done, or sent with its
    /// result unknown, leaves the instance idle and owing its planned wake; one not performed
    /// leaves it as it is. EMU-HANG H2: a `stop_emulator` done ends the streak of failed idle
    /// stops; a report with no time ([`Self::finished_at`] has one) counts no failure. Relief, fix
    /// round 1: relief's stop of an instance asleep already, not performed, leaves it asleep as it
    /// was, owing the same wake: its application is closed, and no work could be sent to it as it is.
    pub(crate) fn finished(&mut self, alias: &str, end: IdleEnd) {
        self.end_reported(alias, end, None);
    }

    /// Workflow #526 standby read: [`Self::finished`] of the rest at home of `alias` whose run got
    /// there, with `acts`, how often its device had been acted on by then, which counts the run
    /// itself, kept for [`Self::standby_shown`]. Everything decided is as after any end of that rest.
    pub(crate) fn home_reached(&mut self, alias: &str, acts: u64) {
        let at_home = self.instances.get(alias).is_some_and(|entry| {
            entry.phase == Phase::Resting && entry.standby.resting_on.is_none()
        });
        self.finished(alias, IdleEnd::Done);
        if at_home && let Some(entry) = self.instances.get_mut(alias) {
            entry.standby.left_on = Some(LeftOn::Home {
                reached: Some(acts),
            });
        }
    }

    /// EMU-HANG H2: [`Self::finished`], reported by the host that carried the action out at
    /// `now_unix_ms`: a `stop_emulator` not performed is one more failed idle stop of the instance,
    /// whose hold counts from `now_unix_ms` and holds its idle actions back.
    pub(crate) fn finished_at(&mut self, alias: &str, end: IdleEnd, now_unix_ms: u64) {
        self.end_reported(alias, end, Some(now_unix_ms));
    }

    /// [`Self::finished`] and [`Self::finished_at`].
    fn end_reported(&mut self, alias: &str, end: IdleEnd, now_unix_ms: Option<u64>) {
        let Some(entry) = self.instances.get_mut(alias) else {
            return;
        };
        let phase = entry.phase;
        match phase {
            Phase::Acting {
                action,
                wake_at_unix_ms,
            } => {
                entry.phase = match end {
                    IdleEnd::Done | IdleEnd::Indeterminate => Phase::Idle {
                        action,
                        wake_at_unix_ms,
                    },
                    IdleEnd::NotPerformed => Phase::Failed,
                };
                if let Some(from) = entry.relieved_from.take()
                    && end == IdleEnd::NotPerformed
                    && matches!(from.phase, Phase::Idle { .. })
                {
                    entry.back_from_relief(from);
                }
                // #503 IDLE-AWAKE: a stop done left the emulator stopped, its endpoint pending.
                entry.stopped_seen = action == IdleAction::StopEmulator && end == IdleEnd::Done;
                // EMU-HANG H2: a stop done ends the streak; one not performed is one more in it.
                if action == IdleAction::StopEmulator {
                    match (end, now_unix_ms) {
                        (IdleEnd::Done, _) => entry.failed_stops = None,
                        (IdleEnd::NotPerformed, Some(failed_at_unix_ms)) => {
                            let count = entry
                                .failed_stops
                                .map_or(1, |failed| failed.count.saturating_add(1));
                            entry.failed_stops = Some(FailedStops {
                                count,
                                failed_at_unix_ms,
                                warning: StopWarning::Unsaid,
                                withheld: None,
                            });
                        }
                        _ => {}
                    }
                }
            }
            // IDLE-2: a rest, whatever its end, is the stretch's one rest; it owes no wake and is
            // not tried again before work holds the instance. Workflow #526 standby: at home; one on
            // a standby package is told with `standby_left` or `standby_failed`, and one the host
            // could tell neither way left it nowhere known. Workflow #526 standby read: one that
            // got home is told with `home_reached`.
            Phase::Resting => {
                entry.phase = Phase::Rested;
                entry.standby.left_on = match entry.standby.resting_on.take() {
                    None => Some(LeftOn::Home { reached: None }),
                    Some(_) => None,
                };
            }
            _ => {}
        }
        // #486 ASLEEP-3 fix round 2 (ruling 4): the action's end is reported.
        entry.readings_apart = false;
    }

    /// IDLE-2: a rest found that the game of `alias` declares no return-home package for its
    /// server; whether it is the first time this start (the host warns once per start and
    /// instance).
    pub(crate) fn note_rest_undeclared(&mut self, alias: &str) -> bool {
        self.rest_undeclared.insert(alias.to_owned())
    }

    /// PAUSE-AUTO (0.12.34): the configured emulator start a wake of `alias` queued met a hold on
    /// its key (the host's `automatic_start_hold`) and started nothing: the wake was not carried
    /// out, so the woken instance is idle again, owing its wake at the time it was woken, which
    /// the next check queues once the start is no longer held. Whether it was woken.
    pub(crate) fn wake_held(&mut self, alias: &str) -> bool {
        let Some(entry) = self.instances.get_mut(alias) else {
            return false;
        };
        let Phase::Woken {
            action,
            woken_at_unix_ms,
            cause,
        } = entry.phase
        else {
            return false;
        };
        entry.phase = Phase::Idle {
            action,
            wake_at_unix_ms: Some(woken_at_unix_ms),
        };
        // #484 IDLE-W2: a wake the start owed is still the start's.
        entry.owed_at_start = cause == IdleWakeCause::OwedAtStart;
        // #486 ASLEEP-1 (ruling 6): the wake started nothing, so it leaves nothing to answer.
        entry.unanswered = None;
        // #503 IDLE-AWAKE: a sleep again, its emulator not yet seen stopped in it.
        entry.stopped_seen = false;
        true
    }

    /// The host did not carry the action out (on its key it met a pause or work, or IDLE-3 a
    /// latest plan by which it no longer stands, [`stands_on_key`]; or no key came): the instance
    /// is active again. IDLE-2: so is an instance whose rest was not carried out. #486 ASLEEP-3 fix
    /// round 2 (ruling 4): the ordinary check's action on an instance the start restored closed
    /// leaves it closed as it was, owing its wake to the start. Relief, fix round 1: relief's stop
    /// leaves the instance what it was as relief took it, active, rested or asleep.
    pub(crate) fn abandoned(&mut self, alias: &str) {
        let Some(entry) = self.instances.get_mut(alias) else {
            return;
        };
        if let Some(from) = entry.relieved_from.take() {
            entry.back_from_relief(from);
            return;
        }
        let phase = entry.phase;
        match phase {
            Phase::Acting {
                action,
                wake_at_unix_ms,
            } if entry.readings_apart => {
                entry.phase = Phase::Idle {
                    action,
                    wake_at_unix_ms,
                };
                entry.owed_at_start = true;
                // #503 IDLE-AWAKE: nothing was stopped.
                entry.stopped_seen = false;
            }
            Phase::Acting { .. } | Phase::Resting => {
                entry.phase = Phase::Active;
                entry.standby.resting_on = None;
                // Workflow #526 rest withheld: nothing was decided in the stretch after all, and
                // the next rest decided in it says so.
                entry.rest_watch.decided = false;
                entry.rest_watch.abandoned = true;
            }
            _ => {}
        }
        entry.readings_apart = false;
    }

    /// Workflow #526 A2: the rest asked for on `alias`, a handset, was not carried out because on
    /// its key the handset may no longer rest ([`HandsetRest::Unready`]): as at a check that finds
    /// it so, the idle stretch is given up, nothing recorded, and only work on it starts the next
    /// one. Any other phase is left as it is.
    pub(crate) fn rest_forgone(&mut self, alias: &str) {
        if let Some(entry) = self.instances.get_mut(alias)
            && entry.phase == Phase::Resting
        {
            entry.phase = Phase::Rested;
            entry.standby.resting_on = None;
            entry.standby.left_on = None;
            // Workflow #526 rest withheld: no rest was taken; the stretch is given up, which holds
            // every rest of it.
            entry.rest_watch.decided = false;
            entry.rest_watch.forgone = true;
        }
    }

    /// Whether the instance's emulator is stopped, or being stopped, by its idle action: the
    /// emulator watch does not start it again before its wake.
    pub(crate) fn emulator_held_stopped(&self, alias: &str) -> bool {
        self.instances.get(alias).is_some_and(|entry| {
            matches!(
                entry.phase,
                Phase::Acting {
                    action: IdleAction::StopEmulator,
                    ..
                } | Phase::Idle {
                    action: IdleAction::StopEmulator,
                    ..
                }
            )
        })
    }

    /// #486 ASLEEP-1 (register §1.497): the instances whose emulator their idle action stops or
    /// holds stopped ([`Self::emulator_held_stopped`]), by alias: the ones of them nothing else
    /// withdrew or holds are asleep (`HostShared::asleep_for_policy`).
    pub(crate) fn emulators_held_stopped(&self) -> BTreeSet<String> {
        self.instances
            .keys()
            .filter(|alias| self.emulator_held_stopped(alias.as_str()))
            .cloned()
            .collect()
    }

    /// #486 ASLEEP-2 (register §1.506): the instances whose application their idle action closes
    /// or holds closed (the `close_app` phases: asked for and not ended, its claim holding the key
    /// while the close runs, and done, its wake not come), by alias: the ones of them nothing
    /// withdrew and its startup package can bring back are asleep
    /// (`HostShared::asleep_for_policy`). Relief, fix round 1: so is one relief took from that sleep,
    /// until its stop's end is reported: its application stays closed while the stop is under way.
    pub(crate) fn applications_held_closed(&self) -> BTreeSet<String> {
        self.instances
            .iter()
            .filter(|(_, entry)| {
                let phase = entry.relieved_from.map_or(entry.phase, |from| from.phase);
                matches!(
                    phase,
                    Phase::Acting {
                        action: IdleAction::CloseApp,
                        ..
                    } | Phase::Idle {
                        action: IdleAction::CloseApp,
                        ..
                    }
                )
            })
            .map(|(alias, _)| alias.clone())
            .collect()
    }

    /// #486 ASLEEP-5 (register §1.524): the instances whose idle action left them closed or
    /// stopped, owing their wake (the idle phase: the action done, the wake not queued), by alias.
    pub(crate) fn owing_wakes(&self) -> Vec<String> {
        self.instances
            .iter()
            .filter(|(_, entry)| matches!(entry.phase, Phase::Idle { .. }))
            .map(|(alias, _)| alias.clone())
            .collect()
    }

    /// #486 ASLEEP-5 (register §1.524, ruling 2; `contracts/runtime-config.md`, "What wakes an
    /// idle instance"): when the policy driver looks again for `alias` once an idle check read
    /// `plan`, beside the evaluation's own wake. Only an instance its idle action leaves closed or
    /// stopped, owing its wake ([`Self::owing_wakes`]), whose plan counts no task due, names a
    /// time: the plan's own wake when it has not come (what lets a held task through, a task's own
    /// time). Every other instance names none: one being woken, or whose action is under way, is
    /// looked at again when its wake's or its action's claim ends, which hands its key back and so
    /// raises the host's business notification; one whose plan counts a task due and that this
    /// check still left owing its wake (its wake held by a pause, PAUSE-AUTO) is woken by a later
    /// check on the same plan, the lease sweep's every second.
    pub(crate) fn look_again_unix_ms(&self, alias: &str, plan: Option<IdlePlan>) -> Option<u64> {
        let plan = plan.filter(|plan| !plan.due_now)?;
        if !self
            .instances
            .get(alias)
            .is_some_and(|entry| matches!(entry.phase, Phase::Idle { .. }))
        {
            return None;
        }
        plan.next_wake_unix_ms
            .filter(|at| *at > plan.evaluated_at_unix_ms)
    }

    /// #486 ASLEEP-1 (register §1.497, ruling 6): the one warning of the unanswered wake of `alias`
    /// once a check withheld the stop of its emulator; none otherwise, and none again for the same
    /// wake. #486 ASLEEP-2 (register §1.506, ruling 3): with the action the wake brought the
    /// instance back from, whose taking again the check withheld (`stop_emulator`, or `close_app`).
    /// The host records it (`instance_idle_stop_withheld`).
    pub(crate) fn take_withheld(&mut self, alias: &str) -> Option<(IdleAction, WithheldStop)> {
        let wake = self.instances.get_mut(alias)?.unanswered.as_mut()?;
        if wake.warning != StopWarning::Due {
            return None;
        }
        wake.warning = StopWarning::Said;
        Some((wake.action, wake.withheld.clone()))
    }

    /// EMU-HANG H2: the one record of the hold of the latest failed idle stop of `alias` under
    /// `config`, once a check held an action back for it; none otherwise, and none again for the
    /// same failure. The host records it (`instance_idle_held_after_failed_stop`).
    pub(crate) fn take_failed_stop_hold(
        &mut self,
        alias: &str,
        config: &IdleConfig,
    ) -> Option<FailedStopHold> {
        let failed = self.instances.get_mut(alias)?.failed_stops.as_mut()?;
        if failed.warning != StopWarning::Due {
            return None;
        }
        failed.warning = StopWarning::Said;
        Some(FailedStopHold {
            action: failed.withheld?,
            failures: failed.count,
            next_eligible_unix_ms: failed.hold_end(config),
        })
    }

    /// [`Self::take_withheld`] without the action, tests only (#486 ASLEEP-1's gates).
    #[cfg(test)]
    pub(crate) fn take_withheld_stop(&mut self, alias: &str) -> Option<WithheldStop> {
        self.take_withheld(alias).map(|(_, withheld)| withheld)
    }

    /// #486 ASLEEP-3 (register §1.512, ruling 1): when the hold of the unanswered wake of `alias`
    /// ends, once a check withheld the action (the warning's `next_eligible_unix_ms`); none
    /// otherwise.
    pub(crate) fn hold_end(&self, alias: &str) -> Option<u64> {
        self.instances
            .get(alias)?
            .unanswered
            .as_ref()?
            .hold_until_unix_ms
    }

    /// #486 ASLEEP-2 (register §1.506, ruling 3): the startup package of `alias` ran to its end
    /// (the host's startup claim says so): when the unanswered wake of `alias` is one after
    /// `close_app`, from now on it binds the close of that application until it is answered.
    /// Nothing for an instance with no such wake (a wake after `stop_emulator` binds only once its
    /// configured start started the emulator, [`Self::wake_started_emulator`]).
    pub(crate) fn wake_started_application(&mut self, alias: &str) {
        if let Some(wake) = self
            .instances
            .get_mut(alias)
            .and_then(|entry| entry.unanswered.as_mut())
            .filter(|wake| wake.action == IdleAction::CloseApp)
        {
            wake.started = true;
        }
    }

    /// #486 ASLEEP-1 (ruling 6): the configured start a wake of `alias` queued started its emulator
    /// (the host's autostart claim drove the Start): from now on the wake binds the stop of that
    /// emulator until it is answered. Nothing for an instance with no unanswered wake.
    pub(crate) fn wake_started_emulator(&mut self, alias: &str) {
        if let Some(wake) = self
            .instances
            .get_mut(alias)
            .and_then(|entry| entry.unanswered.as_mut())
        {
            wake.started = true;
        }
    }

    /// #486 ASLEEP-3 fix round 2 (register §1.512, ruling 4): whether the action the planner asked
    /// for on `alias` is the ordinary check's action on an instance the start restored closed
    /// (`act_on_restored`), judged with its readings left out: the host reads the latest plan on
    /// the action's key without them too ([`IdlePlan::without_reading`]). False once the action's
    /// end is reported.
    pub(crate) fn readings_apart(&self, alias: &str) -> bool {
        self.instances
            .get(alias)
            .is_some_and(|entry| entry.readings_apart)
    }

    /// #503 MEM-R (register §1.561; `contracts/emulator-control.md`, "Relief below the start
    /// gate"): whether relief may take the idle plan's stop on `alias` at `now_unix_ms`, with its
    /// idle keys in effect `config`, what it shows `view` and the scheduler's latest plan `plan`.
    /// The idle plan may stop its emulator ([`IdleView::may_stop_emulator`]) and no automatic
    /// start is held on it; and (fix round 1, ruling 3) what the idle check's own action asks
    /// ([`settled`], one function for both): nothing runs or is held on it (no lease, no queued
    /// request, no keyless work, no pause or blackout), it is active or rested (no action, rest or
    /// wake of its own under way, not idle already, not failed), its emulator runs, a plan counts
    /// the end of every run the policy dispatched on it and was made after the last check that
    /// found it in use, and no unanswered wake withholds the stop of its emulator. An instance no
    /// check has seen is active, as the check takes it. The gap to its next work is not asked:
    /// that is what relief overrides. EMU-HANG H2: nor while the hold of a failed idle stop of it
    /// lasts (relief's stop is that stop). Fix round 1 of relief's last resort (0.12.195): so is one
    /// asleep already whose emulator runs all the same ([`Self::relief_look`]), and an unanswered wake
    /// withholds relief's stop for its hold from the wake on ([`UnansweredWake::withholds_relief`]).
    pub(crate) fn may_relieve(
        &self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> bool {
        view.may_stop_emulator(config.action)
            && self.relief_look(alias, config, view, plan, now_unix_ms) == ReliefLook::Free
    }

    /// Relief's last resort (0.12.195, the owner's ruling of 12-27; `contracts/emulator-control.md`,
    /// "Relief below the start gate"): whether relief, with no emulator [`Self::may_relieve`] allows
    /// left to stop, may stop the one of `alias`, whose idle action in effect keeps it always on
    /// ([`IdleView::may_stop_always_on`]). Every other condition is that function's, asked of the
    /// same `view` and `plan`.
    pub(crate) fn may_relieve_always_on(
        &self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> bool {
        view.may_stop_always_on(config.action)
            && self.relief_look(alias, config, view, plan, now_unix_ms) == ReliefLook::Free
    }

    /// Relief, fix round 1: whether an unanswered wake alone keeps relief from `alias`, on either
    /// kind: every other condition of [`Self::may_relieve`] or [`Self::may_relieve_always_on`] holds.
    /// The host says it once for the wake ([`Self::take_relief_withheld`]).
    pub(crate) fn relief_withheld(
        &self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> bool {
        (view.may_stop_emulator(config.action) || view.may_stop_always_on(config.action))
            && self.relief_look(alias, config, view, plan, now_unix_ms) == ReliefLook::Withheld
    }

    /// Relief, fix round 1: the one record of the unanswered wake of `alias` that withholds relief's
    /// stop ([`Self::relief_withheld`]): why the wake came, the task it named and when it was queued,
    /// and when its hold ends for relief; none again for the same wake. It is apart from the check's
    /// own warning of that wake ([`Self::take_withheld`]), whose hold may start and end later.
    pub(crate) fn take_relief_withheld(&mut self, alias: &str) -> Option<(WithheldStop, u64)> {
        let wake = self.instances.get_mut(alias)?.unanswered.as_mut()?;
        if wake.relief_said {
            return None;
        }
        wake.relief_said = true;
        Some((wake.withheld.clone(), wake.relief_hold_end()))
    }

    /// Relief, fix round 1: what relief finds of `alias` at `now_unix_ms`, whatever its idle action in
    /// effect: the conditions of [`Self::may_relieve`] but the action's. An instance asleep with its
    /// emulator on ([`InstanceIdle::sleeps_with_emulator_on`]) is asked them as an active one is
    /// ([`settled`]), since nothing but its phase tells it from one.
    fn relief_look(
        &self,
        alias: &str,
        config: &IdleConfig,
        view: IdleView,
        plan: Option<IdlePlan>,
        now_unix_ms: u64,
    ) -> ReliefLook {
        let unseen = InstanceIdle::new(Phase::Active, false);
        let entry = self.instances.get(alias).unwrap_or(&unseen);
        if view.start_held || entry.stop_failure_holds(config, now_unix_ms) {
            return ReliefLook::Held;
        }
        let asleep = entry.sleeps_with_emulator_on().then(|| InstanceIdle {
            phase: Phase::Active,
            ..entry.clone()
        });
        if settled(asleep.as_ref().unwrap_or(entry), view, plan, now_unix_ms).is_err() {
            return ReliefLook::Held;
        }
        let withheld = entry
            .unanswered
            .as_ref()
            .is_some_and(|wake| wake.withholds_relief(now_unix_ms));
        if withheld {
            ReliefLook::Withheld
        } else {
            ReliefLook::Free
        }
    }

    /// Relief, fix round 1: the wake of relief's stop of `alias`, from the one its plan gives
    /// (`planned_unix_ms`, `stop_wake_at`): that one, but for an instance asleep already no later than
    /// the wake it owes, since a wake only ever moves earlier (one the start owes names no planned
    /// time, as `wake` reads it).
    pub(crate) fn relief_wake(&self, alias: &str, planned_unix_ms: Option<u64>) -> Option<u64> {
        let owed_unix_ms = self
            .instances
            .get(alias)
            .filter(|entry| !entry.owed_at_start)
            .and_then(|entry| match entry.phase {
                Phase::Idle {
                    wake_at_unix_ms, ..
                } => wake_at_unix_ms,
                _ => None,
            });
        earlier(owed_unix_ms, planned_unix_ms)
    }

    /// #503 MEM-R: relief takes the idle plan's stop on `alias`, which [`Self::may_relieve`]
    /// allowed: the instance is acting on `stop_emulator`, its wake `wake_at_unix_ms`, as after
    /// an action the check decided; the host reports the end as for one ([`Self::finished`],
    /// [`Self::abandoned`]). Whether it was taken (an instance acting or resting already, or asleep
    /// with its emulator known stopped, is not).
    pub(crate) fn relieve(&mut self, alias: &str, wake_at_unix_ms: Option<u64>) -> bool {
        self.take_stop(alias, wake_at_unix_ms, false)
    }

    /// Relief's last resort (0.12.195): [`Self::relieve`] of an instance
    /// [`Self::may_relieve_always_on`] allowed. Its sleep is marked: the idle action in effect, which
    /// never was the one taken, is no switch while it still keeps the emulator on (`wake`), so the
    /// instance sleeps until a wake of its own is due.
    pub(crate) fn relieve_always_on(&mut self, alias: &str, wake_at_unix_ms: Option<u64>) -> bool {
        self.take_stop(alias, wake_at_unix_ms, true)
    }

    /// [`Self::relieve`] and [`Self::relieve_always_on`] (`always_on`).
    fn take_stop(&mut self, alias: &str, wake_at_unix_ms: Option<u64>, always_on: bool) -> bool {
        let entry = self
            .instances
            .entry(alias.to_owned())
            .or_insert_with(|| InstanceIdle::new(Phase::Active, false));
        if !matches!(entry.phase, Phase::Active | Phase::Rested) && !entry.sleeps_with_emulator_on()
        {
            return false;
        }
        entry.relieved_from = Some(RelievedFrom {
            phase: entry.phase,
            owed_at_start: entry.owed_at_start,
            always_on_stop: entry.always_on_stop,
        });
        entry.phase = Phase::Acting {
            action: IdleAction::StopEmulator,
            wake_at_unix_ms,
        };
        // The wake is planned by this stop now, no more the start's.
        entry.owed_at_start = false;
        entry.readings_apart = false;
        entry.always_on_stop = always_on;
        true
    }

    /// #503 MEM-3 (register §1.573, ruling 3's fifth condition): whether relief's hand-off takes
    /// `alias` as it is: active or rested ([`Self::relieve`], then [`Self::finished`]), or woken
    /// after `stop_emulator` ([`Self::wake_held`], which leaves it owing that wake again). An
    /// instance no check has seen is active, as relief takes it. Any other phase is not taken: idle
    /// after either action, woken after `close_app` (`wake_held` would keep `close_app`, whose wake
    /// starts no emulator), failed, or an action or a rest of its own under way. It changes
    /// nothing.
    pub(crate) fn takes_relief_hand_off(&self, alias: &str) -> bool {
        self.instances.get(alias).is_none_or(|entry| {
            matches!(
                entry.phase,
                Phase::Active
                    | Phase::Rested
                    | Phase::Woken {
                        action: IdleAction::StopEmulator,
                        ..
                    }
            )
        })
    }

    /// #503 MEM-R: whether an action the planner asked for on `alias` (relief's stop among them)
    /// has not ended yet.
    pub(crate) fn acting(&self, alias: &str) -> bool {
        self.instances
            .get(alias)
            .is_some_and(|entry| matches!(entry.phase, Phase::Acting { .. }))
    }

    /// IDLE-1P (#405): the instances the idle action closed or is closing, by alias, each with
    /// its action and its wake in effect: what the Runtime keeps across a start. #405 O-2: a
    /// woken instance whose startup package has not run is still closed, `woken`, its wake the
    /// time it was woken.
    pub(crate) fn closed(&self) -> BTreeMap<String, KeptIdle> {
        self.instances
            .iter()
            .filter_map(|(alias, entry)| {
                let always_on = entry.always_on_stop;
                let kept = match entry.phase {
                    Phase::Acting {
                        action,
                        wake_at_unix_ms,
                    }
                    | Phase::Idle {
                        action,
                        wake_at_unix_ms,
                    } => KeptIdle {
                        action,
                        wake_at_unix_ms,
                        woken: false,
                        always_on,
                    },
                    Phase::Woken {
                        action,
                        woken_at_unix_ms,
                        ..
                    } => KeptIdle {
                        action,
                        wake_at_unix_ms: Some(woken_at_unix_ms),
                        woken: true,
                        always_on,
                    },
                    // IDLE-2: a resting or rested instance is open, never kept.
                    Phase::Active
                    | Phase::Failed
                    | Phase::Resting
                    | Phase::Rested
                    | Phase::Fronting => return None,
                };
                Some((alias.clone(), kept))
            })
            .collect()
    }

    /// #405 N-2: binds the planner to this start's anchor (`host.contained_settlement`, this
    /// start's start event sequence; none when the start has none), which every record of the
    /// closed instances names.
    pub(crate) fn bind_start(&mut self, start_anchor: Option<u64>) {
        self.start_anchor = start_anchor;
    }

    /// #405 N-2: the start anchor the closed instances are kept under; none before the start's
    /// restore bound one.
    pub(crate) const fn start_anchor(&self) -> Option<u64> {
        self.start_anchor
    }

    /// IDLE-1P: the closed instances (W2-B: and the queued startup packages) when they differ from
    /// the ones the host kept last (all of them before the first record); none when they do not.
    pub(crate) fn unkept(&self) -> Option<KeptState> {
        let state = KeptState {
            closed: self.closed(),
            startup_queued: self.startup_queued.clone(),
        };
        (self.kept.as_ref() != Some(&state)).then_some(state)
    }

    /// IDLE-1P: the host kept `state`.
    pub(crate) fn mark_kept(&mut self, state: KeptState) {
        self.kept = Some(state);
    }

    /// W2-B (0.12.26): whether the startup package of `alias` waits queued behind a scheduling
    /// pause (`queued`), as the host read it after an emulator start's hand-off or a start's
    /// re-queue; `false` too once its claim is granted or an emulator control cancelled it. A
    /// woken instance is never kept so (#405 O-2: its wake's record brings the startup package
    /// back). Whether what is kept changed.
    pub(crate) fn note_startup_queued(&mut self, alias: &str, queued: bool) -> bool {
        let woken = self
            .instances
            .get(alias)
            .is_some_and(|entry| matches!(entry.phase, Phase::Woken { .. }));
        if queued && !woken {
            self.startup_queued.insert(alias.to_owned())
        } else {
            self.startup_queued.remove(alias)
        }
    }

    /// Workflow #513 B1-3a: everything of `alias`, an instance removed while the Runtime runs, as a
    /// start of a configuration without it holds nothing of it: its idle state, a startup package
    /// kept queued and a rest's warning. Whether it held any idle state or queued package (what
    /// the host keeps changed).
    pub(crate) fn forget(&mut self, alias: &str) -> bool {
        let known = self.instances.remove(alias).is_some();
        let queued = self.startup_queued.remove(alias);
        self.rest_undeclared.remove(alias);
        known || queued
    }

    /// Since 0.12.201 (Workflow #513, an application between an emulator and a phone): `alias`, quiet, is on
    /// another kind of device. What a start restores of it stays, a sleep with its wake (its emulator, if
    /// that was what slept, may run or be gone: whether it was seen stopped is forgotten, as at a start) and
    /// a startup package kept queued; everything else the planner knew of it was of the device before.
    /// What the host keeps is as it was.
    pub(crate) fn device_changed(&mut self, alias: &str) {
        self.rest_undeclared.remove(alias);
        let Some(entry) = self.instances.get_mut(alias) else {
            return;
        };
        match entry.phase {
            Phase::Acting { .. } | Phase::Idle { .. } | Phase::Woken { .. } => {
                let always_on_stop = entry.always_on_stop;
                *entry = InstanceIdle::new(entry.phase, entry.owed_at_start);
                entry.always_on_stop = always_on_stop;
            }
            Phase::Active | Phase::Failed | Phase::Resting | Phase::Rested | Phase::Fronting => {
                self.instances.remove(alias);
            }
        }
    }

    /// W2-B: a start restores `alias` as an instance whose startup package waits queued behind a
    /// scheduling pause; the start queues it again.
    pub(crate) fn restore_startup_queued(&mut self, alias: &str) {
        self.startup_queued.insert(alias.to_owned());
    }

    /// W2-B: the instances whose startup package waits queued behind a scheduling pause.
    pub(crate) fn startup_queued(&self) -> Vec<String> {
        self.startup_queued.iter().cloned().collect()
    }

    /// IDLE-1P (#405): a start restores `alias` as idle after `kept.action`, owing its wake
    /// `kept.wake_at_unix_ms` (none: the first plan that shows a task gives it). An action in
    /// flight when the Runtime stopped, and an instance whose state the start does not know, are
    /// restored so too: what is left on them is not known, so they count as closed, never as
    /// open, and their wake brings them back through the startup package (the host restores the
    /// latter with its wake at the start's time, review N-1). #405 O-2: so is an instance woken
    /// before the stop whose startup package had not run (`kept.woken`): it owes its wake to the
    /// start. #486 ASLEEP-3 (register §1.512, ruling 3): a wake the start owes waits for the start's
    /// first plan and comes as a sleeping instance's does (a task due, a switched action, the plan's
    /// own time; a reading alone never); the time it was woken is kept in the record, never a planned
    /// wake.
    pub(crate) fn restore(&mut self, alias: &str, kept: KeptIdle) {
        let mut entry = InstanceIdle::new(
            Phase::Idle {
                action: kept.action,
                wake_at_unix_ms: kept.wake_at_unix_ms,
            },
            // #484 IDLE-W2: a woken instance's wake is owed to the start.
            kept.woken,
        );
        entry.always_on_stop = kept.always_on;
        self.instances.insert(alias.to_owned(), entry);
    }

    /// Review N-1, #484 IDLE-W2: a start that does not know what the idle action left restores
    /// `alias` as closed after `action`, owing its wake at the start's time `at_unix_ms`, a wake
    /// the start owes ([`IdleWakeCause::OwedAtStart`]). #486 ASLEEP-3 (register §1.512, ruling 3):
    /// that time is what the record keeps; the wake itself comes as a restored woken instance's
    /// ([`Self::restore`]).
    pub(crate) fn restore_owed(&mut self, alias: &str, action: IdleAction, at_unix_ms: u64) {
        self.instances.insert(
            alias.to_owned(),
            InstanceIdle::new(
                Phase::Idle {
                    action,
                    wake_at_unix_ms: Some(at_unix_ms),
                },
                true,
            ),
        );
    }

    /// #484 IDLE-W2: why the instance's wake was queued, while it is woken (its wake's claims hold
    /// it); none otherwise. The host reads it as it queues the wake.
    pub(crate) fn woken_by(&self, alias: &str) -> Option<IdleWakeCause> {
        match self.instances.get(alias)?.phase {
            Phase::Woken { cause, .. } => Some(cause),
            _ => None,
        }
    }

    /// The wake in effect of an idle instance (the one planned at the action, or an earlier one a
    /// later plan gave); none when it is not idle or no wake is planned.
    #[cfg(test)]
    pub(crate) fn planned_wake(&self, alias: &str) -> Option<u64> {
        match self.instances.get(alias)?.phase {
            Phase::Idle {
                wake_at_unix_ms, ..
            } => wake_at_unix_ms,
            _ => None,
        }
    }

    /// IDLE-2, tests: whether the instance rested in its current idle stretch.
    #[cfg(test)]
    pub(crate) fn rested(&self, alias: &str) -> bool {
        self.instances
            .get(alias)
            .is_some_and(|entry| matches!(entry.phase, Phase::Rested))
    }

    /// Workflow #526 rest plan, tests: the instance's phase, in its debug form, and when a check
    /// last found it in use; none before its first check.
    #[cfg(test)]
    pub(crate) fn phase_for_test(&self, alias: &str) -> Option<(String, Option<u64>)> {
        self.instances
            .get(alias)
            .map(|entry| (format!("{:?}", entry.phase), entry.in_use_at_unix_ms))
    }
}

/// An active instance's check: the action, when every condition holds. IDLE-2: under `auto` the
/// tier by the gap; `rested`, the instance rested in this idle stretch, so a rest is not taken
/// again (a higher tier is). Workflow #526 A1: under `return_home` the rest alone, from its
/// threshold on, never again in the stretch. Workflow #526 A2: on a handset `return_home` alone,
/// and a handset that may not rest then gives the stretch up instead. Workflow #526 A3a: of a
/// device group of several only the member in front ([`settled`]), on its device's plan.
///
/// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): no step is the word of
/// what held the instance, one per way of deciding none ([`IdleHold`]), or none when there is
/// nothing to say (no idle action, an action that cannot work, a wake to be answered, the stretch's
/// rest taken already); the steps are those of before.
fn decide(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    view: IdleView,
    plan: Option<IdlePlan>,
    now_unix_ms: u64,
    rested: bool,
) -> Result<IdleStep, Option<IdleHold>> {
    let action = config.action;
    if action == IdleAction::None {
        return Err(None);
    }
    // Fail Loud: an action that cannot bring the instance back never runs, and says so once.
    // IDLE-2: `auto` on an instance that cannot be brought back says so once too, and may still
    // rest (a rest needs no way back).
    if let Some(missing) = view.missing(action) {
        if entry.unsupported.map(IdleAction::as_str) != Some(action.as_str()) {
            entry.unsupported = Some(action);
            return Ok(IdleStep::Unsupported { action, missing });
        }
        if !matches!(action, IdleAction::Auto(_)) {
            return Err(None);
        }
    }
    // Workflow #526 A2: on a handset `return_home` alone acts; every other action leaves it as it
    // was (`close_app`, the default, would stop its application).
    if view.handset.is_some() && !matches!(action, IdleAction::ReturnHome(_)) {
        return Err(Some(IdleHold::DeviceCannotRest));
    }
    // #503 MEM-R fix round 1 (register §1.561, ruling 3): what relief's stop asks of the instance
    // too, in one place ([`settled`]); its callers have already left out an instance in use or in
    // another phase, so this reads as before.
    let Settled {
        plan,
        stop_withheld,
    } = settled(entry, view, plan, now_unix_ms)?;
    // A task due, or a reading due at the evaluation's time (`IdlePlan::work_due`, the two apart).
    if plan.due_now {
        return Err(Some(IdleHold::TaskDue));
    }
    if plan.work_due() {
        return Err(Some(IdleHold::ReadingDue));
    }
    // The gap to the instance's next work, its next task or reading (none: no work planned).
    let gap_ms = plan
        .next_work_unix_ms()
        .map(|due| due.saturating_sub(now_unix_ms));
    let action = match action {
        // IDLE-2: one tier by the gap, directly, no higher than the instance can take.
        IdleAction::Auto(gaps) => {
            let mut tier = auto_tier(gaps, config.min_gap_ms, gap_ms, view.auto_cap())
                .ok_or(Some(IdleHold::NextWorkClose))?;
            // #486 ASLEEP-1 (ruling 6): below the emulator's stop while a wake that started it is
            // unanswered (#486 ASLEEP-3: and its hold has not passed); the lighter tiers stay as
            // they are.
            if tier == Tier::StopEmulator && withhold_stop(entry, stop_withheld, now_unix_ms) {
                tier = Tier::CloseApp;
            }
            // #486 ASLEEP-2 (ruling 3): below the application's close, to the rest at most, while
            // a wake that started the application is unanswered.
            if tier == Tier::CloseApp && withhold_close(entry, now_unix_ms) {
                tier = Tier::Rest;
            }
            match tier {
                Tier::Rest => {
                    return take_rest(
                        entry,
                        config,
                        plan,
                        now_unix_ms,
                        rested,
                        gaps.return_home_min_gap_ms,
                    );
                }
                Tier::CloseApp => IdleAction::CloseApp,
                Tier::StopEmulator => IdleAction::StopEmulator,
            }
        }
        // Workflow #526 A1: `auto`'s rest alone, from its threshold on, however far the next work
        // is or with none; never a higher tier.
        IdleAction::ReturnHome(return_home_min_gap_ms) => {
            if gap_ms.is_some_and(|gap| gap < return_home_min_gap_ms) {
                return Err(Some(IdleHold::NextWorkClose));
            }
            // Workflow #526 standby: still on the screen its standby package left it on, it has
            // nothing to do, whatever a handset's screen reads now.
            if !rested && rests_already(entry, now_unix_ms) {
                return Err(None);
            }
            // Workflow #526 A2: a handset that may not rest as its rest is decided gives this idle
            // stretch up: no rest, nothing recorded, none later in the stretch. Workflow #526 rest
            // withheld: the stretch's watch keeps why.
            if view.handset == Some(HandsetRest::Unready) {
                entry.phase = Phase::Rested;
                entry.standby.left_on = None;
                entry.rest_watch.forgone = true;
                return Err(Some(IdleHold::HandsetUnready));
            }
            return take_rest(
                entry,
                config,
                plan,
                now_unix_ms,
                rested,
                return_home_min_gap_ms,
            );
        }
        // A task or a reading within the minimum gap keeps the instance as it is.
        action => {
            if gap_ms.is_some_and(|gap| gap < config.min_gap_ms) {
                return Err(Some(IdleHold::NextWorkClose));
            }
            // #486 ASLEEP-1 (ruling 6): no stop of an emulator a wake started while that wake is
            // unanswered (#486 ASLEEP-3: and its hold has not passed). Its own record says so.
            if action == IdleAction::StopEmulator
                && withhold_stop(entry, stop_withheld, now_unix_ms)
            {
                return Err(None);
            }
            // #486 ASLEEP-2 (ruling 3): no close of an application a wake started while that wake
            // is unanswered.
            if action == IdleAction::CloseApp && withhold_close(entry, now_unix_ms) {
                return Err(None);
            }
            action
        }
    };
    // EMU-HANG H2: no action while the hold of a failed idle stop of the instance lasts.
    if failed_stop_withholds(entry, config, now_unix_ms, action.as_str()) {
        return Err(Some(IdleHold::FailedStopHold));
    }
    // IDLE-1P: the wake is planned for the next task alone; a reading never sets it.
    let next_due_unix_ms = plan.next_wake_unix_ms;
    let wake_at_unix_ms =
        next_due_unix_ms.map(|due| due.saturating_sub(config.wake_lead_ms(action)));
    entry.phase = Phase::Acting {
        action,
        wake_at_unix_ms,
    };
    // Relief's last resort: this sleep is the idle action's own.
    entry.always_on_stop = false;
    Ok(IdleStep::Act {
        action,
        next_due_unix_ms,
        wake_at_unix_ms,
    })
}

/// IDLE-2: the rest at home, `auto`'s first tier (Workflow #526 A1: and `return_home`'s only step),
/// its run bounded by `within_ms`, for the plan `plan` read at `now_unix_ms`: none when the
/// instance rested in this idle stretch (`rested`) or (EMU-HANG H2) while the hold of a failed idle
/// stop of it lasts; otherwise the instance is resting until the host reports the rest's end.
/// Workflow #526 rest withheld: none's word ([`decide`]): nothing to say of a stretch rested, but
/// `handset_unready` for one a handset gave up.
fn take_rest(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    plan: IdlePlan,
    now_unix_ms: u64,
    rested: bool,
    within_ms: u64,
) -> Result<IdleStep, Option<IdleHold>> {
    if rested {
        return Err(entry.rest_watch.forgone.then_some(IdleHold::HandsetUnready));
    }
    // Workflow #526 standby: under `auto` too.
    if rests_already(entry, now_unix_ms) {
        return Err(None);
    }
    // EMU-HANG H2: no rest either while a failed idle stop's hold lasts.
    if failed_stop_withholds(entry, config, now_unix_ms, REST_IDLE_ACTION) {
        return Err(Some(IdleHold::FailedStopHold));
    }
    entry.phase = Phase::Resting;
    // Workflow #526 standby: what the rest runs, which the host reads ([`IdlePlanner::resting_on`]).
    entry.standby.resting_on = entry.standby.wanted(now_unix_ms).map(str::to_owned);
    Ok(IdleStep::Rest {
        next_due_unix_ms: plan.next_wake_unix_ms,
        within_ms,
    })
}

/// Workflow #526 standby: whether the instance `entry`, about to rest at `now_unix_ms`, is still
/// where its standby package left it (`StandbyWatch::stands`): it is then rested as it is, with no
/// step and nothing to say. Never for an instance that rests at home, whose game has its own
/// screens to move away from.
fn rests_already(entry: &mut InstanceIdle, now_unix_ms: u64) -> bool {
    if !entry.standby.stands(now_unix_ms) {
        return false;
    }
    entry.phase = Phase::Rested;
    entry.rest_watch.decided = true;
    true
}

/// #503 MEM-R fix round 1 (register §1.561, ruling 3): what the idle check's action ([`decide`])
/// and relief's stop ([`IdlePlanner::may_relieve`]) both ask of an instance before either looks
/// at its gap, in one place, so that a condition added here holds for both: nothing holds it in
/// use (no lease, no queued request, no keyless work); it is active or rested (no action, rest or
/// wake of its own under way, not idle, not failed); no pause or blackout holds it; its emulator
/// runs (Workflow #526 A2: or it is a handset, [`IdleView::runs`]); (Workflow #526 A3a) a member of
/// a device group of several is the one whose device's rest is its own ([`MemberRest::InFront`]);
/// and a plan was made after its work settled. A plan made before does not know what follows
/// that work: IDLE-3 (#447), for the runs the policy dispatched, a plan whose evaluation did not
/// count the end of each of them (`run_uncounted`), whatever time it was evaluated at; for other
/// work, one evaluated before the last check that found the instance in use. Then the plan, and
/// whether an unanswered wake withholds the stop of its emulator at `now_unix_ms`
/// ([`UnansweredWake::withholds_stop`]); none when a condition fails. It changes nothing.
///
/// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): a condition that fails
/// answers its word ([`IdleHold`]), in the order of before: a pause (the host's reading of what it
/// is, [`IdleView::held_by`]), a stopped emulator, a member not the device's to rest (the host's
/// reading likewise; Workflow #526 rest quiet: no word on a front the Runtime left down), no plan, a
/// run not counted, a plan made before the last work. Work and the phases the check deals with
/// first answer no word: the check never reaches them here.
fn settled(
    entry: &InstanceIdle,
    view: IdleView,
    plan: Option<IdlePlan>,
    now_unix_ms: u64,
) -> Result<Settled, Option<IdleHold>> {
    if view.in_use() || !matches!(entry.phase, Phase::Active | Phase::Rested) {
        return Err(None);
    }
    if view.paused {
        return Err(Some(view.held_by.unwrap_or(IdleHold::Paused)));
    }
    if !view.runs() {
        return Err(Some(IdleHold::EmulatorOff));
    }
    match view.member {
        Some(MemberRest::Withheld) => {
            return Err(Some(view.held_by.unwrap_or(IdleHold::OtherInFront)));
        }
        // Workflow #526 rest quiet: nothing to rest on a front the Runtime left down.
        Some(MemberRest::Down) => return Err(None),
        Some(MemberRest::InFront) | None => {}
    }
    let Some(plan) = plan else {
        return Err(Some(IdleHold::NoPlan));
    };
    if view.run_uncounted {
        return Err(Some(IdleHold::RunUncounted));
    }
    if entry
        .in_use_at_unix_ms
        .is_some_and(|at| plan.evaluated_at_unix_ms < at)
    {
        return Err(Some(IdleHold::PlanOutdated));
    }
    Ok(Settled {
        plan,
        stop_withheld: entry
            .unanswered
            .as_ref()
            .is_some_and(|wake| wake.withholds_stop(now_unix_ms)),
    })
}

/// Relief, fix round 1: what relief finds of one instance ([`IdlePlanner::relief_look`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ReliefLook {
    /// Something runs or is held on it, its emulator is off, no plan counts its last work, or a
    /// failed stop's hold lasts.
    Held,
    /// Free, but for an unanswered wake whose hold for relief has not passed.
    Withheld,
    /// Its emulator may be stopped.
    Free,
}

/// #503 MEM-R fix round 1: what [`settled`] answers for an instance that meets its conditions.
#[derive(Debug, Clone, Copy)]
struct Settled {
    /// The plan both judge by.
    plan: IdlePlan,
    /// An unanswered wake withholds the stop of the instance's emulator now.
    stop_withheld: bool,
}

/// #486 ASLEEP-1 (ruling 6): whether the check at `now_unix_ms` withholds the stop of the instance's
/// emulator, which the unanswered wake of `entry` started (`stop_withheld`, as [`settled`] read it at
/// the start of the same check); when it does, the wake's one warning is due, unless it was said
/// already. #486 ASLEEP-3 (register §1.512, ruling 1): the first time, the wake's hold starts; once
/// it has passed the wake withholds nothing.
fn withhold_stop(entry: &mut InstanceIdle, stop_withheld: bool, now_unix_ms: u64) -> bool {
    if stop_withheld && let Some(wake) = entry.unanswered.as_mut() {
        wake.withhold(now_unix_ms);
    }
    stop_withheld
}

/// EMU-HANG H2: whether the check at `now_unix_ms` under `config` holds back `action` (the idle
/// action it would take, or `return_home` for a rest) because the hold of a failed idle stop of
/// `entry` lasts; the first time for that failure, its one record is due, naming `action`.
fn failed_stop_withholds(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    now_unix_ms: u64,
    action: &'static str,
) -> bool {
    if !entry.stop_failure_holds(config, now_unix_ms) {
        return false;
    }
    if let Some(failed) = entry.failed_stops.as_mut()
        && failed.warning == StopWarning::Unsaid
    {
        failed.warning = StopWarning::Due;
        failed.withheld = Some(action);
    }
    true
}

/// #486 ASLEEP-2 (register §1.506, ruling 3): whether the check at `now_unix_ms` withholds the close
/// of the instance's application, which the unanswered wake of `entry` after `close_app` started
/// (its startup package ran to its end); when it does, the wake's one warning is due, unless it was
/// said already. A wake after `stop_emulator` withholds no close (ASLEEP-1's `auto` cap). #486
/// ASLEEP-3 (ruling 1): its hold as for the stop.
fn withhold_close(entry: &mut InstanceIdle, now_unix_ms: u64) -> bool {
    let Some(wake) = entry.unanswered.as_mut().filter(|wake| {
        wake.started && wake.action == IdleAction::CloseApp && !wake.hold_passed(now_unix_ms)
    }) else {
        return false;
    };
    wake.withhold(now_unix_ms);
    true
}

/// #486 ASLEEP-3 (register §1.512, ruling 3): the ordinary check of an instance the start restored
/// closed after `stop_emulator`, owing its wake, whose emulator in fact runs and for which no wake
/// came: the action of an active instance's check ([`decide`]), with no startup package first.
/// Taken, the instance is acting and owes the start nothing more; not taken (a gap too short, a
/// pause, no plan that counts its last work), it stays closed as it was, owing its wake, and only
/// the one warning of an action it cannot take passes (a rest is no step on an instance whose
/// application the start does not know). Fix round 2 (ruling 4): its readings are left out of the
/// judgement (a reading alone keeps the instance neither awake nor closed with its emulator
/// running), and of the check on the action's key ([`IdlePlanner::readings_apart`]).
fn act_on_restored(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    view: IdleView,
    plan: Option<IdlePlan>,
    now_unix_ms: u64,
) -> Option<IdleStep> {
    let closed = entry.phase;
    entry.phase = Phase::Active;
    let tasks_alone = plan.map(IdlePlan::without_reading);
    // Workflow #526 rest withheld: the word of no step is not read here (the instance is closed).
    let step = decide(entry, config, view, tasks_alone, now_unix_ms, false).ok();
    if matches!(step, Some(IdleStep::Act { .. })) {
        entry.owed_at_start = false;
        entry.readings_apart = true;
        return step;
    }
    entry.phase = closed;
    step.filter(|step| matches!(step, IdleStep::Unsupported { .. }))
}

/// #503 IDLE-AWAKE (0.12.113): an instance asleep after `action` (`stop_emulator`), owing the wake
/// `wake_at_unix_ms`, which its check at `now_unix_ms` finds awake (its emulator, known stopped in
/// this sleep, runs again as the Runtime's registry shows it, its wake not owed to the start): it
/// is active again, owes no wake (so it is no longer kept, nor held stopped), and counts as in use
/// at this check, so an action waits for a plan made after it and is decided as on any active
/// instance, its wake from that plan. Nothing is queued; whatever started the emulator is not
/// undone.
fn turn_awake(
    entry: &mut InstanceIdle,
    action: IdleAction,
    wake_at_unix_ms: Option<u64>,
    now_unix_ms: u64,
) -> IdleStep {
    entry.phase = Phase::Active;
    entry.in_use_at_unix_ms = Some(now_unix_ms);
    IdleStep::Awake {
        action,
        wake_at_unix_ms,
    }
}

/// #486 ASLEEP-1 (ruling 6) and ASLEEP-2 (ruling 3): whether a wake after `action` that queues
/// `work` is kept unanswered: one that starts the emulator with its configured start in effect
/// (`view.emulator_wakeable`), or one after `close_app` that queues the startup package
/// (`view.app_wakeable`).
fn binds_wake(action: IdleAction, work: &[WakeWork], view: IdleView) -> bool {
    if work.contains(&WakeWork::EmulatorStart) {
        view.emulator_wakeable
    } else {
        action == IdleAction::CloseApp && view.app_wakeable
    }
}

/// An idle instance's check, held or not: the wake, when it is due; `current_unix_ms` is the wake
/// in effect. Otherwise the instance stays idle with the same wake or an earlier one. IDLE-1P: only
/// the plan's tasks count here; its fact-refresh reading neither wakes the instance nor moves the
/// wake. PAUSE-AUTO (0.12.34): a due wake whose work starts the emulator while the view's
/// `start_held` is not queued; the instance stays idle with its wake ([`IdleStep::WakeHeld`]).
/// IDLE-2: under `auto` the action is switched only when `auto` no longer allows the tier taken
/// on the instance ([`IdleView::auto_allows`]), so the configured word `auto` beside a kept
/// `close_app` or `stop_emulator` is no switch. Relief's last resort (0.12.195): nor is an action
/// that keeps the emulator on ([`keeps_always_on`]) after relief stopped it all the same
/// (`InstanceIdle::always_on_stop`). #486 ASLEEP-3 (register §1.512, ruling 3): for an
/// instance owing its wake to the start, `current_unix_ms` (the start's time, or the time it was
/// woken before the start) is no planned wake: its wake is the plan's, as a sleeping instance's, or
/// at once for a task due or a switched action. Fix round 1 (ruling 1): a reading alone wakes it no
/// more than a sleeping instance, whatever readings wait (IDLE-1P's rule).
fn wake(
    entry: &mut InstanceIdle,
    config: &IdleConfig,
    action: IdleAction,
    current_unix_ms: Option<u64>,
    plan: Option<IdlePlan>,
    now_unix_ms: u64,
    view: IdleView,
) -> Option<IdleStep> {
    let start_held = view.start_held;
    let lead_ms = config.wake_lead_ms(action);
    let current_unix_ms = current_unix_ms.filter(|_| !entry.owed_at_start);
    let from_plan = plan
        .and_then(|plan| plan.next_due_unix_ms())
        .map(|due| due.saturating_sub(lead_ms));
    // A wake only ever moves earlier.
    let wake_at_unix_ms = match (current_unix_ms, from_plan) {
        (Some(current), Some(from_plan)) => Some(current.min(from_plan)),
        (at, None) | (None, at) => at,
    };
    let due_now = plan.is_some_and(|plan| plan.due_now);
    let switched = match config.action {
        IdleAction::Auto(_) => !view.auto_allows(action),
        // Relief's last resort (0.12.195): relief took this stop under an action that keeps the
        // emulator on, so such an action in effect is what it was, not a switch. Since 0.12.201 not on a
        // phone, whose emulator is none of its: it has nothing relief could have stopped.
        configured
            if entry.always_on_stop && keeps_always_on(configured) && view.handset.is_none() =>
        {
            false
        }
        configured => configured != action,
    };
    if switched || due_now || wake_at_unix_ms.is_some_and(|at| at <= now_unix_ms) {
        let work = wake_work_on(action, view);
        // PAUSE-AUTO: a wake that would start the emulator waits, owed, for the start to be free.
        if start_held && work.contains(&WakeWork::EmulatorStart) {
            entry.phase = Phase::Idle {
                action,
                wake_at_unix_ms,
            };
            return Some(IdleStep::WakeHeld);
        }
        // #484 IDLE-W2: why, the first that holds.
        let cause = if due_now {
            IdleWakeCause::TaskDue
        } else if switched {
            IdleWakeCause::ActionChanged
        } else if entry.owed_at_start {
            IdleWakeCause::OwedAtStart
        } else {
            IdleWakeCause::PlannedTimeReached
        };
        entry.owed_at_start = false;
        // #405 O-2: closed and woken until the wake's claims, its startup package's run among
        // them, have ended.
        entry.phase = Phase::Woken {
            action,
            woken_at_unix_ms: now_unix_ms,
            cause,
        };
        // The wake's claims hold the instance next: an action waits for a plan made after them.
        entry.in_use_at_unix_ms = Some(now_unix_ms);
        return Some(IdleStep::Wake { action, work });
    }
    entry.phase = Phase::Idle {
        action,
        wake_at_unix_ms,
    };
    None
}
