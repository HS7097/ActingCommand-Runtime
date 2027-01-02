// SPDX-License-Identifier: AGPL-3.0-only

//! IDLE-1 (Alice's ruling 41 of 10-24: when an instance has no task, close the game inside the
//! emulator, and the startup package relaunches it when a task is due; her ruling of 10-25:
//! 「没有任务的时候直接关闭模拟器……任务结束或者接下来一段时间比如30分钟内没有任务的时候关闭应用程序」, two
//! options of one function; Workflow #386 comment 6393646823; IDLE-2, the owed wake): the host
//! side of the idle action.
//!
//! - **When.** At every policy cycle, right after its evaluation and before actingd admits its
//!   dispatches, and at every lease sweep, the idle check reads, for every registered physical
//!   instance, its idle keys in effect (`idle.*`, the instance's own or the section's), what it
//!   shows (its lease, its queue, a keyless hold of its admission guard, the scheduling pauses
//!   and a #403 fence through its routine gate, its emulator state, its startup package and
//!   configured emulator start) and the scheduler's latest plan for it: the latest evaluation's
//!   not-run explanation (`PolicyHost::schedule_explanation`, the evaluator's own due candidates
//!   and next wake of the instance; no other estimate). IDLE-3 (#447, register §1.332): with the
//!   plan, under the same policy guard, whether it counts the end of every run the policy
//!   dispatched on the instance (`PolicyHost::idle_runs_counted`: as its evaluation read its
//!   inputs no dispatch of the instance was open, from its intent to its completion, and none has
//!   been opened since); an action or a rest is decided only on a plan that does
//!   (`IdleView::run_uncounted`), whichever check reads it, the cycle's or the sweep's. The pure
//!   planner (`crate::idle_action`) decides; this module carries its steps out. Nothing here
//!   blocks the policy cycle: the action runs on the instance's worker, the wake only queues
//!   claims.
//! - **The action** runs on an emulator-control claim of the instance's key (no new claim kind,
//!   as #411 A38's recheck reuses the self-check claim), which no dispatch can pass. On the key
//!   the instance is checked once more: a pause or a queued request that came meanwhile leaves it
//!   alone, and so (IDLE-3) does the scheduler's latest plan read again by the same rule
//!   (`idle_action::stands_on_key`): one that does not count the end of every run the policy
//!   dispatched on the instance, or that shows work due or closer than the gap the step is taken
//!   from. `close_app` reads the application id the game's standard pack root declares for the
//!   instance's server (`<standard_packs.root>/<game>/applications.json`,
//!   `servers.<server>.application_id`; no game word in the code), checks that it is the
//!   instance's assigned application (the read-only foreground query), and stops it through the
//!   existing application lifecycle path on the claim's key (`command.received`,
//!   `command.validated`, `application.intent`, `application.completed`), as the ladder's
//!   application-restart rung does. `stop_emulator` is an emulator Stop on the claim's key
//!   through the existing emulator-control path (the fence on the key, the retained session's
//!   close, the provider Stop through the configured or internal control, never `api`, the
//!   endpoint back to pending), so the next start finds no dead retained session.
//! - **The wake** at the next due time minus the action's wake lead, or at once for an earlier
//!   due task (a fact-refresh reading too) or a switched action. IDLE-WG (0.12.27): a due task is
//!   one that could be dispatched now; one a blackout or a closed activity window holds back
//!   (also behind a pause or a claim on the instance's key, such as a resume's reconnect) wakes
//!   nothing before those gates let it through. After `close_app` the startup
//!   package is queued (`startup_package_scheduled`); after `stop_emulator` the configured
//!   emulator start (emu-watch's autostart claim, with its `emulator_autostart_queued`), whose
//!   start hands the key to the startup package as every configured start does. Queued at the
//!   cycle, the wake's claim holds the instance before the cycle's dispatch is admitted. An
//!   instance the action left owes its wake until it is queued: what holds it in between (a
//!   claim, a queued request, its admission guard held by the emulator watch's status read or a
//!   keyless observe, the action's own claim) neither cancels the wake nor lets the action run
//!   again before it, and a wake due while the instance is held is queued all the same, its
//!   claims waiting behind the holder. While an instance's emulator is held stopped, the
//!   emulator watch does not start it again. PAUSE-AUTO (0.12.34, Alice's ruling 117 A): the
//!   exception is a wake after `stop_emulator`, whose first work starts the emulator: while an
//!   automatic start may not start it (`automatic_start_hold`: the instance's own scheduling
//!   pause, in any stage, or, #480 PG-1, the global pause) the wake is not queued, the instance
//!   stays closed owing it, and one `emulator_autostart_skipped` (`skip_reason` `instance_paused`
//!   or `global_paused`, `idle_action` `stop_emulator`) per pause revision says so; a wake whose
//!   configured start meets the hold on
//!   its key starts nothing and is owed again (`withhold_idle_wake`). The first check after the
//!   resume queues it. A `close_app` wake (its startup package alone) is unchanged. Workflow #429
//!   R-3 (register §1.272): the configured emulator start is the instance's `start_emulator` in
//!   effect, read at the wake (and by its claim once more on its key): off, the wake starts
//!   nothing and queues nothing, one `emulator_autostart_skipped` (`skip_reason`
//!   `start_emulator_off`, `idle_action` `stop_emulator`) says so, and the woken instance is active
//!   again once it is free, its emulator left as it is.
//! - **Records.** One `instance_idle_action` record per action and per wake (`operation`
//!   `run_idle_action` or `queue_idle_wake`, `idle_action` naming the action), a
//!   `device_state_observed` record under the instance and the same report line. #484 IDLE-W2
//!   (0.12.75): a wake's record says why it came (`idle_wake_cause`: `task_due` with the due task's
//!   `task_id`, `action_changed`, `owed_at_start`, `planned_time_reached`), and a task is due only
//!   when it can be dispatched now: one a pause or a held key defers while a later gate (a spent
//!   budget, a backoff, the activity interval among them) would hold it back wakes nothing, so an
//!   evaluation inside the action's own claim, a client's run or a start's preparation no longer
//!   wakes the application the action just closed. #486 ASLEEP-3 (0.12.79, register §1.512,
//!   ruling 2): the one `instance_idle_stop_withheld` of a wake no scheduled run answered says when
//!   its hold ends (`next_eligible_unix_ms`: from the first check that withheld the action, the
//!   larger of twice the wake lead in effect and 10 minutes, doubled for each consecutive unanswered
//!   wake of the instance before it, at most two hours); the action taken after it is an ordinary
//!   `instance_idle_action`. An instance
//!   whose action in effect cannot bring it back (no startup package, or for `stop_emulator` no
//!   configured emulator start) never acts and gets one `instance_idle_action_unsupported`
//!   warning (`member` naming what it lacks) per action in effect, not a silent skip.
//! - **Awake again** (#503 IDLE-AWAKE, 0.12.113; production 0.12.111 on 12-01: a person started
//!   the emulator of an instance asleep after `stop_emulator` through the Runtime, and its planned
//!   wake later ran the startup package against the open game, which failed as a cold start). An
//!   instance asleep after `stop_emulator`, its wake not owed to the start, whose emulator the
//!   planner knows stopped in this sleep (the action's own stop, or a check that read it not
//!   running) and the registry now shows on with its endpoint bound (what the check reads as
//!   `emulator_on`) is turned awake by the check: one `instance_idle_action` (`operation`
//!   `check_idle_instances`, `idle_action` `stop_emulator`, `idle_wake_cause` `emulator_running`,
//!   `at_unix_ms` the wake it no longer owes), nothing queued, a pause or not, and its row leaves
//!   `host.idle_state`, so a restart does not bring the sleep back. The next check takes its action
//!   by the plan as on any active instance. An instance a start restored asleep whose emulator no
//!   check has read stopped since (one started outside the Runtime while it was down reads running
//!   at the start) is as before.
//! - **Blackouts** (Workflow #386 SR-4a3, `scheduling-blackout.md`, "Complete silence"): a
//!   blackout that covers the instance holds its action as a scheduling pause does, so the
//!   Runtime closes or stops nothing inside it. A wake due inside it queues its claims as usual;
//!   the routine gate holds the startup package and the configured emulator start until the
//!   blackout's end, when the sweep's pump grants them.
//! - **Fail loud, one instance (#419).** A failed close or stop is recorded (the existing
//!   failure records, or `runtime.failed` with the failure) and goes through the one decision
//!   point (`contain_failure`), so it fails only this instance's action. Only a failure that is
//!   the Runtime's as a whole latches it. What the planner is told (`IdleEnd`):
//!   - a `close_app` that failed before its stop request (the declared application, the check
//!     that it is the assigned one, the foreground query, the request itself) and every failed
//!     `stop_emulator` were not performed: the instance is left as it is, no wake follows, and
//!     its next due task goes through the normal path (a stopped emulator is started again by
//!     the emulator watch);
//!   - a `close_app` whose stop request failed (`application_control` or after it) may have
//!     closed the application, so it is indeterminate: the instance owes its wake as after a
//!     close that succeeded, and no `instance_idle_action` record says the action ran.
//!   - EMU-HANG H1 (0.12.139; the coordinator's rulings of 12-06): a `stop_emulator` whose
//!     readiness wait expired waits for the old emulator to exit as a restart's Stop does, the
//!     instance's one own emulator process ended at the bound (`drive_idle_stop`); read stopped,
//!     it is done. H2: one not performed holds the instance's idle actions, and relief's stop of
//!     it, back for a hold counted from its end (`IdlePlanner::finished_at`: the larger of twice
//!     the `stop_emulator` wake lead in effect and 10 minutes, doubled for each idle stop of the
//!     instance that failed in a row before it, at most two hours; a stop done ends the streak).
//!     The first check it holds back records `instance_idle_held_after_failed_stop` once
//!     (`idle_action` the action held back, `attempts` the failed stops in a row,
//!     `next_eligible_unix_ms` the hold's end); the instance stays usable meanwhile.
//! - **Across a start** (IDLE-1P, #405; 10-27: a restart at 17:32 forgot a game closed since 14:35
//!   and its 17:54 wake, and the 18:01 task met the closed game): every change of the closed
//!   instances is recorded as the runtime fact `host.idle_state`, tagged so the next start loads
//!   it, and the start restores the planner from it before any instance is prepared, as the
//!   scheduling pauses are restored (`HostShared::restore_idle_state`). A closed instance whose
//!   wake has come, or whose plan shows a task due, is woken at the start's first check; one the
//!   start knows nothing about is restored as closed, never as open, and so is every instance
//!   when the record names another start than the last one that completed its settlement
//!   (review M-2: an older build ran in between and its idle action was not recorded); such an
//!   instance owes its wake at the start, so the first check wakes it once (review N-1). #405
//!   N-2 (0.12.25): the record names the start anchor (`host.contained_settlement`, the start
//!   event sequence of the start that wrote it), not the latest owner, so an owner that ran no
//!   Runtime start to its settlement in between (an offline ledger maintenance, a deploy's
//!   ledger check, a start that failed before its settlement) leaves it current. #405 O-2
//!   (0.12.25): a woken instance stays in the record, closed and woken, until its startup
//!   package has run, so a restart while the startup package waits queued in memory (behind a
//!   pause or a deploy's hold) wakes it again. The configured emulator start at start leaves an
//!   emulator the action holds stopped to its wake. #486 ASLEEP-3 (0.12.79, register §1.512,
//!   ruling 3; production v0.12.78 on 11-22: a deploy's start restored an instance closed whose
//!   emulator in fact ran, and its first check woke it for a task its pack's closed schedule held
//!   back): a wake the start owes (restored woken, or with no usable record) waits for the start's
//!   first plan and comes as a sleeping instance's (a task the evaluation, judged with every gate
//!   the dispatch applies, counts due; a switched action; the plan's own time), never at the time
//!   the start owed it at, and (fix round 1) never for a reading alone. One restored after
//!   `stop_emulator` whose emulator in fact runs, and for which no wake comes, gets the ordinary
//!   check's action (its emulator stopped, with its wake from the plan) with no startup package
//!   first.
//! - **A startup package queued behind a pause** (W2-B, 0.12.26; review W1-6 M1): the same record
//!   keeps each instance whose startup package an emulator start (an operator's `start` /
//!   `restart`, or a configured start) queued behind a scheduling pause, from the hand-off until
//!   its claim is granted or an emulator control cancels it (`keep_startup_package`,
//!   `forget_startup_package`). A Runtime stop drops that claim (`lease.queue_disconnected`); the
//!   next start restores the record and, after the daemon-start preparation, queues the package
//!   again behind the restored pause (`requeue_startup_packages_on_start`), so it runs once after
//!   the resume.
//! - **The scheduler's fact refresh** (IDLE-1P): the closed instances are an input of every
//!   evaluation (`HostShared::idle_closed_for_policy`); a reading of one waits for its next wake
//!   unless a task that needs it is due, and the plan the check reads keeps the reading apart
//!   from the tasks, so a reading alone never wakes a closed game.
//! - **`auto`** (IDLE-2, 0.12.54; Alice's words of 11-11: 「根据任务间隔时间自动选择是关闭模拟器还是关闭应用还是
//!   回到主页面」; the coordinator's rulings on Workflow #386, comment 6787682270): the planner takes one
//!   tier by the gap to the instance's next work (`crate::idle_action`). `close_app` and
//!   `stop_emulator` are the actions above; the record and `host.idle_state` name the tier taken,
//!   never `auto`. A rest runs the return-home package the game's standard pack declares for the
//!   instance's server (`bundle.json`'s maintenance entry whose `uses` holds `return_home`, the
//!   registry read the ladder and the prerequisite chain use; the game and the server are the
//!   instance's policy identity's, as `close_app`'s application is) as a host run of its own on the
//!   idle action's claim (`carry_out_idle_rest`), once per idle stretch: its failure is the host
//!   run's record, enters no ladder, owes no wake and is not tried again before work; a game that
//!   declares none for the server rests nothing and is warned once per start and instance. A
//!   start that cannot read what the action left restores an `auto` instance closed after the
//!   highest tier it can take.
//! - **`return_home`** (Workflow #526 A1, `actingd-config` revision 57): `auto`'s rest alone, by
//!   the same claim, run and records, from `idle.return_home_min_gap_ms` on however far the next
//!   task is or with none. It closes and stops nothing, so an instance under it is no sleeper of
//!   the policy (`idle_sleepers_for_policy`, as `none`), the ladder rung never stops its emulator and
//!   relief only as its last resort (0.12.195, `relief_pick`), and a start that cannot read what the
//!   action left restores nothing closed for it.
//!   Since 0.12.180 (the coordinator's ruling of 12-20; production: a device whose members all
//!   name it
//!   never rested, its plan's next wake always a regenerating pool's next step, closer than the
//!   threshold) the plan its rest is decided by is read as a sleeper's (`idle_resters_for_policy`):
//!   on it, and on every other member of its device of several, a decision a gate without a time
//!   holds and one whose wake is only such a step name no wake
//!   (`schedule_explanation::IdleDraft::add`); the evaluator still reads it as `none`, never
//!   asleep. Since 0.12.181 (idle plan first slice, the coordinator's ruling of 12-20) that plan
//!   is read as a sleeper's in full: a later position that names no time holds a candidate back
//!   with no wake there too (#486 ASLEEP-3 and ASLEEP-4), a decision a cooldown defers wakes at the
//!   cooldown's end, and `auto` without its startup package, which can only rest, is read so as
//!   well. A rest or an action whose payload ends
//!   without telling the planner its end (an error or a panic its worker contains) is told for it,
//!   as not performed (`end_untold_idle_action`), so the instance is not left resting or acting.
//! - **A handset** (Workflow #526 A2): a handset alone on its device rests under `return_home` as
//!   an emulator's instance does, "it may rest" standing for "its emulator running": it is bound,
//!   no device-link or device-state hold holds it, its stored self-check passes, no fence holds it,
//!   and an Android handset's screen is known awake (`HostShared::screen_known_awake`), all read
//!   from memory (`handset_rest`, under `return_home` alone; an alias the execution resolves no
//!   more may not rest). One that may not as its rest is decided, or again on the rest's key,
//!   gives the idle stretch up: nothing is sent to it and nothing recorded. The rest's own run
//!   wakes nothing, dismisses no keyguard and holds nothing, under any `device_state` setting
//!   (`ContainedRunControl`'s idle-rest mark): a screen its start gate finds dark ends it
//!   `device_asleep`, one on a keyguard `device_locked`, and the stretch counts as rested.
//!   `close_app`, `auto` and `stop_emulator` leave a handset as they did.
//! - **A device group of several** (Workflow #526 A3a, `actingd-config` revision 58;
//!   `contracts/device-group.md`, "Device-level actions", row 3): its members name `none` or
//!   `return_home`, and the device rests by one member: the one the host holds in front of it
//!   (`HostShared::device_fronts`), by its own action (under `none` nothing, and no other member
//!   rests in its place), on the plans of every member of the device read together under the
//!   check's policy guard (`idle_action::device_plan`: any member's work due or closer than the
//!   threshold, or a plan that does not count a member's last run, keeps the device from resting;
//!   the rest's next due time is the device's earliest). It rests when no member of the device is
//!   fenced or held by a player; its own pause or blackout holds it as on any instance, another
//!   member's pause does not (fix round 1: nor is that member's plan read, `plan_aliases`, whose
//!   work waits for its pause and not for the device), and a person's wait of any member holds
//!   every member as before. A device with none known in front rests nothing: nothing is read from
//!   the device and nothing is recorded (`member_rest`). The member in front of a handset device is
//!   read for its handset rest as a handset alone is. On the rest's key all of it is read again,
//!   the plans of the same members by the same reading included (`idle_step_stands`); a rest that
//!   holds the device's key keeps every other member's work waiting in the device's queue, as
//!   every claim of the device does.
//! - **A rest withheld** (Workflow #526 rest withheld, 0.12.181; the coordinator's ruling of 12-20;
//!   production: a device set to `return_home` never rested, and nothing said why). Under an idle
//!   action that rests the instance (`return_home`, or `auto` with no startup package), once it has
//!   been free for `idle.return_home_min_gap_ms` since its idle stretch began and the check decided
//!   no rest, one `instance_idle_rest_withheld` (warning, `operation` `check_idle_instances`) names
//!   what held it (`idle_hold`, the planner's word), once per stretch and again when the word
//!   changes. The check reads, for that record alone, what pauses the instance (`idle_pause_hold`)
//!   and what withholds its device's rest from a member (`member_rest_held`), and names the member
//!   a word is about (`idle_hold_alias`: the member in front, a member held or fenced, the member
//!   whose plan holds the device, `idle_action::plan_holder`) and the task due (`task_id`). A device
//!   of several records once, under the member `rest_told_by_other` leaves it to. Nothing it reads
//!   decides a step. Since 0.12.188 it names why the task or the reading due was not dispatched
//!   (`gate_code`).
//! - **Another member that can run nothing** (Workflow #526 rest undispatchable, 0.12.188; the
//!   coordinator's ruling of 12-26). The plan of another member whose every task the latest
//!   evaluation held for its instance's sake (`schedule_explanation::IdleNotRun::undispatchable`:
//!   unavailable, blocked at its entry, no activity profile) is left out of the device's as a paused
//!   member's is, at the check and on the rest's key alike. Before, its condition-triggered tasks
//!   and its reading counted due with no time to let them through, and kept the device from resting
//!   for as long as that lasted. The member in front's own plan is always read, and so is another's
//!   before the first evaluation or while the latest does not count its last run. Once the latest
//!   evaluation read on the key no longer holds the member so and counts work of it due, the rest is
//!   given up there.
//! - **When a withheld rest says nothing** (Workflow #526 rest quiet, 0.12.189; the coordinator's
//!   ruling of 12-26; nothing of whether anything rests changes). A device whose front the Runtime
//!   left down (`switch::DeviceFront::Down`: it stopped the application in front, or a switch failed
//!   after its stops) has nothing to rest: nothing rests on it, as before, and nothing is recorded,
//!   until a switch or a start puts a member in front again (`MemberRest::Down`) or (fix round 1) a
//!   switch read what is in front and was then refused, or a scheduling pause ends, after either of
//!   which the front is not known. One whose front is not known, as after a start of the Runtime,
//!   still says `front_unknown`. And a task or (fix round 1) a reading due on plans whose evaluation
//!   selected work of the device (`IdleNotRun::selected`), whose dispatch takes the device next, says
//!   nothing yet (`IdleView::work_selected`): only once the device has stayed free with work selected
//!   for `idle.return_home_min_gap_ms`, whatever its admission answered meanwhile, does it say
//!   `task_due` or `reading_due`; and (fix round 2) once it has, the `run_uncounted` and
//!   `plan_outdated` read between two such evaluations say nothing. One due with nothing of the
//!   device selected is recorded as before.
//! - **The standby package** (Workflow #526 standby, `actingd-config` revision 68;
//!   `contracts/runtime-config.md`, "The standby package"). An instance whose configuration names
//!   `idle.standby_package` rests by that package wherever it would rest at home: the check tells
//!   the planner which it is and how often the device was acted on (`IdlePlanner::designate`), and
//!   the rest's claim runs it (`carry_out_standby`) as a host run of its own kind
//!   (`HostPackageRun::IdleStandby`), recorded `instance_idle_action` with `idle_action` `standby`
//!   and the `package_id`. The conditions, the key's second look, the deadline and the one rest per
//!   stretch are the rest's own. One that may not be a standby package any more sends nothing; it,
//!   and one whose run did not complete, is set aside: one `instance_idle_standby_set_aside`, and
//!   the next check rests the instance at home. One whose run a person's pause stopped is not.
//!   Without the key nothing here reads or records anything else than before.
//! - **The member a device rests on** (Workflow #526 rest here, `actingd-config` revision 70;
//!   `contracts/device-group.md`, "The member the device rests on"). A device of several told to rest on
//!   one member (`idle.rest_device_here`) is moved to it once it has been in no one's use for that
//!   member's `idle.return_home_min_gap_ms` with no work of the device closer than its
//!   `idle.min_gap_ms` (`IdlePlanner::rest_here`): on an idle action's claim of that member, read again
//!   on the key, the member in front is stopped and this one's startup package run
//!   (`HostShared::switch_to_rest`), recorded `instance_idle_action` with `idle_action` `rest_here`;
//!   its next check rests it by its own action. Nothing moves while the member in front is paused or
//!   in a blackout, this one is paused, waits for a person, is in a blackout, cannot be dispatched on
//!   or, a handset, may not rest, a member is held by a player or fenced, or what is in front is not
//!   known (`rest_here_front`). A switch that left the device as it was, somebody using it, is one
//!   `instance_idle_rest_withheld` (`run_idle_action`); a failed one is recorded with its own code and
//!   set aside, one `instance_idle_rest_here_set_aside`. Fix round 1 (the independent review): nor does
//!   it move while the member waits for its client's update or a maintenance; the quiet time is held to
//!   again on the key, and a pause once more before the stop (`rest_switch_held`); a screen found dark
//!   or locked there is set aside as a failure is and said once; and a member stopped by a move that
//!   then failed is started again, once (`carry_out_rest_back`), `instance_idle_rest_here_not_back`
//!   when it does not come back, since nothing in front keeps a handset's screen on. Fix round 3 (the
//!   second review): a member a move asked to stop is always brought back or said not to be, however
//!   the move ended and whatever acted on the device meanwhile, after a move tried again from the
//!   front a move before it left down too; and three failed moves in one idle stretch give the move up
//!   until the device's next work (`MOVES_FAILED_PER_STRETCH`). Without the key nothing here reads the
//!   device or records anything else than before.

use super::contained_task::StartAnchors;
use super::emulator_watch::{SkippedStart, WatchSkipReason, start_skip_outcome};
use super::failure_scope::Contained;
use super::host_claims::{HostClaimWork, HostKey};
use super::input::ApplicationKey;
use super::lease::HostClaim;
use super::resource_fence::UnconfirmedResources;
use super::startup_package::{HostPackageRun, PendingStartupPackage};
use super::switch::{DeviceFront, LeftAlone, RestFrom, RestSwitched};
use super::*;
use crate::codes::{
    ConfigHostLocation, HostCode, HostLocation, IdleCode, IdleHold, IdleLocation, IdleWakeCause,
    ReliefCause,
};
use crate::error::spelled;
use crate::idle_action::{
    FailedStopHold, HandsetRest, HereFront, HereSetAside, IdleEnd, IdlePlan, IdlePlanner,
    IdleRequirement, IdleStep, IdleView, KeptIdle, KeptState, MemberRest, REST_DECLARATION_MEMBER,
    REST_IDLE_ACTION, RestHere, RestWithheld, StandbySetAside, WakeWork, WithheldStop,
};
use crate::schedule_explanation::IdleNotRun;
use actingcommand_contract::codes::SanitizationCode;
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{EmulatorRunningState, InstanceStandby, OwnerEpoch};
use actingcommand_device::DeviceResourceQuiescence;
use actingcommand_execution_kernel::{StandbyProblem, StandbyRefusal};
use actingcommand_runtime_config::IdleAction;

/// The root file of a game's standard pack that declares its application per server.
const APPLICATIONS_FILE: &str = "applications.json";
/// How often the lease sweep runs the idle check between policy cycles (a wake's timer). Every
/// policy cycle runs it too.
const IDLE_SWEEP_INTERVAL_MS: u64 = 1_000;
/// Workflow #526 standby read: how long a status that asks for the standbys waits for the idle
/// planner, which an idle check holds while it records: a tenth of the 5 s in which a client gives a
/// request up (`RuntimeClientConfig`), so that a slow ledger costs it this member alone.
const STANDBY_READ_WAIT: Duration = Duration::from_millis(500);
/// How often it tries again meanwhile.
const STANDBY_READ_POLL: Duration = Duration::from_millis(5);
/// Workflow #526 standby: the `idle_action` of a rest on the standby package.
const STANDBY_IDLE_ACTION: &str = "standby";
/// Workflow #526 rest here: the `idle_action` of a device moved to the member it is told to rest on.
const HERE_IDLE_ACTION: &str = "rest_here";
/// Workflow #526 rest here, fix round 1: the `idle_action` of the member a failed move had stopped,
/// started again.
const BACK_IDLE_ACTION: &str = "rest_here_back";
/// IDLE-1P (#405): the runtime fact (scope Runtime, a record list, tagged so a start loads it)
/// that keeps the instances the idle action closed or is closing. Its first row names the writer,
/// `start_anchor` alone (#405 N-2: the start event sequence of the start that wrote it, as
/// `host.contained_settlement` names it; review M-2 named the owner epoch); every further row is
/// one instance, `instance_alias`, `action` (`close_app` or `stop_emulator`), when one is planned
/// `wake_at_unix_ms`, and #405 O-2 `woken` (true) for an instance woken whose startup package has
/// not run, its wake then the time it was woken; relief's last resort (0.12.195): `always_on` (true)
/// for one relief stopped though its idle action keeps its emulator on (`KeptIdle::always_on`).
/// W2-B (0.12.26): after them, one row per instance
/// whose startup package an emulator start queued behind a scheduling pause, `instance_alias` and
/// `startup_package_queued` (true) alone. The idle planner's changes record it; a start restores
/// the planner from it when the last start that completed its settlement wrote it, and records it
/// again.
const IDLE_STATE_FACT_KEY: &str = "host.idle_state";
/// The member of a `host.idle_state` writer row.
const KEPT_ANCHOR: &str = "start_anchor";
/// The members of a `host.idle_state` instance row.
const KEPT_ALIAS: &str = "instance_alias";
const KEPT_ACTION: &str = "action";
const KEPT_WAKE: &str = "wake_at_unix_ms";
const KEPT_WOKEN: &str = "woken";
const KEPT_ALWAYS_ON: &str = "always_on";
/// W2-B: the member of a `host.idle_state` row of a startup package queued behind a pause.
const KEPT_STARTUP_QUEUED: &str = "startup_package_queued";

/// What one idle claim carries out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IdleWork {
    /// `close_app` or `stop_emulator` (the tier `auto` took, or the action configured).
    Act(IdleAction),
    /// IDLE-2: a rest at home: the game's declared return-home package runs once, its response
    /// deadline `within_ms` (`idle.return_home_min_gap_ms` in effect, at most a task's longest),
    /// so it ends before the instance's next task is due.
    Rest { within_ms: u64 },
    /// Workflow #526 rest here: the move of the instance's device of several to it, which the device
    /// is told to rest on: what the check found in front (`from`), and since when the device had been
    /// in no one's use then, with how often it had been acted on (`worked`). Fix round 3: from a front
    /// left down, the member a move before it had stopped (`stopped`).
    RestHere {
        from: HereFront,
        since_unix_ms: u64,
        worked: u64,
        stopped: Option<InstanceId>,
    },
    /// Workflow #526 rest here, fix round 1: the instance, which a move of its device to `moved_to` had
    /// stopped before it failed, started again; `since_unix_ms` as the move had it, `worked` as the
    /// move's failure found it.
    RestBack {
        moved_to: InstanceId,
        since_unix_ms: u64,
        worked: u64,
    },
}

/// One instance's idle action, run on its worker under its emulator-control claim.
pub(super) struct PendingIdleAction {
    pub(super) instance_id: InstanceId,
    pub(super) instance_alias: String,
    work: IdleWork,
    next_due_unix_ms: Option<u64>,
    wake_at_unix_ms: Option<u64>,
    /// IDLE-3 (#447): the gap the step is taken from (`idle_action::action_min_gap_ms`; a rest's
    /// `idle.return_home_min_gap_ms`), which the latest plan is held to again on the key.
    min_gap_ms: u64,
    /// #486 ASLEEP-3 fix round 2 (register §1.512, ruling 4): the ordinary check's action on an
    /// instance the start restored closed, which the latest plan is held to on the key with its
    /// reading left out, as it was decided (`IdlePlanner::readings_apart`).
    readings_apart: bool,
    /// Workflow #526 standby: the standby package the rest runs, as the check decided it; none for
    /// a rest at home and for every action.
    standby: Option<String>,
    /// The game and the server the instance's policy identity names, when one does.
    identity: Option<(String, String)>,
    /// Shared by the claim's request and the action's own requests.
    causation_id: actingcommand_contract::IssuedCausationId,
    /// #503 MEM-R (register §1.561): the stop is relief's, with what it read and why it chose the
    /// instance; none for every action the idle check decides.
    relief: Option<super::emulator_relief::ReliefStop>,
    /// Workflow #526 rest plan (0.12.180): set once the payload has told the idle planner its end
    /// (`end_idle_action`); the instance's worker reads it when the payload ended otherwise
    /// ([`IdleEndWatch`]).
    end_told: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl PendingIdleAction {
    /// Workflow #526 rest plan (0.12.180): what the instance's worker keeps of this payload before
    /// it runs it, so that a payload that ended with an error or a panic before it told the idle
    /// planner its end is told for it (`HostShared::end_untold_idle_action`).
    pub(super) fn end_watch(&self) -> IdleEndWatch {
        IdleEndWatch {
            instance_id: self.instance_id,
            alias: self.instance_alias.clone(),
            standby: self.standby.is_some(),
            moves_here: matches!(self.work, IdleWork::RestHere { .. }),
            told: std::sync::Arc::clone(&self.end_told),
        }
    }
}

/// Workflow #526 rest plan (0.12.180): one idle action's or rest's payload as its worker watches it:
/// the instance, and whether the payload told the idle planner its end.
#[derive(Debug, Clone)]
pub(super) struct IdleEndWatch {
    instance_id: InstanceId,
    alias: String,
    /// Workflow #526 standby: the payload is a rest on the instance's standby package.
    standby: bool,
    /// Workflow #526 rest here: the payload moves the instance's device to it.
    moves_here: bool,
    told: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// #503 MEM-R (register §1.561): where an instance relief may stop stands in relief's order,
/// smallest first: (relief's last resort, 0.12.195) every one its idle action may stop before one
/// whose idle action keeps its emulator on (`always_on`), whether either is awake or (fix round 1)
/// asleep with its emulator on; of either, one blocked at its entry (`idle`
/// false) before an idle one, the longest-blocked first, then the one whose next due time is farthest
/// (`nearness`, `u64::MAX` less that time; `0` when none is planned, the farthest); by alias at last,
/// so the choice is the same every time.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ReliefOrder {
    always_on: bool,
    idle: bool,
    blocked_since_unix_ms: u64,
    nearness: u64,
    alias: String,
}

/// #503 MEM-R: the instance relief chooses so far, with what its stop needs.
struct ReliefCandidate {
    order: ReliefOrder,
    instance_id: InstanceId,
    config: actingcommand_runtime_config::IdleConfig,
    plan: IdlePlan,
    cause: ReliefCause,
}

/// Relief, fix round 1 (0.12.195): an instance only an unanswered wake keeps relief from
/// (`IdlePlanner::relief_withheld`), with why relief would have chosen it (`cause`, `always_on` for
/// one of the last resort).
struct ReliefWithheld {
    instance_id: InstanceId,
    alias: String,
    cause: ReliefCause,
}

/// IDLE-1P (#405): the start anchor that wrote a `host.idle_state` record (#405 N-2) and what it
/// keeps: the closed instances by alias and (W2-B) the instances whose startup package waits
/// queued behind a pause; none when the record is not of the shape this build writes (not the
/// Runtime's own record list, no writer row first, a row without its alias, an action other than
/// `close_app` or `stop_emulator`, a wake, a `woken` or an `always_on` of another type, a woken row
/// without its wake, a startup row with another member or not `true`).
fn kept_idle(record: &RuntimeFactRecord) -> Option<(u64, KeptState)> {
    if record.source != OriginModule::Runtime {
        return None;
    }
    let ContractFactValue::RecordList(rows) = &record.value else {
        return None;
    };
    // #405 N-2: the writer row first, naming the start anchor of the start that wrote it.
    let (writer, rows) = rows.split_first()?;
    let writer = match writer.get(KEPT_ANCHOR) {
        Some(FactScalar::Integer(anchor)) if writer.len() == 1 => u64::try_from(*anchor).ok()?,
        _ => return None,
    };
    let mut kept = BTreeMap::new();
    let mut startup_queued = BTreeSet::new();
    for row in rows {
        let Some(FactScalar::String(alias)) = row.get(KEPT_ALIAS) else {
            return None;
        };
        // W2-B: a startup package queued behind a pause names the instance and itself alone.
        if let Some(queued) = row.get(KEPT_STARTUP_QUEUED) {
            if row.len() != 2 || *queued != FactScalar::Boolean(true) {
                return None;
            }
            startup_queued.insert(alias.clone());
            continue;
        }
        let Some(FactScalar::String(token)) = row.get(KEPT_ACTION) else {
            return None;
        };
        let action = [IdleAction::CloseApp, IdleAction::StopEmulator]
            .into_iter()
            .find(|action| action.as_str() == token.as_str())?;
        let wake_at_unix_ms = match row.get(KEPT_WAKE) {
            None => None,
            Some(FactScalar::TimestampMs(at)) => Some(*at),
            Some(_) => return None,
        };
        // #405 O-2: a woken instance's row names the time it was woken as its wake.
        let woken = match row.get(KEPT_WOKEN) {
            None => false,
            Some(FactScalar::Boolean(woken)) => *woken,
            Some(_) => return None,
        };
        if woken && wake_at_unix_ms.is_none() {
            return None;
        }
        // Relief's last resort: none on every other row, and on a row an older build wrote.
        let always_on = match row.get(KEPT_ALWAYS_ON) {
            None => false,
            Some(FactScalar::Boolean(always_on)) => *always_on,
            Some(_) => return None,
        };
        kept.insert(
            alias.clone(),
            KeptIdle {
                action,
                wake_at_unix_ms,
                woken,
                always_on,
            },
        );
    }
    Some((
        writer,
        KeptState {
            closed: kept,
            startup_queued,
        },
    ))
}

/// `instance_idle_action` for `alias` and the tier `idle_action` (`close_app`, `stop_emulator`;
/// IDLE-2: a rest's `return_home`) at `operation`.
fn idle_outcome(
    alias: &str,
    idle_action: &'static str,
    operation: IdleLocation,
    next_due_unix_ms: Option<u64>,
    wake_at_unix_ms: Option<u64>,
) -> Outcome {
    let outcome = Outcome::new(IdleCode::Taken)
        .operation(operation)
        .alias(alias)
        .idle_action(idle_action);
    let outcome = match next_due_unix_ms {
        Some(due) => outcome.next_occurrence_unix_ms(due),
        None => outcome,
    };
    match wake_at_unix_ms {
        Some(at) => outcome.at_unix_ms(at),
        None => outcome,
    }
}

/// #484 IDLE-W2 (register §1.488): a wake's `instance_idle_action` (`queue_idle_wake`) for `alias`
/// after `action`, with why it was queued (`idle_wake_cause`) and, for a task due, the task it is
/// for (`task_id`, a catalog task's id, nothing of an account).
fn wake_outcome(
    alias: &str,
    action: IdleAction,
    cause: Option<IdleWakeCause>,
    due_task: Option<&str>,
) -> Outcome {
    let outcome = idle_outcome(alias, action.as_str(), IdleLocation::Wake, None, None);
    let Some(cause) = cause else {
        return outcome;
    };
    let outcome = outcome.idle_wake_cause(cause);
    match due_task.filter(|_| cause == IdleWakeCause::TaskDue) {
        Some(task_id) => outcome.task_id(task_id),
        None => outcome,
    }
}

/// #503 IDLE-AWAKE (0.12.113): the `instance_idle_action` (`check_idle_instances`) of `alias`,
/// asleep after `action` (`stop_emulator`), which the check found awake (`idle_wake_cause`
/// `emulator_running`: its emulator runs as the Runtime's registry shows it): `at_unix_ms`, the
/// wake it no longer owes, when one was planned. Nothing is queued with it.
fn awake_outcome(alias: &str, action: IdleAction, wake_at_unix_ms: Option<u64>) -> Outcome {
    idle_outcome(
        alias,
        action.as_str(),
        IdleLocation::Check,
        None,
        wake_at_unix_ms,
    )
    .idle_wake_cause(IdleWakeCause::EmulatorRunning)
}

/// #486 ASLEEP-1 (register §1.497, ruling 6): `instance_idle_stop_withheld` for `alias`, the
/// warning of a wake (`withheld`: why it came, the task it named, when it was queued) after which
/// the idle check did not stop the instance's emulator again, no scheduled run having been
/// admitted on the instance since. #486 ASLEEP-2 (register §1.506, ruling 3): `action`, the action
/// the wake brought the instance back from and the check did not take again (`stop_emulator`, or
/// `close_app`). #486 ASLEEP-3 (register §1.512, ruling 2): `hold_end`, when the hold of the wake
/// ends and the check takes that action again (`next_eligible_unix_ms`).
fn withheld_stop_outcome(
    alias: &str,
    action: IdleAction,
    withheld: &WithheldStop,
    hold_end: Option<u64>,
) -> Outcome {
    let outcome = Outcome::new(IdleCode::StopWithheld)
        .operation(IdleLocation::Check)
        .alias(alias)
        .idle_action(action.as_str())
        .idle_wake_cause(withheld.cause)
        .at_unix_ms(withheld.woken_at_unix_ms);
    let outcome = match hold_end {
        Some(at) => outcome.next_eligible_unix_ms(at),
        None => outcome,
    };
    match withheld.task_id.as_deref() {
        Some(task_id) => outcome.task_id(task_id),
        None => outcome,
    }
}

/// Relief, fix round 1 (0.12.195): the same `instance_idle_stop_withheld` for `alias` when it is
/// relief the wake kept from its emulator: told where relief judges a sample (`operation`
/// `sample_performance`), with why relief would have chosen the instance (`relief_cause`, which the
/// check's own warning never carries) and `hold_end`, from which relief may stop it
/// (`IdlePlanner::take_relief_withheld`).
fn relief_withheld_outcome(
    alias: &str,
    withheld: &WithheldStop,
    hold_end: u64,
    cause: ReliefCause,
) -> Outcome {
    withheld_stop_outcome(alias, IdleAction::StopEmulator, withheld, Some(hold_end))
        .operation(HostLocation::SamplePerformance)
        .relief_cause(cause)
}

/// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20):
/// `instance_idle_rest_withheld` for `alias`, whose idle action in effect `action` rests it and
/// which the check did not rest though it had been free long enough: what held it
/// (`withheld.hold`, `idle_hold`), when its idle stretch began (`at_unix_ms`), the plan's next work
/// (`next_occurrence_unix_ms`), the member of its device of several the word names
/// (`idle_hold_alias`), the task due (`task_id`) and (0.12.188) the code the task or the reading due
/// waits with (`gate_code`), when there are. Workflow #526 rest here: told at `operation`, the check,
/// or the idle action of a device that was to move to `alias` and was left as it was.
fn rest_withheld_outcome(
    alias: &str,
    operation: IdleLocation,
    action: IdleAction,
    withheld: &RestWithheld,
    member: Option<&str>,
    task_id: Option<&str>,
    gate: Option<Code>,
) -> Outcome {
    let outcome = Outcome::new(IdleCode::RestWithheld)
        .operation(operation)
        .alias(alias)
        .idle_action(action.as_str())
        .idle_hold(withheld.hold)
        .at_unix_ms(withheld.since_unix_ms);
    let outcome = match member {
        Some(member) => outcome.idle_hold_alias(member),
        None => outcome,
    };
    let outcome = match task_id {
        Some(task_id) => outcome.task_id(task_id),
        None => outcome,
    };
    let outcome = match gate {
        Some(gate) => outcome.gate_code(gate),
        None => outcome,
    };
    match withheld.next_occurrence_unix_ms {
        Some(at) => outcome.next_occurrence_unix_ms(at),
        None => outcome,
    }
}

/// Workflow #526 rest withheld: what withholds the rest of a device of several from one of its
/// members (`HostShared::member_rest_held`): the word, and the member it names (none while no
/// member is known in front).
type MemberHeld = (IdleHold, Option<String>);

/// Workflow #526 rest withheld: `HostShared::member_rest_held`'s answer: none for an instance alone
/// on its device; for a member of a device of several, whether the device's rest is its own, and
/// what withholds it when it is not.
type MemberRestHeld = Option<(MemberRest, Option<MemberHeld>)>;

/// Workflow #526 A3a: what the idle check reads of a member of a device group of several before the
/// planner's lock: the aliases whose plans its rest reads together (`HostShared::plan_aliases`),
/// whether the device's rest is its own now, and (Workflow #526 rest withheld) what withholds it
/// when it is not, and whether another member records the device's withheld rest.
struct MemberCheck {
    aliases: Vec<String>,
    rest: MemberRest,
    held: Option<MemberHeld>,
    told_by_other: bool,
}

/// Workflow #526 standby: how a rest on the standby package ended (`HostShared::carry_out_standby`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StandbyEnd {
    /// Its run completed: the instance is left on the package's last screen.
    Left,
    /// A person's pause stopped its run (`contained_task_paused`, which only that pause's drain
    /// sets): the package failed nothing.
    Paused,
    /// Its run did not complete, or it was not run.
    Failed,
}

/// Workflow #526 standby: `instance_idle_standby_set_aside` for `alias`, told at `operation`: the
/// standby package a rest did not complete on (`set_aside`: `package_id`, the failures in a row
/// `attempts`, and when it is tried again `next_eligible_unix_ms`) and why, `standby_problem`: the
/// rule `refusal` it breaks, with that rule's page or pool, or `run_failed`, whose run's own records
/// say the rest.
fn standby_set_aside_outcome(
    alias: &str,
    operation: IdleLocation,
    set_aside: &StandbySetAside,
    refusal: Option<&StandbyRefusal>,
) -> Outcome {
    let outcome = Outcome::new(IdleCode::StandbySetAside)
        .operation(operation)
        .alias(alias)
        .package_id(set_aside.package_id.clone())
        .attempts(set_aside.failures)
        .next_eligible_unix_ms(set_aside.next_eligible_unix_ms);
    match refusal {
        Some(refusal) => refusal.with_values(outcome, &set_aside.package_id),
        None => outcome.standby_problem(StandbyProblem::RunFailed),
    }
}

/// Workflow #526 rest here: how the idle check's switch ended (`HostShared::switch_to_rest`).
type RestSwitchEnd = RuntimeHostResult<Result<RestSwitched, RuntimeHostError>>;

/// Workflow #526 rest here: `instance_idle_rest_here_set_aside` for `alias`, told at `operation`: the
/// move of its device to it failed (`set_aside`: the failures in a row `attempts`, and when it is
/// tried again `next_eligible_unix_ms`); the failure's own record says why. Fix round 3: with how many
/// more may fail before the device's next work (`remaining_count`); at 0 it is given up until then, and
/// no time says when it is tried again.
fn here_set_aside_outcome(
    alias: &str,
    operation: IdleLocation,
    set_aside: HereSetAside,
) -> Outcome {
    let outcome = Outcome::new(IdleCode::RestHereSetAside)
        .operation(operation)
        .alias(alias)
        .attempts(set_aside.failures)
        .remaining_count(set_aside.left);
    match set_aside.next_eligible_unix_ms {
        Some(at) => outcome.next_eligible_unix_ms(at),
        None => outcome,
    }
}

/// EMU-HANG H2 (the coordinator's rulings of 12-06): `instance_idle_held_after_failed_stop` for
/// `alias`, the record of the hold of a failed idle stop (`held`): the action the check held back
/// (`idle_action`), the instance's idle stops that failed in a row (`attempts`) and when the hold
/// ends (`next_eligible_unix_ms`).
fn failed_stop_hold_outcome(alias: &str, held: FailedStopHold) -> Outcome {
    Outcome::new(IdleCode::HeldAfterFailedStop)
        .operation(IdleLocation::Check)
        .alias(alias)
        .idle_action(held.action)
        .attempts(held.failures)
        .next_eligible_unix_ms(held.next_eligible_unix_ms)
}

/// A failure of one instance's idle action, `code` at `operation`, with `detail` as its foreign
/// cause.
fn idle_error(
    code: HostCode,
    operation: IdleLocation,
    instance_id: InstanceId,
    detail: String,
) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(code, operation, RuntimeErrorCode::InvalidRequest)
        .with_native_detail(detail);
    error.lifecycle.instance_id = Some(instance_id);
    error
}

/// #479 APP-SYS: why [`declared_application_id`] gives no application; its text is the detail of
/// the idle action's `invalid_application_identity`, the text of before for a table without
/// `system_application_ids`.
#[derive(Debug)]
pub(crate) enum DeclaredApplicationMiss {
    /// `applications.json` does not read.
    Unreadable(std::io::Error),
    /// It is no JSON.
    NotJson(serde_json::Error),
    /// It declares no application of the server for the system, or the server's
    /// `system_application_ids` breaks its rules (with its place).
    Table(actingcommand_contract::DeclaredApplicationIssue),
}

impl std::fmt::Display for DeclaredApplicationMiss {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(error) => {
                write!(formatter, "{APPLICATIONS_FILE} does not read: {error}")
            }
            Self::NotJson(error) => write!(formatter, "{APPLICATIONS_FILE} is no JSON: {error}"),
            Self::Table(actingcommand_contract::DeclaredApplicationIssue::Undeclared) => write!(
                formatter,
                "{APPLICATIONS_FILE} declares no servers.<server>.application_id for the instance's server"
            ),
            Self::Table(actingcommand_contract::DeclaredApplicationIssue::Rows(issue)) => {
                write!(formatter, "{APPLICATIONS_FILE}: {issue}")
            }
        }
    }
}

/// #479 APP-SYS (`contracts/resource-declarations.md`, "The applications table"): the application
/// the game root `game_root`'s `applications.json` (a leading byte order mark skipped) declares for
/// the server `server` on the device system `system`, by the contract crate's one rule
/// (`server_application_id`: the system's row of `system_application_ids`, else
/// `application_id`); otherwise why not.
pub(crate) fn declared_application_id(
    game_root: &Path,
    server: &str,
    system: actingcommand_contract::DeviceSystem,
) -> Result<String, DeclaredApplicationMiss> {
    let bytes =
        fs::read(game_root.join(APPLICATIONS_FILE)).map_err(DeclaredApplicationMiss::Unreadable)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let value = serde_json::from_slice::<serde_json::Value>(bytes)
        .map_err(DeclaredApplicationMiss::NotJson)?;
    actingcommand_contract::server_application_id(&value, server, system)
        .map(str::to_owned)
        .map_err(DeclaredApplicationMiss::Table)
}

/// #503 MEM-R (register §1.561): the wake of the idle plan's stop relief takes, from the plan's
/// next due time `next_due_unix_ms` less the wake lead of `stop_emulator` in effect under `config`
/// (at once when that is now or has passed; none when no task wakes). #503 MEM-3 (register
/// §1.573): the ladder rung's hand-off plans its wake with this one function too.
fn stop_wake_at(
    config: &actingcommand_runtime_config::IdleConfig,
    next_due_unix_ms: Option<u64>,
) -> Option<u64> {
    next_due_unix_ms.map(|due| due.saturating_sub(config.wake_lead_ms(IdleAction::StopEmulator)))
}

/// #503 MEM-3: a failure of the rung's hand-off to cancel the instance's queued startup claims,
/// where the ladder can return a Runtime error only: one that poisons the Runtime is fatal.
fn hand_off_failure(failure: RequestFailure) -> RuntimeHostError {
    if failure.poison_runtime {
        (*failure.error).into_fatal()
    } else {
        *failure.error
    }
}

impl HostShared {
    /// The idle check of every registered physical instance now: at every policy cycle (after
    /// its evaluation) and, `from_sweep`, at most every second of the lease sweep, which skips
    /// it while the policy host is busy rather than wait for it. A step that fails for one
    /// instance is contained to it and the next instance goes on; only a failure the Runtime does
    /// not survive is the error.
    pub(super) fn check_idle_instances(&self, from_sweep: bool) -> RuntimeHostResult<()> {
        self.check_idle(from_sweep, None, None, None)
    }

    /// [`Self::check_idle_instances`]; `plans`, when given (tests), stand for the scheduler's
    /// latest plan of the instances they name, and an instance they leave out has none;
    /// `identities`, when given (tests, IDLE-2), stand for the game and the server the policy
    /// identities name, by alias; `due_tasks`, beside `plans` (tests, #484 IDLE-W2), for the task
    /// each plan counts due, by alias.
    fn check_idle(
        &self,
        from_sweep: bool,
        plans: Option<&BTreeMap<String, IdlePlan>>,
        identities: Option<&BTreeMap<String, (String, String)>>,
        due_tasks: Option<&BTreeMap<String, String>>,
    ) -> RuntimeHostResult<()> {
        if self.fatal.is_shutdown_requested() || self.lifecycle_draining()? {
            return Ok(());
        }
        if from_sweep {
            let now_ms = self.monotonic_ms()?;
            if !lock(&self.idle, IdleLocation::Check)?.sweep_due(now_ms, IDLE_SWEEP_INTERVAL_MS) {
                return Ok(());
            }
        }
        let identities = match identities {
            Some(given) => given.clone(),
            None => lock(&self.policy_inputs, IdleLocation::Check)?
                .as_ref()
                .map(|inputs| {
                    inputs
                        .instance_identities()
                        .map(|identity| {
                            (
                                identity.instance_id.to_owned(),
                                (identity.game_id.to_owned(), identity.server_id.to_owned()),
                            )
                        })
                        .collect::<BTreeMap<_, _>>()
                })
                .unwrap_or_default(),
        };
        // Workflow #479 F-2 fix round 1: an instance inert by design (a handset whose device
        // system has no backend in this build) has no idle action: none is planned for it. Since
        // 0.12.200 nor for one whose emulator the start did not resolve.
        let instances = lock(&self.registered_instances, IdleLocation::Check)?
            .values()
            .filter(|instance| {
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && !instance.inert()
            })
            .map(|instance| {
                (
                    instance.instance_id(),
                    instance.instance_alias.clone(),
                    matches!(instance.emulator_state, EmulatorRunningState::On { .. })
                        && !instance.endpoint_pending(),
                )
            })
            .collect::<Vec<_>>();
        // Only the instances the configuration names have an idle action; a host started without
        // actingd's manifest names none and reads nothing more.
        let mut configured = Vec::with_capacity(instances.len());
        for (instance_id, alias, emulator_on) in instances {
            if let Some(config) = self.idle_settings(instance_id)? {
                configured.push((instance_id, alias, emulator_on, config));
            }
        }
        if configured.is_empty() {
            return Ok(());
        }
        // Workflow #526 standby: the standby package each of them names, read before the planner's
        // lock as its other keys are.
        let mut standbys = BTreeMap::new();
        for (instance_id, alias, _, _) in &configured {
            if let Some(package_id) = self.standby_package_in_effect(*instance_id)? {
                standbys.insert(alias.clone(), package_id);
            }
        }
        // Workflow #526 A3a: each member of a device group of several among them, with the aliases
        // of its device's members whose plans its rest reads together (fix round 1: itself and
        // every other member no scheduling pause holds, `plan_aliases`), and whether the device's
        // rest is its own now (`member_rest`), all read from memory.
        let fronts = self.device_front_states()?;
        // Workflow #526 rest withheld: each configured instance's idle action in effect, by id,
        // which names the member of a device of several that records its withheld rest.
        let actions = configured
            .iter()
            .map(|(instance_id, _, _, config)| (*instance_id, config.action))
            .collect::<BTreeMap<_, _>>();
        let mut groups = BTreeMap::new();
        for (instance_id, alias, _, _) in &configured {
            if let Some((rest, held)) = self.member_rest_held(*instance_id, &fronts)? {
                groups.insert(
                    alias.clone(),
                    MemberCheck {
                        aliases: self.plan_aliases(*instance_id, alias)?,
                        rest,
                        held,
                        told_by_other: self.rest_told_by_other(*instance_id, &fronts, &actions),
                    },
                );
            }
        }
        // Workflow #526 rest here: each member its device of several is told to rest on, with its gaps
        // and what the host holds in front of the device now.
        let mut heres = BTreeMap::new();
        for (instance_id, alias, _, _) in &configured {
            if let Some(gaps) = self.rest_here_in_effect(*instance_id)? {
                heres.insert(
                    alias.clone(),
                    (gaps, self.rest_here_front(*instance_id, &fronts)?),
                );
            }
        }
        // The plans are read of every configured instance and (Workflow #526 A3a) of every member
        // of the devices of several among them.
        let plan_aliases = configured
            .iter()
            .map(|(_, alias, _, _)| alias.clone())
            .chain(
                groups
                    .values()
                    .flat_map(|check| check.aliases.iter().cloned()),
            )
            .collect::<BTreeSet<_>>();
        // The scheduler's latest plan of each configured instance (IDLE-1P: its tasks and its
        // fact-refresh reading apart), (IDLE-3, #447) whether it fails to count the end of a run
        // the policy dispatched on the instance, (#484 IDLE-W2) the task it counts due, (#486
        // ASLEEP-1, ruling 6) the latest admission of a scheduled run on it and (Workflow #526 rest
        // undispatchable) why its work was not dispatched, all read under one policy guard.
        let latest = {
            let read = |policy: &crate::policy_host::PolicyHost| {
                plan_aliases
                    .iter()
                    .map(|alias| {
                        (
                            alias.clone(),
                            (
                                policy.idle_plan(alias),
                                !policy.idle_runs_counted(alias),
                                policy.idle_due_task(alias),
                                policy.idle_latest_admission(alias),
                                policy.idle_not_run(alias),
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let policy = self.policy()?;
            if from_sweep {
                match policy.try_lock() {
                    Ok(policy) => read(&policy),
                    Err(TryLockError::WouldBlock) => return Ok(()),
                    Err(TryLockError::Poisoned(_)) => {
                        return Err(lock_poison_error(IdleLocation::Check));
                    }
                }
            } else {
                read(&*lock(policy, IdleLocation::Check)?)
            }
        };
        // Workflow #526 A2: what each handset shows of a rest now, read from memory before the
        // planner's lock (`handset_rest`; read only under `return_home`, the one action that rests
        // a handset, and (Workflow #526 rest here) of the member a device is told to rest on); an
        // emulator's instance has no row.
        let mut handsets = BTreeMap::new();
        for (instance_id, alias, _, config) in &configured {
            let rests =
                matches!(config.action, IdleAction::ReturnHome(_)) || heres.contains_key(alias);
            if let Some(rest) = self.handset_rest(*instance_id, alias, rests)? {
                handsets.insert(alias.clone(), rest);
            }
        }
        // Workflow #526 rest withheld: the task the plan of `member_alias` counts due, read as the
        // check reads an instance's own (#484 IDLE-W2: the given ones beside given plans).
        let due_task_of = |member_alias: &str| -> Option<String> {
            if plans.is_some() {
                due_tasks.and_then(|given| given.get(member_alias).cloned())
            } else {
                latest
                    .get(member_alias)
                    .and_then(|(_, _, due_task, _, _)| due_task.clone())
            }
        };
        // Workflow #526 rest undispatchable (the coordinator's ruling of 12-26): why the latest
        // evaluation dispatched no work of `member_alias`; plans given (tests) say nothing of it.
        let not_run_of = |member_alias: &str| -> IdleNotRun {
            if plans.is_some() {
                return IdleNotRun::default();
            }
            latest
                .get(member_alias)
                .map(|(_, _, _, _, not_run)| *not_run)
                .unwrap_or_default()
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let mut planner = lock(&self.idle, IdleLocation::Check)?;
        for (instance_id, alias, emulator_on, config) in configured {
            if self.fatal.is_shutdown_requested() {
                break;
            }
            // PAUSE-AUTO (0.12.34): whether an automatic start may start the emulator now.
            let hold = self.automatic_start_hold(&alias, IdleLocation::Check)?;
            let (latest_plan, run_uncounted, latest_due_task, latest_admission, _) = latest
                .get(&alias)
                .cloned()
                .unwrap_or((None, false, None, None, IdleNotRun::default()));
            let plan = plans.map_or(latest_plan, |given| given.get(&alias).copied());
            // Workflow #526 A3a: the member in front of a device of several rests on the plans of
            // the members of its device `plan_aliases` names, read as one; every other instance on
            // its own.
            let member = groups.get(&alias);
            let in_front = member.is_some_and(|check| check.rest == MemberRest::InFront);
            // Workflow #526 rest withheld: each plan so read, by its member's alias, which names
            // the member whose plan holds the device's rest. Workflow #526 rest undispatchable:
            // another member none of whose tasks could be dispatched, whatever the task, is not
            // read, as a paused one is not (`plan_aliases`); this one's own plan always is. Workflow
            // #526 rest here: the move of a device to the member it is told to rest on reads them so
            // too.
            let here = heres.get(&alias).copied();
            // Workflow #526 standby read: every member reads its device so, for the plan a status
            // shows (`plan_shown`); what is decided and recorded reads it where it did.
            let device_read = match member {
                Some(check) => check
                    .aliases
                    .iter()
                    .filter(|member_alias| {
                        **member_alias == alias || !not_run_of(member_alias).undispatchable
                    })
                    .map(|member_alias| {
                        let (latest_plan, uncounted) = latest
                            .get(member_alias)
                            .map_or((None, false), |(plan, uncounted, _, _, _)| {
                                (*plan, *uncounted)
                            });
                        (
                            member_alias.as_str(),
                            plans.map_or(latest_plan, |given| given.get(member_alias).copied()),
                            uncounted,
                        )
                    })
                    .collect::<Vec<_>>(),
                None => Vec::new(),
            };
            let device_plans = device_read
                .iter()
                .map(|&(_, plan, uncounted)| (plan, uncounted))
                .collect::<Vec<_>>();
            let (device_plan, device_uncounted) = crate::idle_action::device_plan(&device_plans);
            let plan_shown = if member.is_some() { device_plan } else { plan };
            let members_read = if in_front || here.is_some() {
                device_read
            } else {
                Vec::new()
            };
            // Workflow #526 rest quiet: whether the evaluation these plans come from selected work
            // on one of them, whose dispatch takes the device next.
            let work_selected = if in_front {
                members_read
                    .iter()
                    .any(|&(member_alias, _, _)| not_run_of(member_alias).selected)
            } else {
                not_run_of(&alias).selected
            };
            let (plan, run_uncounted) = if in_front {
                (device_plan, device_uncounted)
            } else {
                (plan, run_uncounted)
            };
            let view = self.idle_view(instance_id, emulator_on, hold.is_some(), run_uncounted)?;
            // #479 PERSON fix round 1: a person's wait of the instance, or of another member of
            // its device, leaves it alone as a pause does: no action and no rest closes or moves
            // the screen a person is to deal with (relief alone may stop its emulator).
            let paused = view.paused || self.person_wait_holds(instance_id)?;
            // Workflow #526 rest withheld (the coordinator's ruling of 12-20): under an idle action
            // that rests the instance, what holds it for the record of a withheld rest alone: what
            // the check reads as its pause, else what withholds its device's rest from it, with
            // the member that word names. It decides nothing.
            let (held_by, held_member) =
                if crate::idle_action::rest_threshold_ms(&config, view).is_none() {
                    (None, None)
                } else if paused {
                    (Some(self.idle_pause_hold(instance_id, &alias)?), None)
                } else {
                    match member.and_then(|check| check.held.clone()) {
                        Some((word, member_alias)) => (Some(word), member_alias),
                        None => (None, None),
                    }
                };
            let view = IdleView {
                latest_admission,
                paused,
                handset: handsets.get(&alias).copied(),
                member: member.map(|check| check.rest),
                held_by,
                rest_told_by_other: member.is_some_and(|check| check.told_by_other),
                work_selected,
                ..view
            };
            // #484 IDLE-W2: the task the plan counts due, which a wake for it names.
            let due_task = if plans.is_some() {
                due_tasks.and_then(|given| given.get(&alias).cloned())
            } else {
                latest_due_task
            };
            // Workflow #526 standby: what a rest runs now, and how often the device was acted on,
            // read under the planner's lock: a rest whose end the planner knows is counted.
            planner.designate(
                &alias,
                standbys.get(&alias).map(String::as_str),
                self.device_acts(instance_id)?,
                now_unix_ms,
            );
            // Workflow #526 standby read: the plan of its device, for a status alone.
            planner.note_device_plan(&alias, plan_shown);
            // Workflow #526 rest here: whether the instance's device, told to rest on it, is moved to
            // it now, before the ordinary check, whose place a move takes. An instance nothing can be
            // dispatched on holds the device where it is.
            let here = match (here, member) {
                (Some((gaps, front)), Some(check)) => Some(RestHere {
                    return_home_min_gap_ms: gaps.return_home_min_gap_ms,
                    min_gap_ms: gaps.min_gap_ms,
                    front: match front {
                        HereFront::Other | HereFront::Down if not_run_of(&alias).undispatchable => {
                            HereFront::Held
                        }
                        // `fronts` was read before the planner's lock, perhaps while a move's startup
                        // package had noted the member there: a move whose failure the planner knows
                        // by now left it there no more, and must not end its own row of failures.
                        HereFront::Own
                            if self
                                .device_front_states()?
                                .get(&self.device_key(instance_id))
                                != Some(&DeviceFront::Member(instance_id)) =>
                        {
                            HereFront::Held
                        }
                        front => front,
                    },
                    worked: self.device_worked(instance_id)?,
                    used: self.device_used(instance_id)?,
                    resting: planner.rests_one_of(&check.aliases),
                }),
                _ => None,
            };
            let moved = planner.rest_here(
                &alias,
                here,
                IdleView {
                    run_uncounted: device_uncounted,
                    ..view
                },
                device_plan,
                now_unix_ms,
            );
            let step = match moved {
                Some(step) => Some(step),
                None => planner.check_with_due_task(
                    &alias,
                    &config,
                    view,
                    plan,
                    now_unix_ms,
                    due_task.as_deref(),
                ),
            };
            // #486 ASLEEP-1 (register §1.497, ruling 6): the one warning of a wake that started the
            // instance's emulator, the first time the check did not stop that emulator again
            // because no scheduled run has been admitted on the instance since (#486 ASLEEP-2,
            // ruling 3: or of a wake whose startup package started its application, the first time
            // the check did not close it again). #486 ASLEEP-3 (register §1.512, ruling 2): with
            // when its hold ends. A record that fails is this instance's failure (#419).
            if let Some((withheld_action, withheld)) = planner.take_withheld(&alias)
                && let Err(error) = self.record_idle(
                    self.idle_links(instance_id)?,
                    withheld_stop_outcome(
                        &alias,
                        withheld_action,
                        &withheld,
                        planner.hold_end(&alias),
                    ),
                )
            {
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
            }
            // EMU-HANG H2: the one record of the hold of a failed idle stop, the first time the
            // check held an action back for it. A record that fails is this instance's failure.
            if let Some(held) = planner.take_failed_stop_hold(&alias, &config)
                && let Err(error) = self.record_idle(
                    self.idle_links(instance_id)?,
                    failed_stop_hold_outcome(&alias, held),
                )
            {
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
            }
            // Workflow #526 rest withheld (the coordinator's ruling of 12-20): the one record of a
            // rest the instance's idle action would take, once it has been free long enough and the
            // check decided none, again only when what held it changed; with the member of its
            // device of several the word names (whose plan held it, or what the host read) and,
            // for a task due, the task; for a task or a reading due (Workflow #526 rest
            // undispatchable) the code it waits with. A record that fails is this instance's
            // failure (#419).
            if let Some(withheld) = planner.take_rest_withheld(&alias) {
                let holder = crate::idle_action::plan_holder(&members_read, withheld.hold);
                let task_id = if withheld.hold == IdleHold::TaskDue {
                    match holder {
                        Some(holder) => due_task_of(holder),
                        None => due_task.clone(),
                    }
                } else {
                    None
                };
                let not_run = not_run_of(holder.unwrap_or(alias.as_str()));
                let gate = match withheld.hold {
                    IdleHold::TaskDue => not_run.task_gate,
                    IdleHold::ReadingDue => not_run.reading_gate,
                    _ => None,
                };
                let named = holder.map(str::to_owned).or(held_member);
                if let Err(error) = self.record_idle(
                    self.idle_links(instance_id)?,
                    rest_withheld_outcome(
                        &alias,
                        IdleLocation::Check,
                        config.action,
                        &withheld,
                        named.as_deref(),
                        task_id.as_deref(),
                        gate,
                    ),
                ) {
                    self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
                }
            }
            let Some(step) = step else {
                continue;
            };
            // #486 ASLEEP-3 fix round 2 (ruling 4): an action decided with the readings left out.
            let readings_apart = planner.readings_apart(&alias);
            // Workflow #526 standby: the package a rest decided now runs, none at home.
            let standby = if matches!(step, IdleStep::Rest { .. }) {
                planner.resting_on(&alias)
            } else {
                None
            };
            let pending = |work: IdleWork,
                           next_due_unix_ms: Option<u64>,
                           wake_at_unix_ms: Option<u64>,
                           min_gap_ms: u64|
             -> RuntimeHostResult<PendingIdleAction> {
                Ok(PendingIdleAction {
                    instance_id,
                    instance_alias: alias.clone(),
                    work,
                    next_due_unix_ms,
                    wake_at_unix_ms,
                    min_gap_ms,
                    readings_apart,
                    standby: standby.clone(),
                    identity: identities.get(&alias).cloned(),
                    causation_id: self
                        .events
                        .issuer()
                        .mint_causation_id()
                        .map_err(|_| runtime_identifier_error())?,
                    relief: None,
                    end_told: std::sync::Arc::default(),
                })
            };
            let taken = match step {
                IdleStep::Act {
                    action,
                    next_due_unix_ms,
                    wake_at_unix_ms,
                } => self.request_idle_action(pending(
                    IdleWork::Act(action),
                    next_due_unix_ms,
                    wake_at_unix_ms,
                    crate::idle_action::action_min_gap_ms(&config, action),
                )?),
                // IDLE-2: a rest takes the idle action's claim and runs on its key.
                IdleStep::Rest {
                    next_due_unix_ms,
                    within_ms,
                } => self.request_idle_action(pending(
                    IdleWork::Rest { within_ms },
                    next_due_unix_ms,
                    None,
                    within_ms,
                )?),
                // Workflow #526 rest here: so does the move of a device to the instance.
                IdleStep::RestHere {
                    from,
                    next_due_unix_ms,
                    min_gap_ms,
                    since_unix_ms,
                    worked,
                    stopped,
                } => self.request_idle_action(pending(
                    IdleWork::RestHere {
                        from,
                        since_unix_ms,
                        worked,
                        stopped,
                    },
                    next_due_unix_ms,
                    None,
                    min_gap_ms,
                )?),
                IdleStep::Wake { action, work } => self.queue_idle_wake(
                    instance_id,
                    &alias,
                    action,
                    work,
                    planner.woken_by(&alias),
                    due_task.as_deref(),
                ),
                // PAUSE-AUTO: the planner holds a wake only while `hold` is some.
                IdleStep::WakeHeld => hold.map_or(Ok(()), |hold| {
                    self.skip_start_for_hold(SkippedStart::IdleWake, instance_id, &alias, hold)
                }),
                IdleStep::Unsupported { action, missing } => {
                    self.record_idle_unsupported(instance_id, &alias, action, missing)
                }
                // #503 IDLE-AWAKE: awake again with its emulator running; only its record. The
                // keep below no longer holds it closed.
                IdleStep::Awake {
                    action,
                    wake_at_unix_ms,
                } => self.record_idle(
                    self.idle_links(instance_id)?,
                    awake_outcome(&alias, action, wake_at_unix_ms),
                ),
            };
            if let Err(error) = taken {
                if matches!(step, IdleStep::Act { .. } | IdleStep::Rest { .. }) {
                    // Workflow #526 standby: a rest on the standby package sets it aside instead.
                    if let Some(set_aside) = planner.standby_failed(&alias, now_unix_ms) {
                        self.record_standby_set_aside(
                            instance_id,
                            &alias,
                            IdleLocation::Check,
                            &set_aside,
                            None,
                        )?;
                    }
                    // The action's claim was not queued: nothing was sent (IDLE-2: a rest so
                    // failed is the stretch's rest, not tried again before work).
                    planner.finished(&alias, IdleEnd::NotPerformed);
                }
                // Workflow #526 rest here: so was the move's; none is under way after any other step.
                if let Some(set_aside) = planner.here_failed(&alias, now_unix_ms, None) {
                    self.record_here_set_aside(
                        instance_id,
                        &alias,
                        IdleLocation::Check,
                        set_aside,
                    )?;
                }
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
            }
        }
        // IDLE-1P: the closed instances as this check leaves them, kept for the next start.
        self.keep_idle_state(&mut planner)
    }

    /// #486 ASLEEP-5 (register §1.524, ruling 2; `contracts/runtime-config.md`, "What wakes an
    /// idle instance"): after a cycle's idle check, when the policy driver looks again for the
    /// instances that check left closed or stopped, owing their wake, beside the evaluation's own
    /// wake: the earliest time `IdlePlanner::look_again_unix_ms` names for one of them on its
    /// latest plan; none when none names one. Each lock is taken alone, the planner's, then the
    /// policy's for the plans, then the planner's again, as the idle check takes them.
    pub(super) fn idle_look_again(&self) -> RuntimeHostResult<Option<u64>> {
        let owing = lock(&self.idle, IdleLocation::Check)?.owing_wakes();
        if owing.is_empty() {
            return Ok(None);
        }
        let plans = {
            let policy = lock(self.policy()?, IdleLocation::Check)?;
            owing
                .iter()
                .map(|alias| (alias.as_str(), policy.idle_plan(alias)))
                .collect::<Vec<_>>()
        };
        let planner = lock(&self.idle, IdleLocation::Check)?;
        Ok(plans
            .into_iter()
            .filter_map(|(alias, plan)| planner.look_again_unix_ms(alias, plan))
            .min())
    }

    /// IDLE-1P (#405): records `host.idle_state` when the planner's closed instances changed since
    /// it was last recorded. The caller holds the planner, so the records follow its changes in
    /// order.
    pub(super) fn keep_idle_state(&self, planner: &mut IdlePlanner) -> RuntimeHostResult<()> {
        #[cfg(test)]
        if self.idle_state_unkept_for_test {
            return Ok(());
        }
        let Some(state) = planner.unkept() else {
            return Ok(());
        };
        // #405 N-2: the record names this start's anchor, which the start's restore bound. A start
        // whose settlement found no start event has none: Fail Loud, a record it could not name is
        // no record, and the start fails as on an anchor the settlement cannot read.
        let anchor = planner.start_anchor().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::ContainedSettlementAnchorInvalid,
                IdleLocation::Check,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        self.record_idle_state(&state, anchor)?;
        planner.mark_kept(state);
        Ok(())
    }

    /// `host.idle_state`: the writer row naming this start's `anchor` (#405 N-2), then one row per
    /// closed instance of `state` and (W2-B) one per startup package it keeps queued behind a
    /// pause, observed strictly after the previous record (a manual clock may not move between
    /// two).
    fn record_idle_state(&self, state: &KeptState, anchor: u64) -> RuntimeHostResult<()> {
        let anchor = i64::try_from(anchor).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::ContainedSettlementAnchorInvalid,
                IdleLocation::Check,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let writer = BTreeMap::from([(KEPT_ANCHOR.to_owned(), FactScalar::Integer(anchor))]);
        let rows = std::iter::once(writer)
            .chain(state.closed.iter().map(|(alias, kept)| {
                let mut row = BTreeMap::from([
                    (KEPT_ALIAS.to_owned(), FactScalar::String(alias.clone())),
                    (
                        KEPT_ACTION.to_owned(),
                        FactScalar::String(kept.action.as_str().to_owned()),
                    ),
                ]);
                if let Some(at) = kept.wake_at_unix_ms {
                    row.insert(KEPT_WAKE.to_owned(), FactScalar::TimestampMs(at));
                }
                if kept.woken {
                    row.insert(KEPT_WOKEN.to_owned(), FactScalar::Boolean(true));
                }
                if kept.always_on {
                    row.insert(KEPT_ALWAYS_ON.to_owned(), FactScalar::Boolean(true));
                }
                row
            }))
            .chain(state.startup_queued.iter().map(|alias| {
                BTreeMap::from([
                    (KEPT_ALIAS.to_owned(), FactScalar::String(alias.clone())),
                    (KEPT_STARTUP_QUEUED.to_owned(), FactScalar::Boolean(true)),
                ])
            }))
            .collect::<Vec<_>>();
        let now = self.runtime_clock_sample()?.unix_ms;
        let previous = lock(&self.runtime_facts, IdleLocation::Check)?
            .get(&RuntimeFactScope::Runtime, IDLE_STATE_FACT_KEY)
            .map(|record| record.observed_at_unix_ms);
        self.record_runtime_fact_with_event(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: IDLE_STATE_FACT_KEY.to_owned(),
            value: ContractFactValue::RecordList(rows),
            observed_at_unix_ms: previous
                .map_or(now, |previous| now.max(previous.saturating_add(1))),
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
    }

    /// IDLE-1P (#405): the instances the idle action closed or is closing, by alias, as the
    /// scheduler's fact refresh reads them: the reason a held-back reading's decision carries is
    /// `instance_idle_action` (`alias`, `idle_action`, the planned wake as `at_unix_ms` when there
    /// is one), and its code is the gate the waiting candidates' `fact_refresh_pending` names.
    /// #405 O-2: a woken instance is not one: its wake's claims are queued, and a reading of it
    /// waits behind them as before.
    pub(super) fn idle_closed_for_policy(
        &self,
    ) -> RuntimeHostResult<BTreeMap<String, actingcommand_policy::IdleClosed>> {
        let closed = lock(&self.idle, IdleLocation::Check)?.closed();
        Ok(closed
            .into_iter()
            .filter(|(_, kept)| !kept.woken)
            .map(|(alias, kept)| {
                let outcome = Outcome::new(IdleCode::Taken)
                    .alias(alias.as_str())
                    .idle_action(kept.action.as_str());
                let outcome = match kept.wake_at_unix_ms {
                    Some(at) => outcome.at_unix_ms(at),
                    None => outcome,
                };
                let detail = format!(
                    "the idle action {} closed instance {alias}; its reading waits for its wake",
                    kept.action.as_str()
                );
                (
                    alias,
                    actingcommand_policy::IdleClosed {
                        gate: IdleCode::Taken.code(),
                        reason: actingcommand_policy::DecisionReason { outcome, detail },
                    },
                )
            })
            .collect())
    }

    /// #486 ASLEEP-1 (register §1.497): the instances whose emulator their idle action stops or
    /// holds stopped as a cycle starts (the planner's `stop_emulator` phases: the action asked for
    /// and not ended, its claim holding the key while its stop runs, and the action done, its wake
    /// not come), by alias; read with the closed instances, before any other lock of the cycle.
    pub(super) fn idle_emulators_held_stopped(&self) -> RuntimeHostResult<BTreeSet<String>> {
        Ok(lock(&self.idle, IdleLocation::Check)?.emulators_held_stopped())
    }

    /// #486 ASLEEP-2 (register §1.506): the instances whose application their idle action closes
    /// or holds closed as a cycle starts (the planner's `close_app` phases: the action asked for
    /// and not ended, its claim holding the key while the close runs, and the action done, its wake
    /// not come), by alias; read with the closed instances, before any other lock of the cycle.
    pub(super) fn idle_applications_held_closed(&self) -> RuntimeHostResult<BTreeSet<String>> {
        Ok(lock(&self.idle, IdleLocation::Check)?.applications_held_closed())
    }

    /// #486 ASLEEP-1 fix round 1 (register §1.497; `contracts/runtime-config.md`, "What wakes an
    /// idle instance"): the instances whose idle action in effect can stop their emulator, by
    /// alias: of the instances the idle check plans for (a registered physical instance with a
    /// device system it can drive), each whose configuration names `stop_emulator` with its
    /// startup package and its configured emulator start in effect (the check's
    /// `IdleView::emulator_wakeable`). #486 ASLEEP-2 (register §1.506, ruling 2): and each whose
    /// idle action in effect can close its application, `close_app` or `auto` at any tier, with its
    /// startup package (`IdleView::app_wakeable`). The idle plan of each takes no wake from a
    /// decision a gate without a time holds (`schedule_explanation::IdleDraft::add`). Read as a
    /// cycle starts, before the policy's lock; each lock is taken alone.
    pub(super) fn idle_sleepers_for_policy(&self) -> RuntimeHostResult<BTreeSet<String>> {
        let instances = lock(&self.registered_instances, IdleLocation::Check)?
            .values()
            .filter(|instance| {
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && !instance.inert()
            })
            .map(|instance| (instance.instance_id(), instance.instance_alias.clone()))
            .collect::<Vec<_>>();
        let startup_packages = self.startup_packages()?;
        let mut sleepers = BTreeSet::new();
        for (instance_id, alias) in instances {
            let Some(config) = self.idle_settings(instance_id)? else {
                continue;
            };
            if !startup_packages.contains_key(&instance_id) {
                continue;
            }
            // Workflow #526 A1: `return_home` closes and stops nothing, so it sleeps as `none`.
            let sleeps = match config.action {
                IdleAction::StopEmulator => self.start_emulator_in_effect(instance_id)?,
                IdleAction::CloseApp | IdleAction::Auto(_) => true,
                IdleAction::None | IdleAction::ReturnHome(_) => false,
            };
            if sleeps {
                sleepers.insert(alias);
            }
        }
        Ok(sleepers)
    }

    /// Workflow #526 rest plan (0.12.180, the coordinator's ruling of 12-20;
    /// `contracts/runtime-config.md`,
    /// "The `idle` section"): the instances whose idle plan a rest is decided by, by alias: of the
    /// instances the idle check plans for, each whose idle action in effect is `return_home`, and,
    /// for a member of a device group of several, every member of its device the registry holds
    /// (the plans its rest reads together, `plan_aliases`; a member a pause holds is named too, its
    /// plan read by nothing else). Their idle plan, as a sleeper's, takes no wake from a decision a
    /// gate without a time holds nor from one whose wake is only a regenerating pool's next
    /// projection step (`schedule_explanation::IdleDraft::add`): at those times no task runs, and
    /// the application stays open, so the evaluation in which a task can be dispatched dispatches
    /// it. Nothing else reads it: the evaluator's sets are [`Self::idle_sleepers_for_policy`] and the
    /// asleep instances, which name none of them for it. Idle plan first slice (0.12.181, the
    /// coordinator's ruling of 12-20): with them each whose idle action in effect is `auto` with no
    /// startup package, which can only rest, and every member of its device; the plan's look ahead
    /// (#486 ASLEEP-3 and ASLEEP-4) names all of them too. Workflow #526 rest here: so is every member
    /// of a device told to rest on one of them, whatever its action: its move is decided by the same
    /// plans. Relief's last resort (0.12.195): so is each whose idle action is `none` and whose
    /// emulator relief may stop all the same (`IdleView::emulator_wakeable`): nothing but relief reads
    /// its plan, for its order and for the wake of its stop, and at a pool's next step alone the
    /// stopped emulator would start again for no task. Read as a cycle starts, before the policy's
    /// lock; each lock is taken alone.
    pub(super) fn idle_resters_for_policy(&self) -> RuntimeHostResult<BTreeSet<String>> {
        let instances = lock(&self.registered_instances, IdleLocation::Check)?
            .values()
            .filter(|instance| {
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && !instance.inert()
            })
            .map(RegisteredInstance::instance_id)
            .collect::<Vec<_>>();
        let mut resting = BTreeSet::new();
        for instance_id in instances {
            let Some(config) = self.idle_settings(instance_id)? else {
                continue;
            };
            // Idle plan first slice (0.12.181, the coordinator's ruling of 12-20): `auto` without
            // its startup package can only rest (`IdleView::auto_cap`), so its plan is read as a
            // rest's too; with one it is a sleeper (`Self::idle_sleepers_for_policy`).
            let rests = match config.action {
                IdleAction::ReturnHome(_) => true,
                IdleAction::Auto(_) => !self.has_startup_package(instance_id)?,
                // Relief's last resort: it rests nothing, but relief may stop its emulator.
                IdleAction::None => self.wakeable_view(instance_id)?.emulator_wakeable,
                IdleAction::CloseApp | IdleAction::StopEmulator => false,
            };
            if rests || self.rest_here_in_effect(instance_id)?.is_some() {
                resting.extend(self.device_members(instance_id));
            }
        }
        if resting.is_empty() {
            return Ok(BTreeSet::new());
        }
        let registry = lock(&self.registered_instances, IdleLocation::Check)?;
        Ok(resting
            .iter()
            .filter_map(|member| {
                registry
                    .get(member)
                    .map(|instance| instance.instance_alias.clone())
            })
            .collect())
    }

    /// #486 ASLEEP-1 (register §1.497; `contracts/scheduling/README.md`, "An asleep instance"):
    /// of `held_stopped` ([`Self::idle_emulators_held_stopped`]), the instances asleep as the
    /// cycle's inputs were projected: the backend self-check gate alone withdrew the availability
    /// in effect (`withdrawals`, the projection's word `self_check`: its configured seed is
    /// available, and no device link, device state or device system withdrew it), no fence holds
    /// it (`fenced`, the cycle's own), and it is no instance AVAIL-1's probes take up (a self-check
    /// or a preparation step of its own that failed). An instance the projection holds available
    /// is in no withdrawal, so it is never asleep for its stopped emulator. By alias.
    ///
    /// #486 ASLEEP-2 (register §1.506; the same section of the contract): with them, of
    /// `held_closed` ([`Self::idle_applications_held_closed`]), each instance whose application
    /// its idle action closes or holds closed: the projection holds it available (`instances`, the
    /// cycle's own; the close withdraws nothing, so nothing withdrew it), its startup package can
    /// bring it back, no fence holds it and it is no instance the probes take up. A closed instance
    /// whose availability is withdrawn, whatever withdrew it, is not asleep, as before. Relief, fix
    /// round 1 (0.12.195): one whose emulator relief stops while its application is closed is in both
    /// sets until that stop has ended, and asleep by either.
    pub(super) fn asleep_for_policy(
        &self,
        held_stopped: &BTreeSet<String>,
        held_closed: &BTreeSet<String>,
        instances: &[actingcommand_policy::InstanceSnapshot],
        withdrawals: &crate::policy_host::AvailabilityWithdrawals,
        fenced: &BTreeSet<String>,
    ) -> RuntimeHostResult<BTreeSet<String>> {
        if held_stopped.is_empty() && held_closed.is_empty() {
            return Ok(BTreeSet::new());
        }
        let startup_packages = self.startup_packages()?;
        let idle = lock(&self.registered_instances, IdleLocation::Check)?
            .values()
            .filter(|instance| {
                held_stopped.contains(&instance.instance_alias)
                    || held_closed.contains(&instance.instance_alias)
            })
            .map(|instance| (instance.instance_alias.clone(), instance.instance_id()))
            .collect::<Vec<_>>();
        let probed = lock(&self.unavailable_instances, IdleLocation::Check)?;
        Ok(idle
            .into_iter()
            .filter(|(alias, instance_id)| {
                let stopped = held_stopped.contains(alias)
                    && withdrawals.get(alias).is_some_and(|withdrawal| {
                        withdrawal.source == crate::codes::AvailabilitySource::SelfCheck
                    });
                let closed = held_closed.contains(alias)
                    && instances
                        .iter()
                        .any(|instance| instance.instance_id == *alias && instance.available)
                    && startup_packages.contains_key(instance_id);
                (stopped || closed) && !fenced.contains(alias) && !probed.contains_key(instance_id)
            })
            .map(|(alias, _)| alias)
            .collect())
    }

    /// IDLE-1P (#405): restores the idle planner at start, after the runtime facts, the
    /// settlement of direct runs and the scheduling pauses and before any instance is prepared,
    /// as the pauses are restored:
    /// - `host.idle_state` written by the last start that completed its settlement (#405 N-2: its
    ///   writer row names `anchors.previous`, the start `host.contained_settlement` named before
    ///   this start; an owner in between that ran no Runtime start to its settlement, such as an
    ///   offline ledger maintenance, leaves it current) names the instances the idle action
    ///   closed, or was closing, when the Runtime stopped, and those woken whose startup package
    ///   had not run (#405 O-2): each registered physical instance the configuration names comes
    ///   back idle after its action, owing its kept wake (a woken one's: the time it was woken);
    /// - without that record after an earlier start (`previous_owner_epoch`: the Runtime before
    ///   did not keep it), with a record another start wrote (review M-2: a start that kept none
    ///   ran in between, such as a rollback's older build, whose own idle action may have closed
    ///   what the record shows open), or with a record this build does not read
    ///   (`invalid_runtime_state_fact`, recorded, and the start goes on; a record an earlier
    ///   build wrote under its owner epoch is one), the start does not know what the action left:
    ///   every such instance whose action in effect could have run on it (not `none`, its startup
    ///   package configured, and for `stop_emulator` its emulator start) comes back idle, closed
    ///   rather than open, owing its wake to the start (review N-1; the record keeps the start's
    ///   time): #486 ASLEEP-3 (register §1.512, ruling 3), the first idle check with the start's
    ///   first plan wakes it as a sleeping instance is woken (a task due, a switched action, the
    ///   plan's time; a reading alone never), its startup package waiting behind any pause; one
    ///   restored after `stop_emulator` whose emulator in fact runs gets the ordinary check's action
    ///   instead when no wake comes;
    /// - on the ledger's first start nothing was closed.
    ///
    /// W2-B (0.12.26): that current record also names the instances whose startup package an
    /// emulator start had queued behind a scheduling pause when the Runtime stopped (the Runtime
    /// stop dropped the claim, `lease.queue_disconnected`); each that is still registered with its
    /// startup package configured is kept so again, and the start queues its package again after
    /// the daemon-start preparation (`requeue_startup_packages_on_start`). One the record also
    /// keeps woken, whose wake this start restores, is not: its wake queues the startup package.
    ///
    /// The restored instances are then recorded again under this start's anchor
    /// (`anchors.current`), which is the ledger's record of the restore; a start whose
    /// configuration names no idle action and that finds no record keeps nothing.
    pub(super) fn restore_idle_state(
        &self,
        previous_owner_epoch: Option<OwnerEpoch>,
        anchors: StartAnchors,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        if self.idle_state_unkept_for_test {
            return Ok(());
        }
        // #405 N-2: every record from now on names this start's anchor.
        lock(&self.idle, IdleLocation::Restore)?.bind_start(anchors.current);
        // Workflow #479 F-2 fix round 1: an instance inert by design has no idle action, so none
        // is restored for it. Since 0.12.200 nor for one whose emulator the start did not resolve:
        // the next start that resolves it finds nothing kept and takes it as open. One held for
        // another emulator under its number (`emulator_name.rs`) is restored: its hold ends while the
        // Runtime runs, and the wake it owes is then still owed; the check plans nothing for it before.
        let instances = lock(&self.registered_instances, IdleLocation::Restore)?
            .values()
            .filter(|instance| {
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && instance.device_system_not_schedulable().is_none()
                    && instance.entry_unresolved().is_none()
            })
            .map(|instance| (instance.instance_alias.clone(), instance.instance_id()))
            .collect::<Vec<_>>();
        let startup_packages = self.startup_packages()?;
        // W2-B: the instances a kept startup package may still be queued for.
        let with_startup_package = instances
            .iter()
            .filter(|(_, instance_id)| startup_packages.contains_key(instance_id))
            .map(|(alias, _)| alias.clone())
            .collect::<BTreeSet<_>>();
        // Each instance the configuration names, with its action in effect and whether that
        // action could have run on it. IDLE-2: under `auto`, the highest tier the instance can
        // take (`stop_emulator` with its emulator start, `close_app` otherwise), never `auto`.
        let mut configured = BTreeMap::new();
        for (alias, instance_id) in instances {
            if let Some(config) = self.idle_settings(instance_id)? {
                let startup_package = startup_packages.contains_key(&instance_id);
                // Workflow #429 R-3: its emulator start as `start_emulator` is in effect, the
                // file's or a restored instruction's.
                let entry = match config.action {
                    IdleAction::Auto(_) => {
                        if startup_package && self.start_emulator_in_effect(instance_id)? {
                            (IdleAction::StopEmulator, true)
                        } else {
                            (IdleAction::CloseApp, startup_package)
                        }
                    }
                    // Workflow #526 A1: a rest leaves nothing closed, so nothing is restored
                    // closed after `return_home`, as after `none`.
                    IdleAction::ReturnHome(_) => (config.action, false),
                    action => {
                        let wakeable = startup_package
                            && (action != IdleAction::StopEmulator
                                || self.start_emulator_in_effect(instance_id)?);
                        (action, wakeable)
                    }
                };
                configured.insert(alias, entry);
            }
        }
        let recorded = lock(&self.runtime_facts, IdleLocation::Restore)?
            .get(&RuntimeFactScope::Runtime, IDLE_STATE_FACT_KEY)
            .cloned();
        if configured.is_empty() && recorded.is_none() {
            return Ok(());
        }
        let kept = match recorded {
            Some(record) => {
                let kept = kept_idle(&record);
                if kept.is_none() {
                    // Fail Loud: the record is not of this build's shape; the start goes on with
                    // the instances' state unknown.
                    let error = RuntimeHostError::request(
                        SanitizationCode::InvalidRuntimeStateFact,
                        IdleLocation::Restore,
                        RuntimeErrorCode::InvalidRequest,
                    );
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::OperationCleanup,
                        RuntimeLifecycleFailure::Host(&error),
                        self.events.system_links()?,
                        None,
                    )?;
                }
                // #405 N-2 (review M-2): only the record of the last start that completed its
                // settlement is current; one another start wrote leaves every instance's state
                // unknown.
                kept.and_then(|(writer, kept)| (anchors.previous == Some(writer)).then_some(kept))
            }
            None if previous_owner_epoch.is_some() => None,
            None => Some(KeptState::default()),
        };
        let mut planner = lock(&self.idle, IdleLocation::Restore)?;
        match kept {
            Some(kept) => {
                for (alias, closed) in &kept.closed {
                    if configured.contains_key(alias) {
                        planner.restore(alias, *closed);
                    }
                }
                // W2-B: a startup package queued behind a pause when the Runtime stopped, unless
                // the instance's restored wake brings it back (#405 O-2).
                for alias in &kept.startup_queued {
                    let woken = configured.contains_key(alias)
                        && kept.closed.get(alias).is_some_and(|closed| closed.woken);
                    if with_startup_package.contains(alias) && !woken {
                        planner.restore_startup_queued(alias);
                    }
                }
            }
            None => {
                // Review N-1: each such instance owes its wake to the start. #486 ASLEEP-3 (register
                // §1.512, ruling 3; fix round 1, ruling 1): the start's first plan decides it as for a
                // sleeping instance (a task due, a switched action, the plan's time; a reading alone
                // never), its startup package waiting behind any pause or install hold as after
                // every wake. The known limit: an instance none of whose tasks can be selected
                // without a fresh reading sleeps until a task with a real time comes due. #484
                // IDLE-W2: a wake the start owes (`owed_at_start`).
                let started_at_unix_ms = self.runtime_clock_sample()?.unix_ms;
                for (alias, (action, wakeable)) in &configured {
                    if *action != IdleAction::None && *wakeable {
                        planner.restore_owed(alias, *action, started_at_unix_ms);
                    }
                }
            }
        }
        self.keep_idle_state(&mut planner)
    }

    /// W2-B (0.12.26; review W1-6 M1): keeps, in `host.idle_state`, whether the startup package of
    /// `instance_id` (`alias`) waits queued behind a scheduling pause: its startup claim is queued
    /// and a pause of the instance or the global pause holds it. Called while the claim cannot be
    /// granted yet: by an emulator start's hand-off before the control releases its key, and by a
    /// start's re-queue behind the restored pause. A record that fails is this instance's failure
    /// (#419): recorded through the one decision point; only a failure the Runtime does not
    /// survive is the error.
    pub(super) fn keep_startup_package(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let kept = (|| -> RuntimeHostResult<()> {
            let mut planner = lock(&self.idle, HostLocation::ScheduleStartupPackage)?;
            let paused = {
                let pauses = lock(&self.scheduling_pause, HostLocation::ReadRoutineGate)?;
                pauses.holds_global() || pauses.holds_instance(alias)
            };
            // RESUME-DEFER fix round 1 (the review's S4): the instance's own startup claim, not
            // another member's on its device.
            let queued = paused
                && !lock(&self.scheduler, HostLocation::ReadQueuedStartupClaims)?
                    .member_queued_of_kind(instance_id, ClaimKind::StartupPackage)
                    .is_empty();
            if !planner.note_startup_queued(alias, queued) {
                return Ok(());
            }
            self.keep_idle_state(&mut planner)
        })();
        self.contain_startup_keep(instance_id, kept)
    }

    /// W2-B: the startup package of `instance_id` waits queued no longer: its claim was granted
    /// (`run_startup_claim`), or an emulator control cancelled it (a stop, a failed control, a
    /// reconnect or self-check whose preparation failed and admitted no ladder), so the next start
    /// queues none. The record's failure is handled as in [`Self::keep_startup_package`].
    pub(super) fn forget_startup_package(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        let kept = (|| -> RuntimeHostResult<()> {
            let alias = lock(
                &self.registered_instances,
                HostLocation::ReadInstanceRegistry,
            )?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone());
            let Some(alias) = alias else {
                return Ok(());
            };
            let mut planner = lock(&self.idle, HostLocation::ScheduleStartupPackage)?;
            if !planner.note_startup_queued(&alias, false) {
                return Ok(());
            }
            self.keep_idle_state(&mut planner)
        })();
        self.contain_startup_keep(instance_id, kept)
    }

    /// PAUSE-AUTO (0.12.34, Alice's ruling 117 A): the configured emulator start a wake of
    /// `instance_id` (`alias`) queued met a hold on its key and started nothing, so the woken
    /// instance owes its wake again (`IdlePlanner::wake_held`), kept in `host.idle_state` as
    /// closed with its wake at the time it was woken; called before the claim releases the key.
    /// The next idle check that finds the start no longer held (after the resume) queues the
    /// wake. A record that fails is this instance's failure (#419); only a failure the Runtime
    /// does not survive is the error.
    pub(super) fn withhold_idle_wake(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let kept = (|| -> RuntimeHostResult<()> {
            let mut planner = lock(&self.idle, HostLocation::RunEmulatorAutostart)?;
            if !planner.wake_held(alias) {
                return Ok(());
            }
            self.keep_idle_state(&mut planner)
        })();
        self.contain_startup_keep(instance_id, kept)
    }

    /// W2-B: a failed record of a kept startup package (PAUSE-AUTO: or of a withheld wake),
    /// through the one decision point for `instance_id` (#419).
    fn contain_startup_keep(
        &self,
        instance_id: InstanceId,
        kept: RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        match kept {
            Ok(()) => Ok(()),
            Err(error) => {
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)
            }
        }
    }

    /// W2-B (0.12.26; review W1-6 M1): at start, after the daemon-start preparation, the startup
    /// package of each instance the restored `host.idle_state` keeps as queued behind a pause is
    /// queued again, as after a wake: its scheduling intent (`startup_package_scheduled` under the
    /// instance, a fresh causation) and its claim, which waits behind the restored pause and runs
    /// once after the resume. A pause no longer holding the instance (the resume came before the
    /// Runtime stop, and the claim never got the key) lets the claim be granted at once. The kept
    /// state then follows the claim (`keep_startup_package`). A failure is this instance's (#419):
    /// it is recorded and the start goes on; only a failure the Runtime does not survive is the
    /// error.
    pub(super) fn requeue_startup_packages_on_start(&self) -> RuntimeHostResult<()> {
        let queued = lock(&self.idle, IdleLocation::Restore)?.startup_queued();
        if queued.is_empty() {
            return Ok(());
        }
        let registered = lock(&self.registered_instances, IdleLocation::Restore)?
            .values()
            .map(|instance| (instance.instance_alias.clone(), instance.instance_id()))
            .collect::<BTreeMap<_, _>>();
        for alias in queued {
            let Some(&instance_id) = registered.get(&alias) else {
                continue;
            };
            if let Err(failure) = self.requeue_startup_package(instance_id, &alias) {
                let error = if failure.poison_runtime {
                    (*failure.error).into_fatal()
                } else {
                    *failure.error
                };
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
            }
            self.keep_startup_package(instance_id, &alias)?;
        }
        Ok(())
    }

    /// W2-B: one kept startup package queued again at start, through the path a wake's own takes
    /// (`prepare_startup_package`, then `schedule_startup_package`); an instance whose
    /// configuration no longer names one queues nothing.
    fn requeue_startup_package(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> Result<(), RequestFailure> {
        let resolved = self.resolve_instance(alias)?;
        let control_request_id = *self
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?
            .transport();
        let links = self
            .idle_links(instance_id)
            .map_err(RequestFailure::poison_without_terminal)?;
        let pending = self.prepare_startup_package(&resolved, links, control_request_id)?;
        self.schedule_startup_package(pending).map(|_| ())
    }

    /// What the instance shows to the idle check now. Read without waiting: a held admission
    /// guard (a keyless observe, probe or Lab look, or work starting on the instance) is work.
    /// PAUSE-AUTO (0.12.34): `start_held`, an automatic start may not start its emulator now.
    /// IDLE-3 (#447): `run_uncounted`, the scheduler's latest plan does not count the end of
    /// every run the policy dispatched on the instance (`PolicyHost::idle_runs_counted`).
    fn idle_view(
        &self,
        instance_id: InstanceId,
        emulator_on: bool,
        start_held: bool,
        run_uncounted: bool,
    ) -> RuntimeHostResult<IdleView> {
        // Workflow #386 SR-4a3: a blackout that covers the instance holds its action as a pause
        // does (complete silence); a wake's claims wait at the gate for its end. #479 PERSON fix
        // round 1: without a person's wait, which relief does not read (it may stop a waiting
        // instance's emulator); the idle check reads it beside this view (`check_idle`).
        let gate = self.routine_gate_as(instance_id, false)?;
        let paused = gate.routine_held() || gate.blackout();
        let (leased, queued) = {
            let scheduler = lock(&self.scheduler, IdleLocation::Check)?;
            (
                scheduler.active_lease(instance_id).is_some(),
                scheduler.queued_count(instance_id) > 0,
            )
        };
        let instance_guard = self
            .instance_guard(instance_id)
            .map_err(|failure| *failure.error)?;
        let manual = match instance_guard.try_lock() {
            Ok(_) => false,
            Err(TryLockError::WouldBlock) => true,
            Err(TryLockError::Poisoned(_)) => return Err(lock_poison_error(IdleLocation::Check)),
        };
        let wakeable = self.wakeable_view(instance_id)?;
        Ok(IdleView {
            leased,
            queued,
            manual,
            paused,
            emulator_on,
            start_held,
            run_uncounted,
            // #486 ASLEEP-1 (ruling 6): the check sets the latest admission it read with the plan.
            latest_admission: None,
            ..wakeable
        })
    }

    /// What can bring the instance back after an idle action, as the idle check's view says it:
    /// after `close_app` its startup package (`IdleView::app_wakeable`), after `stop_emulator`
    /// that package and its configured emulator start (`IdleView::emulator_wakeable`); every other
    /// member of the view is its default. #503 MEM-3 fix round 1 (register §1.573, ruling 3): the
    /// idle check's view (`idle_view`, which relief judges by) and the ladder rung's judgement
    /// (`rung_wake_config`) read it here alike.
    fn wakeable_view(&self, instance_id: InstanceId) -> RuntimeHostResult<IdleView> {
        let startup_package = self.has_startup_package(instance_id)?;
        // Workflow #429 R-3: the configured emulator start as `start_emulator` is in effect now.
        let configured_start = self.start_emulator_in_effect(instance_id)?;
        Ok(IdleView {
            app_wakeable: startup_package,
            emulator_wakeable: startup_package && configured_start,
            ..IdleView::default()
        })
    }

    /// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): what the handset
    /// `instance_id` (`alias`) shows of a rest now; none for an instance that is no handset. It may
    /// rest when it is bound, no device-link or device-state hold holds it (either withdraws its
    /// availability), its stored self-check passes and no resource fence holds it, and, an Android
    /// handset, its screen is known awake (`HostShared::screen_known_awake`: by convention, or its
    /// latest reading awake and at most `device_state.fact_ttl_ms` old). An iOS handset has neither
    /// a link nor a screen reading. Everything is read from memory: nothing reaches the handset and
    /// nothing is read from the ledger. Under another idle action than `return_home`
    /// (`return_home` false) no handset rests, and nothing is read past whether it is one.
    fn handset_rest(
        &self,
        instance_id: InstanceId,
        alias: &str,
        return_home: bool,
    ) -> RuntimeHostResult<Option<HandsetRest>> {
        let handset = lock(&self.registered_instances, IdleLocation::Check)?
            .get(&instance_id)
            .and_then(RegisteredInstance::bound_adb_endpoint)
            .and_then(ResolvedAdbEndpoint::handset)
            .map(|handset| (handset.system(), handset.is_bound()));
        let Some((system, bound)) = handset else {
            return Ok(None);
        };
        let ready = return_home
            && bound
            && self.device_link_hold(instance_id)?.is_none()
            && self.device_state_hold(instance_id)?.is_none()
            && self.backend_selfcheck_passed(instance_id)?
            && !self.resource_fenced(instance_id)?
            && (matches!(system, actingcommand_contract::DeviceSystem::Ios)
                || self.screen_known_awake(instance_id, alias)?);
        Ok(Some(if ready {
            HandsetRest::Ready
        } else {
            HandsetRest::Unready
        }))
    }

    /// Workflow #526 A3a (`contracts/device-group.md`, "Device-level actions", row 3): whether the
    /// rest of the device of `instance_id`, a member of a device group of several, is its own now:
    /// the host holds it in front of its device (`fronts`, [`Self::device_front_states`]) and no
    /// member of the device is fenced ([`Self::resource_fenced`]) or held by a player (the
    /// scheduling pauses' player hold); otherwise it is withheld, so is every member while the
    /// device has none in front (Workflow #526 rest quiet: `Down` on a front the Runtime left
    /// down). Another member's pause withholds nothing (the member's own pause holds it as on any
    /// instance, `idle_view`; fix round 1: and the plan of a member so held is left out of the
    /// device's, `plan_aliases`). None for an instance alone on its device. Everything is read from
    /// memory: nothing reaches the device.
    fn member_rest(
        &self,
        instance_id: InstanceId,
        fronts: &BTreeMap<InstanceId, DeviceFront>,
    ) -> RuntimeHostResult<Option<MemberRest>> {
        Ok(self
            .member_rest_held(instance_id, fronts)?
            .map(|(rest, _)| rest))
    }

    /// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20):
    /// [`Self::member_rest`], by the same reads in the same order, with what withholds the
    /// device's rest when it is withheld ([`MemberHeld`]): no member known in front
    /// (`front_unknown`), another member in front (`other_in_front`, naming it), a member held by
    /// a player (`player_held`, the first in id order) or a member fenced (`fenced`, likewise).
    /// Workflow #526 rest quiet (0.12.189, the coordinator's ruling of 12-26): a front the Runtime
    /// left down withholds it with no word, since there is nothing to rest.
    fn member_rest_held(
        &self,
        instance_id: InstanceId,
        fronts: &BTreeMap<InstanceId, DeviceFront>,
    ) -> RuntimeHostResult<MemberRestHeld> {
        let members = self.device_members(instance_id);
        if members.len() < 2 {
            return Ok(None);
        }
        let withheld = |word: IdleHold, member: Option<String>| -> MemberRestHeld {
            Some((MemberRest::Withheld, Some((word, member))))
        };
        match fronts.get(&self.device_key(instance_id)) {
            Some(DeviceFront::Member(front)) if *front == instance_id => {}
            Some(DeviceFront::Member(front)) => {
                let front = self.registered_alias(*front)?;
                return Ok(withheld(IdleHold::OtherInFront, front));
            }
            Some(DeviceFront::Down) => return Ok(Some((MemberRest::Down, None))),
            None => return Ok(withheld(IdleHold::FrontUnknown, None)),
        }
        Ok(match self.device_held(&members)? {
            Some((word, member)) => withheld(word, member),
            None => Some((MemberRest::InFront, None)),
        })
    }

    /// Workflow #526 rest here: what keeps a device of several, whose members are `members`, as it is
    /// whichever member is in front: a member held by a player (`player_held`) or fenced (`fenced`),
    /// each the first in id order; none when nothing does. Read from memory.
    fn device_held(&self, members: &[InstanceId]) -> RuntimeHostResult<Option<MemberHeld>> {
        let aliases = lock(&self.registered_instances, IdleLocation::Check)?
            .iter()
            .filter(|(member, _)| members.contains(*member))
            .map(|(_, instance)| instance.instance_alias.clone())
            .collect::<Vec<_>>();
        let player_held = {
            let pauses = lock(&self.scheduling_pause, IdleLocation::Check)?;
            aliases
                .iter()
                .find(|alias| pauses.player_holds(alias))
                .cloned()
        };
        if player_held.is_some() {
            return Ok(Some((IdleHold::PlayerHeld, player_held)));
        }
        for member in members {
            if self.resource_fenced(*member)? {
                return Ok(Some((IdleHold::Fenced, self.registered_alias(*member)?)));
            }
        }
        Ok(None)
    }

    /// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): the
    /// gaps by which the device of `instance_id`, a member of a device group of several, is moved to
    /// it, when the configuration in effect rests the device on it (`EffectiveConfig::rest_device_here`,
    /// read at every idle check); none otherwise, and for an instance alone on its device, where the
    /// key has no effect.
    fn rest_here_in_effect(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<actingcommand_runtime_config::RestDeviceHere>> {
        if !self.in_group_of_several(instance_id) {
            return Ok(None);
        }
        let id = crate::failure_identity::identifier_text(&instance_id);
        lock(&self.runtime_config, ConfigHostLocation::ReadRuntimeConfig)?
            .rest_device_here(&id)
            .map_err(|failure| {
                RuntimeHostError::fatal(
                    failure.failure_code(),
                    ConfigHostLocation::ReadRuntimeConfig,
                    RuntimeErrorCode::RuntimeHalted,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// Workflow #526 standby read (`runtime-client` 53; `contracts/runtime-config.md`, "Reading the
    /// standby state"): how the standby of each of `instances` stands now, by instance id, for a
    /// status that asks: what the idle planner holds of it ([`IdlePlanner::standby_shown`]) and the
    /// member its device of several is told to rest on, by the configuration in effect. Read from
    /// memory: nothing reaches a device, the ledger or the scheduler's policy. The planner's lock is
    /// taken last and alone, and waited for [`STANDBY_READ_WAIT`] at most: an idle check holds it for
    /// as long as its own records wait for the ledger, and no status waits for the ledger. None when it
    /// stayed taken: the status says so (`StandbyUnread`) and is answered without them.
    pub(super) fn standby_statuses(
        &self,
        instances: &[RuntimeInstanceStatus],
    ) -> RuntimeHostResult<Option<BTreeMap<InstanceId, InstanceStandby>>> {
        let mut rests_on = BTreeMap::new();
        for instance in instances {
            let instance_id = instance.instance_id();
            if self.rest_here_in_effect(instance_id)?.is_some() {
                rests_on.insert(
                    self.device_key(instance_id),
                    instance.instance_alias().to_owned(),
                );
            }
        }
        let read = instances
            .iter()
            .map(|instance| {
                let instance_id = instance.instance_id();
                let member = rests_on.get(&self.device_key(instance_id));
                (instance_id, instance.instance_alias(), member)
            })
            .collect::<Vec<_>>();
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let Some(planner) = self.idle_planner_within(STANDBY_READ_WAIT)? else {
            return Ok(None);
        };
        let shown = read
            .into_iter()
            .map(|(instance_id, alias, member)| {
                let shown = planner.standby_shown(alias, member.map(String::as_str), now_unix_ms);
                (instance_id, shown)
            })
            .collect();
        Ok(Some(shown))
    }

    /// Workflow #526 standby read: the idle planner, waited for `wait` at most: none when it stayed
    /// taken, which changes and records nothing.
    fn idle_planner_within(
        &self,
        wait: Duration,
    ) -> RuntimeHostResult<Option<MutexGuard<'_, IdlePlanner>>> {
        let started = Instant::now();
        loop {
            match self.idle.try_lock() {
                Ok(planner) => return Ok(Some(planner)),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Poisoned(_)) => {
                    return Err(lock_poison_error(
                        HostLocation::ProjectRuntimeControlPlaneStatus,
                    ));
                }
            }
            if started.elapsed() >= wait {
                return Ok(None);
            }
            thread::sleep(STANDBY_READ_POLL);
        }
    }

    /// Workflow #526 rest here: what the host holds in front (`fronts`) of the device of
    /// `instance_id`, a member it is told to rest on, and so whether the device may be moved to it:
    /// not while nothing is known in front, a member is held by a player or fenced
    /// ([`Self::device_held`]), or the member in front is held as the idle check reads its own pause
    /// (`idle_view`: a pause, its resume's reconnect still waiting, a blackout). Any other member's
    /// pause keeps nothing. Fix round 1 (the review's S4): nor while the member itself waits for its
    /// client's update or for a maintenance to end, whose page its cold start would only meet again.
    /// Read from memory: nothing reaches the device.
    fn rest_here_front(
        &self,
        instance_id: InstanceId,
        fronts: &BTreeMap<InstanceId, DeviceFront>,
    ) -> RuntimeHostResult<HereFront> {
        let front = match fronts.get(&self.device_key(instance_id)) {
            None => return Ok(HereFront::Held),
            Some(DeviceFront::Member(front)) if *front == instance_id => {
                return Ok(HereFront::Own);
            }
            Some(front) => *front,
        };
        let application_waits = match self.registered_alias(instance_id)? {
            Some(alias) => {
                self.application_update_awaited(&alias)? || self.maintenance_awaited(&alias)?
            }
            None => false,
        };
        if application_waits
            || self
                .device_held(&self.device_members(instance_id))?
                .is_some()
        {
            return Ok(HereFront::Held);
        }
        let DeviceFront::Member(front) = front else {
            return Ok(HereFront::Down);
        };
        let gate = self.routine_gate_as(front, false)?;
        Ok(if gate.routine_held() || gate.blackout() {
            HereFront::Held
        } else {
            HereFront::Other
        })
    }

    /// Workflow #526 rest here, fix round 1 (the review's S1): what keeps the idle check's switch to
    /// `member` from stopping `stops` and starting it, looked for once more right before the stop: a
    /// member of the device held by a player or fenced ([`Self::device_held`]), or a hold of `member`
    /// (a pause, a person's wait, a blackout) or of one of `stops` (a pause, a blackout), with the
    /// member it names; none when nothing does. Fix round 3 (the second review's S6): a person's wait
    /// holds the whole device for any one of its members, and names the one that waits. Read from
    /// memory.
    pub(super) fn rest_switch_held(
        &self,
        member: InstanceId,
        stops: &[InstanceId],
    ) -> RuntimeHostResult<Option<LeftAlone>> {
        if let Some(held) = self.device_held(&self.device_members(member))? {
            return Ok(Some(held));
        }
        for held in stops.iter().copied().chain([member]) {
            let gate = self.routine_gate_as(held, held == member)?;
            if gate.routine_held() || gate.blackout() {
                let alias = self.registered_alias(held)?;
                let word = match &alias {
                    Some(alias) => self.idle_pause_hold(held, alias)?,
                    None => IdleHold::Paused,
                };
                let waiting = if word == IdleHold::PersonWait {
                    self.person_waiting_member(held)?
                } else {
                    None
                };
                return Ok(Some(match waiting {
                    Some(waiting) => (word, self.registered_alias(waiting)?),
                    None => (word, alias),
                }));
            }
        }
        Ok(None)
    }

    /// Workflow #526 rest withheld: the alias the registry holds for `instance_id`; none for an id
    /// it no longer holds.
    fn registered_alias(&self, instance_id: InstanceId) -> RuntimeHostResult<Option<String>> {
        Ok(lock(&self.registered_instances, IdleLocation::Check)?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone()))
    }

    /// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20; one record per
    /// device): whether another member of the device group of several of `instance_id` records the
    /// device's withheld rest. That is the member in front when its idle action in effect (`actions`,
    /// by id) is `return_home`, the action that rests a member; otherwise the device's first member
    /// in id order whose action is, so that a device whose member in front rests nothing, or with
    /// none known in front, still says so once. None records it when no member's action rests.
    fn rest_told_by_other(
        &self,
        instance_id: InstanceId,
        fronts: &BTreeMap<InstanceId, DeviceFront>,
        actions: &BTreeMap<InstanceId, IdleAction>,
    ) -> bool {
        let rests = |member: InstanceId| {
            actions
                .get(&member)
                .is_some_and(|action| matches!(action, IdleAction::ReturnHome(_)))
        };
        let teller = match fronts.get(&self.device_key(instance_id)) {
            Some(&DeviceFront::Member(front)) if rests(front) => Some(front),
            _ => self
                .device_members(instance_id)
                .into_iter()
                .find(|&member| rests(member)),
        };
        teller != Some(instance_id)
    }

    /// Workflow #526 rest withheld (0.12.181, the coordinator's ruling of 12-20): what holds
    /// `instance_id` (`alias`), which the idle check reads as paused, as a withheld rest's record
    /// names it: the first that holds of a player's hold of it, a scheduling pause (its own, the
    /// global one, or its resume's reconnect still waiting), a person's wait (of it or of another
    /// member of its device), a resource fence that holds its routine claims, and a blackout that
    /// covers it. Read from memory as the routine gate and the check read them; a hold that ended
    /// between the reads reads as a pause. It decides nothing.
    fn idle_pause_hold(&self, instance_id: InstanceId, alias: &str) -> RuntimeHostResult<IdleHold> {
        {
            let pauses = lock(&self.scheduling_pause, IdleLocation::Check)?;
            if pauses.player_holds(alias) {
                return Ok(IdleHold::PlayerHeld);
            }
            if pauses.holds_global() || pauses.holds_instance(alias) {
                return Ok(IdleHold::Paused);
            }
        }
        if self.resume_reconnect_deferred(instance_id)? {
            return Ok(IdleHold::Paused);
        }
        if self.person_wait_holds(instance_id)? {
            return Ok(IdleHold::PersonWait);
        }
        if self.resource_fence_holds_routine(instance_id)? {
            return Ok(IdleHold::Fenced);
        }
        if self.routine_gate_as(instance_id, false)?.blackout() {
            return Ok(IdleHold::Blackout);
        }
        Ok(IdleHold::Paused)
    }

    /// Workflow #526 A3a: the aliases whose plans the idle check reads together for `instance_id`
    /// (`alias`), and its rest's key reads again (`idle_step_stands`), both here alone: its own
    /// alone for an instance alone on its device; for a member of a device group of several, itself
    /// and every other member of its device the registry holds that no scheduling pause holds, in
    /// id order. Fix round 1: another member is held as the idle check reads its own pause
    /// (`idle_view`: the routine gate without a person's wait, its routine entries held); such a
    /// member's plan, its lack of one and a run it does not count are not read, since its work
    /// waits for its pause, not for the device, and a pause leaves its tasks due. A blackout is no
    /// such hold: its plan already names the blackout's end as its wake. Workflow #526 rest
    /// undispatchable: of the aliases named here the check and the key then leave out another
    /// member's the latest evaluation could dispatch nothing on, read with the plans under their
    /// policy guard ([`IdleNotRun::undispatchable`]).
    fn plan_aliases(&self, instance_id: InstanceId, alias: &str) -> RuntimeHostResult<Vec<String>> {
        let members = self.device_members(instance_id);
        if members.len() < 2 {
            return Ok(vec![alias.to_owned()]);
        }
        let registered = {
            let registry = lock(&self.registered_instances, IdleLocation::Check)?;
            members
                .iter()
                .filter_map(|member| {
                    registry
                        .get(member)
                        .map(|instance| (*member, instance.instance_alias.clone()))
                })
                .collect::<Vec<_>>()
        };
        let mut aliases = Vec::with_capacity(registered.len());
        for (member, member_alias) in registered {
            if member == instance_id || !self.routine_gate_as(member, false)?.routine_held() {
                aliases.push(member_alias);
            }
        }
        Ok(aliases)
    }

    /// Queues the action's emulator-control claim (normal priority, the scheduler's default
    /// TTL); its worker runs the action once the key is granted.
    fn request_idle_action(&self, pending: PendingIdleAction) -> RuntimeHostResult<()> {
        let resolved = self
            .resolve_instance(&pending.instance_alias)
            .map_err(|failure| *failure.error)?;
        let connection_id = ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE)
            .map_err(|error| RuntimeHostError::scheduler(IdleLocation::Action, &error))?;
        let issuer = self.events.issuer();
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let request = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(pending.causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: pending.instance_alias.clone(),
                holder_id,
            },
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let lease_ttl_ms = lock(&self.scheduler, IdleLocation::Action)?
            .config()
            .lease_ttl_ms;
        let instance_alias = pending.instance_alias.clone();
        self.request_host_claim_work(
            HostClaim {
                request: &request,
                instance_alias: &instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::EmulatorControl,
                priority: actingcommand_contract::LeasePriority::Normal,
                lease_ttl_ms,
            },
            HostClaimWork::IdleAction(Box::new(pending)),
        )
        .map_err(|failure| {
            if failure.poison_runtime {
                (*failure.error).into_fatal()
            } else {
                *failure.error
            }
        })
    }

    /// Fail Loud: the one `instance_idle_action_unsupported` (warning) of an instance whose
    /// action in effect, `action`, cannot bring it back: it lacks `missing`.
    fn record_idle_unsupported(
        &self,
        instance_id: InstanceId,
        alias: &str,
        action: IdleAction,
        missing: IdleRequirement,
    ) -> RuntimeHostResult<()> {
        self.record_idle(
            self.idle_links(instance_id)?,
            Outcome::new(IdleCode::Unsupported)
                .operation(IdleLocation::Check)
                .alias(alias)
                .idle_action(action.as_str())
                .member(missing.member()),
        )
    }

    /// The wake of an idle instance after `action`: its record, then `work` queued in order. The
    /// configured emulator start hands the key to the startup package itself, so nothing after
    /// it is queued here; #405 O-2 (review M-1): a wake's start that finds the emulator already
    /// running queues the startup package itself too. #484 IDLE-W2: the record says why
    /// (`cause`, the planner's) and, for a task due, which (`due_task`).
    fn queue_idle_wake(
        &self,
        instance_id: InstanceId,
        alias: &str,
        action: IdleAction,
        work: &[WakeWork],
        cause: Option<IdleWakeCause>,
        due_task: Option<&str>,
    ) -> RuntimeHostResult<()> {
        let links = self.idle_links(instance_id)?;
        self.record_idle(links.clone(), wake_outcome(alias, action, cause, due_task))?;
        for item in work {
            match item {
                WakeWork::EmulatorStart => {
                    // Workflow #429 R-3 (register §1.272): the configured start as
                    // `start_emulator` is in effect now. Off, the wake starts nothing: its skip
                    // says so, nothing more is queued (the start would have handed the key to the
                    // startup package), and the woken instance is active again once it is free,
                    // its emulator left as it is.
                    let Some(position) =
                        self.emulator_start_position(instance_id, alias, IdleLocation::Wake)?
                    else {
                        return self.record_idle(
                            links,
                            start_skip_outcome(
                                SkippedStart::IdleWake,
                                alias,
                                WatchSkipReason::StartEmulatorOff,
                            ),
                        );
                    };
                    self.record_idle(
                        links.clone(),
                        Outcome::new(HostCode::EmulatorAutostartQueued)
                            .count(1_usize)
                            .alias(alias)
                            .idle_action(action.as_str()),
                    )?;
                    return self.request_watch_autostart(position, instance_id, alias, true);
                }
                WakeWork::StartupPackage => {
                    let resolved = self
                        .resolve_instance(alias)
                        .map_err(|failure| *failure.error)?;
                    let control_request_id = *self
                        .events
                        .issuer()
                        .mint_request_id()
                        .map_err(|_| runtime_identifier_error())?
                        .transport();
                    let pending = self
                        .prepare_startup_package(&resolved, links.clone(), control_request_id)
                        .map_err(|failure| *failure.error)?;
                    self.schedule_startup_package(pending)
                        .map_err(|failure| *failure.error)?;
                }
            }
        }
        Ok(())
    }

    /// A granted idle action's claim on its instance's worker. The instance is checked once
    /// more on the key (IDLE-3: with the scheduler's latest plan, `idle_step_stands`); then the
    /// action runs, its end is reported to the planner, the key is
    /// released and the action recorded. A failure is contained to the instance (#419); only one the
    /// Runtime does not survive is the error, which ends the worker.
    pub(super) fn run_idle_action(
        &self,
        pending: &PendingIdleAction,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        let ended = self.carry_out_idle_action(pending, key);
        #[cfg(test)]
        self.count_idle_action_end();
        ended
    }

    /// [`Self::run_idle_action`]'s work.
    fn carry_out_idle_action(
        &self,
        pending: &PendingIdleAction,
        key: HostKey,
    ) -> RuntimeHostResult<()> {
        let action = match pending.work {
            IdleWork::Act(action) => action,
            IdleWork::Rest { within_ms } => {
                return self.carry_out_idle_rest(pending, within_ms, key);
            }
            IdleWork::RestHere {
                from,
                since_unix_ms,
                worked,
                stopped,
            } => {
                let asked = (since_unix_ms, worked);
                return self.carry_out_rest_here(pending, from, asked, stopped, &key);
            }
            IdleWork::RestBack {
                moved_to,
                since_unix_ms,
                worked,
            } => {
                return self.carry_out_rest_back(pending, moved_to, (since_unix_ms, worked), &key);
            }
        };
        let alias = pending.instance_alias.as_str();
        // #479 PERSON fix round 1: an action the idle check decided meets a person's wait as a
        // pause; relief's stop does not read it, as its choice did not.
        let gate = self.routine_gate_as(pending.instance_id, pending.relief.is_none())?;
        let paused = gate.routine_held() || gate.blackout();
        let queued =
            lock(&self.scheduler, IdleLocation::Action)?.queued_count(pending.instance_id) > 0;
        // IDLE-3 (#447): the latest plan read again, by the rule the step was decided by. #503
        // MEM-R: relief's stop is not held to the plan's gap, which it overrides; it is held to the
        // runs the policy dispatched on the instance, as relief chose it, and (fix round 1, ruling
        // 4) to the commit read once more here, whose reading its warning then carries.
        let (outdated, relief) = match pending.relief {
            Some(_) => {
                let relief = self.relief_stands_on_key(pending)?;
                (relief.is_none(), relief)
            }
            None => (!self.idle_step_stands(pending)?, None),
        };
        // IDLE-2: the planner asks only for a tier, never for `auto` itself (Workflow #526 A1: nor
        // for `return_home`, whose rest is a rest's claim).
        let no_tier = matches!(
            action,
            IdleAction::None | IdleAction::Auto(_) | IdleAction::ReturnHome(_)
        );
        if paused || queued || outdated || no_tier || self.fatal.is_shutdown_requested() {
            let kept = self.end_idle_action(pending, |planner| planner.abandoned(alias));
            let released = self.release_host_key(&key);
            return self
                .contain_idle_ends(pending.instance_id, released, kept, None)
                .unwrap_or(Ok(()));
        }
        let claim = key.request.clone();
        let validated = claim.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        // The stop ends its key's hold itself; the close leaves the key with the claim, which
        // releases it only once the planner knows the action's end, so no check meanwhile takes
        // the free instance for one that was never acted on.
        let stop_sent = std::cell::Cell::new(false);
        let mut name_refused = false;
        let (ended, held) = match action {
            IdleAction::StopEmulator => (
                self.idle_stop_emulator(pending, &validated, links.clone(), key, &mut name_refused),
                None,
            ),
            _ => (
                self.idle_close_app(pending, &key, links.clone(), &stop_sent, &mut name_refused),
                Some(key),
            ),
        };
        // IDLE-2: a close whose stop request was sent and failed may have closed the application,
        // so the instance owes its wake. Every other failure was not performed: a close that
        // failed before its stop request, and any failed stop_emulator (the emulator watch starts
        // a stopped emulator again).
        let end = match &ended {
            Ok(Ok(_)) => IdleEnd::Done,
            _ if stop_sent.get() => IdleEnd::Indeterminate,
            _ => IdleEnd::NotPerformed,
        };
        // EMU-HANG H2: the end is reported with its time, from which a failed stop's hold counts.
        // A clock that cannot be read still reports the end (with no hold) and is the end's
        // failure.
        let kept = match self.runtime_clock_sample() {
            // No command was sent: keep the previous wake and failed-stop series exactly
            // as they were. In particular a transient name refusal starts no cooldown.
            Ok(_) if name_refused => {
                self.end_idle_action(pending, |planner| planner.abandoned(alias))
            }
            Ok(sample) => self.end_idle_action(pending, |planner| {
                planner.finished_at(alias, end, sample.unix_ms)
            }),
            Err(error) => self
                .end_idle_action(pending, |planner| planner.finished(alias, end))
                .and(Err(error)),
        };
        // #484 IDLE-W2 fix round 1, tests: the planner knows the action's end and its claim still
        // holds the key, as an evaluation meets them in the action's own half second.
        #[cfg(test)]
        self.idle_action_finished_for_test();
        let released = held
            .as_ref()
            .map_or(Ok(()), |key| self.release_host_key(key));
        // Review N-5: both ends through the helper an abandoned action's take, so a failed record
        // is not lost behind a failed release.
        if let Some(ended) =
            self.contain_idle_ends(pending.instance_id, released, kept, Some(&links))
        {
            return ended;
        }
        let application_id = match ended {
            Ok(Ok(application_id)) => application_id,
            Ok(Err(recorded)) => {
                return self.contain_recorded_idle_failure(pending.instance_id, recorded, links);
            }
            Err(error) => return self.contain_idle_failure(pending.instance_id, error, links),
        };
        let outcome = idle_outcome(
            alias,
            action.as_str(),
            IdleLocation::Action,
            pending.next_due_unix_ms,
            pending.wake_at_unix_ms,
        );
        let outcome = match application_id {
            Some(application_id) => outcome.application_id(application_id),
            None => outcome,
        };
        self.record_idle(links, outcome)?;
        // #503 MEM-R: relief's stop is told after the stop's own records, with the reading taken on
        // its key (fix round 1, ruling 4).
        match relief {
            Some(relief) => self.record_relief_stop(pending.instance_id, alias, relief),
            None => Ok(()),
        }
    }

    /// IDLE-2: a granted rest's claim on its instance's worker. On the key the instance is checked
    /// once more as for an action (a pause, a blackout, a fence or a queued request that came
    /// meanwhile leaves it alone, and it is active again; IDLE-3, so does a latest plan that no
    /// longer allows the rest, `idle_step_stands`; Workflow #526 A3a: of a device group of several,
    /// the plans of every member, and a device whose rest is no longer the member's own,
    /// `member_rest`; Workflow #526 A2: a handset that may no longer rest, `handset_rest`, gives its
    /// idle stretch up instead). Then the return-home package its
    /// game's standard pack declares for its server (`bundle.json`'s maintenance entry whose `uses`
    /// holds `return_home`, read as the ladder and the prerequisite chain read it) runs once on
    /// the claim's key as a host run of its own, its response deadline `within_ms`. Its end,
    /// whatever it is, makes the instance rested for this idle stretch (no wake, no retry), and
    /// only after the key's release, so no check meanwhile takes the instance for one that did
    /// not rest. A run that completed is one `instance_idle_action` (`run_idle_action`,
    /// `idle_action` `return_home`); a failed run is recorded as every host run's failure
    /// (`runtime.failed` under the instance) and enters no ladder; a game that declares no such
    /// package gets one `instance_idle_action_unsupported` per start and instance (`member`
    /// `maintenance`) and no run. A failure is contained to the instance (#419); only one the
    /// Runtime does not survive is the error.
    fn carry_out_idle_rest(
        &self,
        pending: &PendingIdleAction,
        within_ms: u64,
        mut key: HostKey,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        self.idle_rest_on_key_for_test();
        let alias = pending.instance_alias.as_str();
        let gate = self.routine_gate(pending.instance_id)?;
        let paused = gate.routine_held() || gate.blackout();
        let queued =
            lock(&self.scheduler, IdleLocation::Action)?.queued_count(pending.instance_id) > 0;
        // IDLE-3 (#447): the latest plan read again, by the rule the rest was decided by (Workflow
        // #526 A3a: every member's of a device of several).
        let outdated = !self.idle_step_stands(pending)?;
        // Workflow #526 A3a: a member of a device of several is read again as its rest was
        // decided; one whose device's rest is no longer its own (another in front, or a member
        // fenced or held by a player) leaves the device alone, as a pause that came meanwhile
        // (Workflow #526 rest quiet: so does one whose device's front is down by now).
        let withheld = matches!(
            self.member_rest(pending.instance_id, &self.device_front_states()?)?,
            Some(MemberRest::Withheld | MemberRest::Down)
        );
        if paused || queued || outdated || withheld || self.fatal.is_shutdown_requested() {
            let kept = self.end_idle_action(pending, |planner| planner.abandoned(alias));
            let released = self.release_host_key(&key);
            return self
                .contain_idle_ends(pending.instance_id, released, kept, None)
                .unwrap_or(Ok(()));
        }
        // Workflow #526 A2: a handset is read again on the key as its rest was decided; one that
        // may no longer rest gives this idle stretch up: its key released before the planner learns
        // it (as a rest's end), nothing recorded and nothing sent to it.
        if self.handset_rest(pending.instance_id, alias, true)? == Some(HandsetRest::Unready) {
            let released = self.release_host_key(&key);
            let kept = self.end_idle_action(pending, |planner| planner.rest_forgone(alias));
            return self
                .contain_idle_ends(pending.instance_id, released, kept, None)
                .unwrap_or(Ok(()));
        }
        let claim = key.request.clone();
        let validated = claim.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        // Workflow #526 standby: the package the check decided, in the return-home package's place.
        if let Some(package_id) = &pending.standby {
            return self.carry_out_standby(pending, package_id, within_ms, key, links);
        }
        // The registry is read now; a broken game root is recorded with its own outcome and no
        // rest runs.
        let found = match &pending.identity {
            Some((game, server)) => self.ladder_return_home(game, server),
            None => Ok(None),
        };
        let found = match found {
            Ok(found) => found,
            Err(error) => return self.end_unrun_rest(pending, &key, links, Some(error), false),
        };
        let Some(found) = found else {
            return self.end_unrun_rest(pending, &key, links, None, true);
        };
        let request = ContainedTaskRequest::new(found.binding.package_path()).and_then(|request| {
            request.with_response_deadline_ms(
                within_ms.min(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS),
            )
        });
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                let refused = RuntimeHostError::relayed_request(
                    error.code().as_str(),
                    IdleLocation::Action.as_str(),
                    RuntimeErrorCode::InvalidRequest,
                );
                return self.end_unrun_rest(pending, &key, links, Some(refused), false);
            }
        };
        let package = PendingStartupPackage {
            instance_id: pending.instance_id,
            instance_alias: pending.instance_alias.clone(),
            request,
            causation_id: pending.causation_id,
            control_request_id: *self
                .events
                .issuer()
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?
                .transport(),
            run: HostPackageRun::IdleReturnHome,
            recovery_rung: false,
            configured_return_home: None,
            standby: None,
        };
        // Workflow #526 standby read: how often the device was acted on before the run, whose begin
        // is the one more, as of a standby package's (`carry_out_standby`).
        let acts = self.device_acts(pending.instance_id)?;
        // The run records its own failure (`runtime.failed`) and releases the key once.
        let ran = self.run_package_on_key(&package, &mut key, None);
        let released = self.release_host_key(&key);
        // Workflow #526 standby read: whether the run got home, which a status says: not one that
        // completed on a page its package marks `busy` (`BusyEnd`), an activity still in progress.
        // The planner takes either end of a rest at home for the stretch's one rest.
        let kept = self.end_idle_action(pending, |planner| match &ran {
            Ok(Ok((_, None))) => planner.home_reached(alias, acts.saturating_add(1)),
            _ => planner.finished(alias, IdleEnd::NotPerformed),
        });
        let ended = self.contain_idle_ends(pending.instance_id, released, kept, Some(&links));
        match ran? {
            Err(_recorded) => ended.unwrap_or(Ok(())),
            Ok(_) => match ended {
                Some(ended) => ended,
                None => self.record_idle(
                    links,
                    idle_outcome(
                        alias,
                        REST_IDLE_ACTION,
                        IdleLocation::Action,
                        pending.next_due_unix_ms,
                        None,
                    ),
                ),
            },
        }
    }

    /// Workflow #526 standby (`contracts/runtime-config.md`, "The standby package"): a granted rest
    /// whose instance names the standby package `package_id`, on `key`, every condition of the rest
    /// read again there: the package runs once as the return-home package would, its response
    /// deadline `within_ms`, and the instance is left on its last screen: only the key is given
    /// back. The planner learns how it ended after the key's release. Completed, the instance is
    /// rested until its device is acted on more often than its own run did
    /// (`IdlePlanner::standby_left`; the count is read on the key before the run, whose begin is the
    /// one more), and one `instance_idle_action` names the package. A run that did not complete is
    /// recorded as every host run's failure; a package that may not be a standby package now is not
    /// run and nothing is sent (`standby_request`, then the run's own preparation,
    /// `judge_standby_run`). Either sets it aside (`IdlePlanner::standby_failed`): one
    /// `instance_idle_standby_set_aside`, and the next check rests the instance at home. A run a
    /// person's pause stopped ([`StandbyEnd::Paused`]) sets nothing aside
    /// (`IdlePlanner::standby_paused`): its own records stand, and the instance rests by the package
    /// again once it is free.
    fn carry_out_standby(
        &self,
        pending: &PendingIdleAction,
        package_id: &str,
        within_ms: u64,
        mut key: HostKey,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        let alias = pending.instance_alias.as_str();
        let acts = self.device_acts(pending.instance_id)?;
        let judgement = std::sync::Arc::new(super::standby::StandbyJudgement::default());
        let request = self.standby_request(
            pending.identity.as_ref(),
            package_id,
            within_ms.min(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS),
        );
        let ran = match request {
            Ok(Ok(request)) => {
                let package = PendingStartupPackage {
                    instance_id: pending.instance_id,
                    instance_alias: pending.instance_alias.clone(),
                    request,
                    causation_id: pending.causation_id,
                    control_request_id: *self
                        .events
                        .issuer()
                        .mint_request_id()
                        .map_err(|_| runtime_identifier_error())?
                        .transport(),
                    run: HostPackageRun::IdleStandby,
                    recovery_rung: false,
                    configured_return_home: None,
                    standby: Some(std::sync::Arc::clone(&judgement)),
                };
                self.run_package_on_key(&package, &mut key, None)
                    .map(|ran| match ran {
                        Ok(_) => StandbyEnd::Left,
                        Err(code)
                            if spelled(code, &[RuntimeErrorCode::ContainedTaskPaused.code()]) =>
                        {
                            StandbyEnd::Paused
                        }
                        Err(_) => StandbyEnd::Failed,
                    })
            }
            Ok(Err(refusal)) => {
                judgement.refuse(refusal);
                Ok(StandbyEnd::Failed)
            }
            Err(error) => Err(error),
        };
        let end = ran.as_ref().copied().unwrap_or(StandbyEnd::Failed);
        let released = self.release_host_key(&key);
        let now = self.runtime_clock_sample();
        let mut set_aside = None;
        let kept = self.end_idle_action(pending, |planner| match (end, &now) {
            (StandbyEnd::Left, _) => planner.standby_left(alias, acts.saturating_add(1)),
            (StandbyEnd::Paused, _) => planner.standby_paused(alias),
            (StandbyEnd::Failed, Ok(now)) => {
                set_aside = planner.standby_failed(alias, now.unix_ms);
            }
            (StandbyEnd::Failed, Err(_)) => planner.finished(alias, IdleEnd::NotPerformed),
        });
        let kept = match now {
            Err(error) if end == StandbyEnd::Failed => kept.and(Err(error)),
            _ => kept,
        };
        let ended = self.contain_idle_ends(pending.instance_id, released, kept, Some(&links));
        if let Some(set_aside) = set_aside {
            self.record_standby_set_aside(
                pending.instance_id,
                alias,
                IdleLocation::Action,
                &set_aside,
                judgement.refusal(),
            )?;
        }
        ran?;
        match ended {
            Some(ended) => ended,
            None if end == StandbyEnd::Left => self.record_idle(
                links,
                idle_outcome(
                    alias,
                    STANDBY_IDLE_ACTION,
                    IdleLocation::Action,
                    pending.next_due_unix_ms,
                    None,
                )
                .package_id(package_id),
            ),
            None => Ok(()),
        }
    }

    /// Workflow #526 standby: the one `instance_idle_standby_set_aside` (warning) of a standby
    /// package the planner set aside, told at `operation` (`standby_set_aside_outcome`). A record
    /// that fails is this instance's failure (#419).
    fn record_standby_set_aside(
        &self,
        instance_id: InstanceId,
        alias: &str,
        operation: IdleLocation,
        set_aside: &StandbySetAside,
        refusal: Option<&StandbyRefusal>,
    ) -> RuntimeHostResult<()> {
        let outcome = standby_set_aside_outcome(alias, operation, set_aside, refusal);
        match self.record_idle(self.idle_links(instance_id)?, outcome) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)
            }
        }
    }

    /// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): a granted
    /// move of the device of `pending`'s member to it, on `key`. Every condition is read again there:
    /// the member still the one the device is told to rest on, nothing holding it (a pause, a
    /// blackout, a person's wait, a fence) and no request queued, its handset able to rest, something
    /// dispatchable on it, the front what the check found (`from`, [`Self::rest_here_front`]), the
    /// device's latest plans with no work due or closer than the gap (`idle_step_stands`) and (fix
    /// round 1) the device still in no one's use since `since_unix_ms`, acted on no more often than
    /// `worked`. One that no longer holds gives the move up, nothing sent and nothing recorded, as a
    /// rest is.
    ///
    /// Then the switch (`HostShared::switch_to_rest`). The planner learns its end after the key's
    /// release. The member started: one `instance_idle_action` (`idle_action` `rest_here`). The device
    /// left to whoever uses it: one `instance_idle_rest_withheld` with why, and since when the device
    /// had been in no one's use (`since_unix_ms`); fix round 1: a screen dark or locked sets the move
    /// aside as a failure does and is recorded once until work holds the device
    /// (`IdlePlanner::here_unready`), and a hold that came right before the stop records nothing. A
    /// failure is recorded as itself (`application_switch_failed`; the steps before it recorded their
    /// own) and contained to the instance, and the move is set aside: one
    /// `instance_idle_rest_here_set_aside`; but not one whose startup package a person's pause stopped.
    /// Neither starts a cooldown, a ladder or a series of failed switches, so the device's next
    /// dispatch switches as it would have. Fix round 1: a failed move that had stopped the member in
    /// front asks once for it to be started again ([`Self::request_rest_back`]). Fix round 3 (the second
    /// review's S1, S2 and S4): so does one that failed in any way once it had asked for that stop,
    /// whatever came of the stop, and one from a front left down for the member a move before it had
    /// stopped (`left_stopped`); and one a person's pause stopped after its stop, which brings nothing
    /// back, says so (`instance_idle_rest_here_not_back`). No member is left stopped with nothing said.
    fn carry_out_rest_here(
        &self,
        pending: &PendingIdleAction,
        from: HereFront,
        (since_unix_ms, worked): (u64, u64),
        left_stopped: Option<InstanceId>,
        key: &HostKey,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        self.idle_rest_on_key_for_test();
        let instance_id = pending.instance_id;
        let alias = pending.instance_alias.as_str();
        let fronts = self.device_front_states()?;
        let front = fronts
            .get(&self.device_key(instance_id))
            .copied()
            .filter(|_| !self.fatal.is_shutdown_requested());
        let began = match front {
            Some(front)
                if self.rest_here_front(instance_id, &fronts)? == from
                    && self.rest_here_stands(pending, (since_unix_ms, worked))? =>
            {
                match front {
                    DeviceFront::Member(front) => RestFrom::Front(front),
                    DeviceFront::Down => RestFrom::Down,
                }
            }
            _ => {
                let released = self.release_host_key(key);
                let kept = self.end_idle_action(pending, |planner| planner.here_left(alias));
                return self
                    .contain_idle_ends(instance_id, released, kept, None)
                    .unwrap_or(Ok(()));
            }
        };
        let (links, switched, stopped) = self.switch_on_key(instance_id, key, began)?;
        // A person's pause that stopped the startup package failed nothing of the member's.
        let stopped_by_pause = matches!(&switched, Ok(Err(error))
        if error
            .outcome()
            .value("failure_code")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|code| {
                spelled(code, &[RuntimeErrorCode::ContainedTaskPaused.code()])
            }));
        let failed = !stopped_by_pause && !matches!(&switched, Ok(Ok(_)));
        // Fix round 1: a screen found dark or locked is set aside as a failure is.
        let unready = matches!(
            &switched,
            Ok(Ok(RestSwitched::LeftAlone((IdleHold::HandsetUnready, _))))
        );
        // Fix round 1: the member to bring back after a failure: the one this move asked to stop (fix
        // round 3: whatever came of that stop, or the one a move before it had stopped), and how often
        // the device had been acted on by then.
        let to_bring_back = stopped.or(left_stopped).filter(|_| failed);
        let worked_by_then = self.device_worked(instance_id)?;
        let released = self.release_host_key(key);
        let now = self.runtime_clock_sample();
        let mut set_aside = None;
        let mut said_before = false;
        let kept = self.end_idle_action(pending, |planner| match (&switched, &now) {
            (Ok(Ok(RestSwitched::Started)), _) => planner.here_in_front(alias),
            (_, Ok(now)) if failed => {
                set_aside = planner.here_failed(alias, now.unix_ms, to_bring_back);
            }
            (_, Ok(now)) if unready => said_before = !planner.here_unready(alias, now.unix_ms),
            _ => planner.here_left(alias),
        });
        let kept = match now {
            Err(error) if failed || unready => kept.and(Err(error)),
            _ => kept,
        };
        let ended = self
            .contain_idle_ends(instance_id, released, kept, Some(&links))
            .unwrap_or(Ok(()));
        let told = match switched {
            Err(error) => Err(error),
            Ok(Err(error)) => self.contain_idle_failure(instance_id, error, links),
            Ok(Ok(RestSwitched::Started)) => self.record_idle(
                links,
                idle_outcome(
                    alias,
                    HERE_IDLE_ACTION,
                    IdleLocation::Action,
                    pending.next_due_unix_ms,
                    None,
                ),
            ),
            Ok(Ok(RestSwitched::Held(_))) => Ok(()),
            Ok(Ok(RestSwitched::LeftAlone(_))) if said_before => Ok(()),
            Ok(Ok(RestSwitched::LeftAlone(left))) => {
                self.record_rest_left(pending, links, since_unix_ms, &left)
            }
        };
        // The failure's own record comes first, which this one points to.
        if let Some(set_aside) = set_aside {
            self.record_here_set_aside(instance_id, alias, IdleLocation::Action, set_aside)?;
        }
        // Fix round 3: before the failure is returned, whatever it was.
        let brought_back = match (to_bring_back, stopped) {
            (Some(member), _) => {
                self.request_rest_back(pending, member, (since_unix_ms, worked_by_then))
            }
            (None, Some(member)) if stopped_by_pause => {
                let held = (
                    self.idle_pause_hold(instance_id, alias)?,
                    Some(alias.to_owned()),
                );
                self.record_left_stopped(member, &held)
            }
            _ => Ok(()),
        };
        brought_back.and(ended).and(told)
    }

    /// Workflow #526 rest here, fix round 3: `member`, which a move a person's pause then stopped had
    /// stopped, is not brought back: its `instance_idle_rest_here_not_back`, naming that pause (`held`).
    fn record_left_stopped(&self, member: InstanceId, held: &LeftAlone) -> RuntimeHostResult<()> {
        match self.registered_alias(member)? {
            Some(alias) => self.record_rest_not_back(member, &alias, Some(held)),
            None => Ok(()),
        }
    }

    /// Workflow #526 rest here: the idle check's switch to `instance_id` from what `from` says, on its
    /// claim's `key` (`HostShared::switch_to_rest`): the claim's links, how the switch ended and (fix
    /// round 3) the member whose stop it asked for.
    fn switch_on_key(
        &self,
        instance_id: InstanceId,
        key: &HostKey,
        from: RestFrom,
    ) -> RuntimeHostResult<(EventLinksDraft, RestSwitchEnd, Option<InstanceId>)> {
        let validated = key.request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let links = self.events.request_links(
            &validated,
            Some(instance_id),
            Some(key.token.lease_id()),
            None,
        );
        let mut stopped = None;
        let switched = self.switch_to_rest(
            links.clone(),
            &validated,
            &key.token,
            key.connection_id,
            from,
            &mut stopped,
        );
        Ok((links, switched, stopped))
    }

    /// Workflow #526 rest here: one `instance_idle_rest_withheld` at the action's operation: the switch
    /// `pending` asked for left the device to whoever uses it, for `hold` (of `member`), the device
    /// having been in no one's use since `since_unix_ms`.
    fn record_rest_left(
        &self,
        pending: &PendingIdleAction,
        links: EventLinksDraft,
        since_unix_ms: u64,
        (hold, member): &LeftAlone,
    ) -> RuntimeHostResult<()> {
        let action = self
            .idle_settings(pending.instance_id)?
            .map_or(IdleAction::None, |config| config.action);
        let withheld = RestWithheld {
            hold: *hold,
            since_unix_ms,
            next_occurrence_unix_ms: pending.next_due_unix_ms,
        };
        self.record_idle(
            links,
            rest_withheld_outcome(
                &pending.instance_alias,
                IdleLocation::Action,
                action,
                &withheld,
                member.as_deref(),
                None,
                None,
            ),
        )
    }

    /// Workflow #526 rest here, fix round 1 (the coordinator's ruling on the review's first open
    /// question): the move `moved` stopped `stopped` and could not start its own member, so nothing in
    /// front keeps a handset's screen on. Asks once for `stopped` to be started again, on a claim of its
    /// own ([`Self::carry_out_rest_back`]), `worked` being how often the device had been acted on when
    /// the move failed. A claim that cannot be queued leaves it stopped
    /// (`instance_idle_rest_here_not_back`).
    fn request_rest_back(
        &self,
        moved: &PendingIdleAction,
        stopped: InstanceId,
        (since_unix_ms, worked): (u64, u64),
    ) -> RuntimeHostResult<()> {
        let Some(alias) = self.registered_alias(stopped)? else {
            return Ok(());
        };
        let asked = self.request_idle_action(PendingIdleAction {
            instance_id: stopped,
            instance_alias: alias.clone(),
            work: IdleWork::RestBack {
                moved_to: moved.instance_id,
                since_unix_ms,
                worked,
            },
            next_due_unix_ms: moved.next_due_unix_ms,
            wake_at_unix_ms: None,
            min_gap_ms: moved.min_gap_ms,
            readings_apart: false,
            standby: None,
            identity: None,
            causation_id: self
                .events
                .issuer()
                .mint_causation_id()
                .map_err(|_| runtime_identifier_error())?,
            relief: None,
            end_told: std::sync::Arc::default(),
        });
        let Err(error) = asked else {
            return Ok(());
        };
        self.contain_idle_failure(stopped, error, self.idle_links(stopped)?)?;
        self.record_rest_not_back(stopped, &alias, None)
    }

    /// Workflow #526 rest here, fix round 1: `pending`'s member, stopped by a move to `moved_to` that
    /// then failed, started again on `key`, by the move's own switch (`HostShared::switch_to_rest`,
    /// [`RestFrom::Failed`]): nothing woken, unlocked or held. Fix round 2: whatever else is in front,
    /// it is started over it, as the move's own start is (`HostShared::note_taken_meanwhile`). Tried
    /// once. Started: in front, one `instance_idle_action` (`idle_action` `rest_here_back`). In front
    /// already, opened by somebody: one `instance_idle_rest_withheld`. A start that failed, recorded as
    /// itself, and one a hold or a dark or locked screen kept from being tried: one
    /// `instance_idle_rest_here_not_back`.
    ///
    /// Fix round 3 (the second review's S1): the device acted on meanwhile, more often than `worked`,
    /// keeps nothing from being tried (a link that broke and came back counts as an act), but nothing
    /// is started then where the read tells nothing in front (`front_unknown`). Only work that put a
    /// member in front has the device: another member there is one `instance_idle_rest_here_not_back`
    /// too (`other_in_front`), itself there nothing.
    fn carry_out_rest_back(
        &self,
        pending: &PendingIdleAction,
        moved_to: InstanceId,
        (since_unix_ms, worked): (u64, u64),
        key: &HostKey,
    ) -> RuntimeHostResult<()> {
        #[cfg(test)]
        self.idle_rest_on_key_for_test();
        let instance_id = pending.instance_id;
        let alias = pending.instance_alias.as_str();
        let taken_by = match self
            .device_front_states()?
            .get(&self.device_key(instance_id))
        {
            Some(DeviceFront::Member(member)) => Some(*member),
            Some(DeviceFront::Down) | None => None,
        };
        let switched = if taken_by.is_none() && !self.fatal.is_shutdown_requested() {
            let acted = self.device_worked(instance_id)? != worked;
            let from = RestFrom::Failed { moved_to, acted };
            Some(self.switch_on_key(instance_id, key, from)?)
        } else {
            None
        };
        let released = self.release_host_key(key);
        let kept = self.end_idle_action(pending, |_| {});
        let ended = self
            .contain_idle_ends(instance_id, released, kept, None)
            .unwrap_or(Ok(()));
        let Some((links, switched, _)) = switched else {
            let told = match taken_by.filter(|member| *member != instance_id) {
                Some(member) => {
                    let held = (IdleHold::OtherInFront, self.registered_alias(member)?);
                    self.record_rest_not_back(instance_id, alias, Some(&held))
                }
                None => Ok(()),
            };
            return ended.and(told);
        };
        let told = match switched {
            // Fix round 3: a failure of the Runtime's own records, which the worker records.
            Err(error) => self
                .record_rest_not_back(instance_id, alias, None)
                .and(Err(error)),
            Ok(Err(error)) => self
                .contain_idle_failure(instance_id, error, links)
                .and_then(|()| self.record_rest_not_back(instance_id, alias, None)),
            Ok(Ok(RestSwitched::Started)) => self.record_idle(
                links,
                idle_outcome(
                    alias,
                    BACK_IDLE_ACTION,
                    IdleLocation::Action,
                    pending.next_due_unix_ms,
                    None,
                ),
            ),
            Ok(Ok(
                RestSwitched::Held(held)
                | RestSwitched::LeftAlone(held @ (IdleHold::HandsetUnready, _)),
            )) => self.record_rest_not_back(instance_id, alias, Some(&held)),
            Ok(Ok(RestSwitched::LeftAlone(left))) => {
                self.record_rest_left(pending, links, since_unix_ms, &left)
            }
        };
        ended.and(told)
    }

    /// Workflow #526 rest here, fix round 2: one `instance_idle_rest_here_taken_meanwhile` (info) under
    /// `links`: the idle check's switch is about to start `alias` over `application_id`, which showed
    /// in front after the stop (`HostShared::note_taken_meanwhile`).
    pub(super) fn record_rest_taken(
        &self,
        links: EventLinksDraft,
        alias: &str,
        application_id: &str,
    ) -> RuntimeHostResult<()> {
        self.record_idle(
            links,
            Outcome::new(IdleCode::RestHereTakenMeanwhile)
                .operation(IdleLocation::Action)
                .alias(alias)
                .application_id(application_id),
        )
    }

    /// Workflow #526 rest here, fix round 1: the one `instance_idle_rest_here_not_back` (warning) of
    /// `alias`, which a failed move left stopped, with what kept its start from being tried (`held`).
    fn record_rest_not_back(
        &self,
        instance_id: InstanceId,
        alias: &str,
        held: Option<&LeftAlone>,
    ) -> RuntimeHostResult<()> {
        let outcome = Outcome::new(IdleCode::RestHereNotBack)
            .operation(IdleLocation::Action)
            .alias(alias);
        let outcome = match held {
            Some((hold, Some(member))) => outcome.idle_hold(*hold).idle_hold_alias(member.as_str()),
            Some((hold, None)) => outcome.idle_hold(*hold),
            None => outcome,
        };
        self.record_idle(self.idle_links(instance_id)?, outcome)
    }

    /// Workflow #526 rest here: whether the move `pending` asked for still stands on its claim's key by
    /// what the member itself shows ([`Self::carry_out_rest_here`]): all but what is in front. Fix
    /// round 1 (the review's S6): and the device still in no one's use since `since_unix_ms`, for the
    /// gap in effect now: acted on no more often than `worked`, what the check read.
    fn rest_here_stands(
        &self,
        pending: &PendingIdleAction,
        (since_unix_ms, worked): (u64, u64),
    ) -> RuntimeHostResult<bool> {
        let instance_id = pending.instance_id;
        let alias = pending.instance_alias.as_str();
        let gate = self.routine_gate(instance_id)?;
        let queued = lock(&self.scheduler, IdleLocation::Action)?.queued_count(instance_id) > 0;
        let Some(gaps) = self.rest_here_in_effect(instance_id)? else {
            return Ok(false);
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        if gate.routine_held()
            || gate.blackout()
            || queued
            || self.device_worked(instance_id)? != worked
            || now_unix_ms.saturating_sub(since_unix_ms) < gaps.return_home_min_gap_ms
            || self.handset_rest(instance_id, alias, true)? == Some(HandsetRest::Unready)
        {
            return Ok(false);
        }
        let not_run = lock(self.policy()?, IdleLocation::Action)?.idle_not_run(alias);
        Ok(!not_run.undispatchable && self.idle_step_stands(pending)?)
    }

    /// Workflow #526 rest here: the one `instance_idle_rest_here_set_aside` (warning) of a move the
    /// planner set aside, told at `operation` (`here_set_aside_outcome`). A record that fails is this
    /// instance's failure (#419).
    fn record_here_set_aside(
        &self,
        instance_id: InstanceId,
        alias: &str,
        operation: IdleLocation,
        set_aside: HereSetAside,
    ) -> RuntimeHostResult<()> {
        let outcome = here_set_aside_outcome(alias, operation, set_aside);
        match self.record_idle(self.idle_links(instance_id)?, outcome) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)
            }
        }
    }

    /// IDLE-2: the end of a rest that ran no package: the key released, the instance rested for
    /// this idle stretch, then `failure` (a refused request, or a failure of the registry's read
    /// the Runtime may not survive) contained to the instance (#419), or, `undeclared`, the game
    /// declaring no return-home package for the instance's server: one
    /// `instance_idle_action_unsupported` (`idle_action` `return_home`, `member` `maintenance`)
    /// the first time this start.
    fn end_unrun_rest(
        &self,
        pending: &PendingIdleAction,
        key: &HostKey,
        links: EventLinksDraft,
        failure: Option<RuntimeHostError>,
        undeclared: bool,
    ) -> RuntimeHostResult<()> {
        let alias = pending.instance_alias.as_str();
        let released = self.release_host_key(key);
        let mut first = false;
        let kept = self.end_idle_action(pending, |planner| {
            if undeclared {
                first = planner.note_rest_undeclared(alias);
            }
            planner.finished(alias, IdleEnd::NotPerformed);
        });
        if let Some(ended) =
            self.contain_idle_ends(pending.instance_id, released, kept, Some(&links))
        {
            return ended;
        }
        if let Some(failure) = failure {
            return self.contain_idle_failure(pending.instance_id, failure, links);
        }
        if !first {
            return Ok(());
        }
        let warned = self.record_idle(
            self.idle_links(pending.instance_id)?,
            Outcome::new(IdleCode::Unsupported)
                .operation(IdleLocation::Action)
                .alias(alias)
                .idle_action(REST_IDLE_ACTION)
                .member(REST_DECLARATION_MEMBER),
        );
        match warned {
            Ok(()) => Ok(()),
            Err(error) => self.contain_idle_failure(pending.instance_id, error, links),
        }
    }

    /// The two ends of an idle action: the key's release (`released`; `Ok` when the action's own
    /// path ended the key's hold, as `stop_emulator`'s does) and the `host.idle_state` record
    /// (`kept`). Each failure goes through the one decision point for this instance (#419), the
    /// release's first, under `links` (an action carried out: its claim's request links; none: the
    /// instance's idle links), so neither is lost when both fail: review L-4 for the record,
    /// review N-3 for an action not carried out (on its key it met a pause or work), review N-5
    /// for one carried out (`finished`). `None` when neither failed; otherwise the first failure
    /// the Runtime does not survive is the error.
    fn contain_idle_ends(
        &self,
        instance_id: InstanceId,
        released: RuntimeHostResult<()>,
        kept: RuntimeHostResult<()>,
        links: Option<&EventLinksDraft>,
    ) -> Option<RuntimeHostResult<()>> {
        let failures = [released, kept]
            .into_iter()
            .filter_map(Result::err)
            .collect::<Vec<_>>();
        if failures.is_empty() {
            return None;
        }
        let links = match links {
            Some(links) => links.clone(),
            None => match self.idle_links(instance_id) {
                Ok(links) => links,
                Err(error) => return Some(Err(error)),
            },
        };
        let mut ended = Ok(());
        for failure in failures {
            let contained = self.contain_idle_failure(instance_id, failure, links.clone());
            if ended.is_ok() {
                ended = contained;
            }
        }
        Some(ended)
    }

    /// IDLE-1P (#405): the planner learns how the action `pending` asked for ended (`end`), and the
    /// closed instances are kept again for the next start. Workflow #526 rest plan (0.12.180): from
    /// then on its worker tells the planner nothing more of it ([`Self::end_untold_idle_action`]).
    fn end_idle_action(
        &self,
        pending: &PendingIdleAction,
        end: impl FnOnce(&mut IdlePlanner),
    ) -> RuntimeHostResult<()> {
        let mut planner = lock(&self.idle, IdleLocation::Action)?;
        end(&mut planner);
        pending
            .end_told
            .store(true, std::sync::atomic::Ordering::Release);
        self.keep_idle_state(&mut planner)
    }

    /// Workflow #526 rest plan (0.12.180; the work order's item 4): the end of an idle action or a
    /// rest whose payload ended, with an error its worker contains or a panic, before it told the
    /// planner its end (`watch`, read by the worker before the payload ran): told now as not
    /// performed, as a failure before anything was sent is told. Its claim's key is the worker's
    /// to release. Before, the instance stayed acting or resting, which no check leaves, until the
    /// Runtime's next start, and nothing said so. A rest so ended counts as the idle stretch's rest
    /// (work on the instance starts the next stretch, which may rest), an action leaves the instance
    /// as it is until work holds it; then the closed instances are kept again. Nothing when the
    /// payload told its end itself: what the planner holds of the instance may be a later step's.
    pub(super) fn end_untold_idle_action(&self, watch: &IdleEndWatch) -> RuntimeHostResult<()> {
        if watch.told.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        // Workflow #526 standby: a rest on the standby package so ended sets it aside, as one whose
        // run failed.
        if watch.standby {
            let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
            let set_aside =
                lock(&self.idle, IdleLocation::Action)?.standby_failed(&watch.alias, now_unix_ms);
            if let Some(set_aside) = set_aside {
                self.record_standby_set_aside(
                    watch.instance_id,
                    &watch.alias,
                    IdleLocation::Action,
                    &set_aside,
                    None,
                )?;
            }
        }
        // Workflow #526 rest here: so does a move of the device.
        if watch.moves_here {
            let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
            let set_aside = lock(&self.idle, IdleLocation::Action)?.here_failed(
                &watch.alias,
                now_unix_ms,
                None,
            );
            if let Some(set_aside) = set_aside {
                self.record_here_set_aside(
                    watch.instance_id,
                    &watch.alias,
                    IdleLocation::Action,
                    set_aside,
                )?;
            }
        }
        let mut planner = lock(&self.idle, IdleLocation::Action)?;
        planner.finished(&watch.alias, IdleEnd::NotPerformed);
        self.keep_idle_state(&mut planner)
    }

    /// IDLE-3 (#447, register §1.332): whether the step `pending` asked for still stands on its
    /// claim's key by the scheduler's latest plan, read again there with whether it counts the end
    /// of every run the policy dispatched on the instance, under one policy guard
    /// (`idle_action::stands_on_key`). A step that no longer stands is left undone as for a pause
    /// that came meanwhile: the planner's `abandoned`, nothing sent, no record of an action.
    /// Workflow #526 A3a: for a member of a device group of several, the plans of the members of
    /// its device that `plan_aliases` names now (fix round 1: none a scheduling pause holds but its
    /// own; rest undispatchable: nor another whose tasks the latest evaluation held whole,
    /// `PolicyHost::idle_not_run`, as the check leaves it out), read together as the check read them
    /// (`idle_action::device_plan`).
    fn idle_step_stands(&self, pending: &PendingIdleAction) -> RuntimeHostResult<bool> {
        let aliases = self.plan_aliases(pending.instance_id, &pending.instance_alias)?;
        let members = {
            let policy = lock(self.policy()?, IdleLocation::Action)?;
            aliases
                .iter()
                .filter(|alias| {
                    **alias == pending.instance_alias || !policy.idle_not_run(alias).undispatchable
                })
                .map(|alias| (policy.idle_plan(alias), !policy.idle_runs_counted(alias)))
                .collect::<Vec<_>>()
        };
        let (plan, run_uncounted) = crate::idle_action::device_plan(&members);
        // #486 ASLEEP-3 fix round 2 (register §1.512, ruling 4): the ordinary check's action on an
        // instance the start restored closed is held to the plan's tasks alone, as it was decided.
        let plan = if pending.readings_apart {
            plan.map(crate::idle_action::IdlePlan::without_reading)
        } else {
            plan
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        Ok(crate::idle_action::stands_on_key(
            plan,
            run_uncounted,
            pending.min_gap_ms,
            now_unix_ms,
        ))
    }

    /// #503 MEM-R (register §1.561): whether relief's stop still stands on its claim's key, and
    /// with what it is told: the scheduler's latest plan counts the end of every run the policy
    /// dispatched on the instance (`PolicyHost::idle_runs_counted`; no plan, no evaluated cycle
    /// since the start, leaves it as it was chosen, as [`crate::idle_action::stands_on_key`]
    /// does); then (fix round 1, ruling 4) the host's commit, read once more with the gate's own
    /// read (`read_commit`), is still below the line in effect now. The stop then goes on, told
    /// with that reading, that line and the cause relief chose it for. At or above the line, with
    /// relief off by now, or when the read fails (a guard that cannot see stops nothing), it does
    /// not stand: the caller abandons it as every action abandoned on its key, and nothing of
    /// relief is told for it. A pause, a queued request and a shutdown are read beside it as for
    /// every action.
    fn relief_stands_on_key(
        &self,
        pending: &PendingIdleAction,
    ) -> RuntimeHostResult<Option<super::emulator_relief::ReliefStop>> {
        let Some(chosen) = pending.relief else {
            return Ok(None);
        };
        let alias = pending.instance_alias.as_str();
        let counted = {
            let policy = lock(self.policy()?, IdleLocation::Action)?;
            policy.idle_plan(alias).is_none() || policy.idle_runs_counted(alias)
        };
        if !counted {
            return Ok(None);
        }
        let Some(line_bytes) = self.emulator_start_gate_settings()?.relief_line_bytes() else {
            return Ok(None);
        };
        Ok(self
            .read_commit()
            .ok()
            .filter(|sample| sample.available_bytes < line_bytes)
            .map(|sample| super::emulator_relief::ReliefStop {
                sample,
                line_bytes,
                cause: chosen.cause,
            }))
    }

    /// #503 MEM-R (register §1.561; `contracts/emulator-control.md`, "Relief below the start
    /// gate"): relief's choice once the host's available commit (`sample`) stayed below the line
    /// in effect (`line_bytes`) for the confirm time, and its stop. Of the instances the idle check
    /// plans for, each whose emulator runs, whose idle action in effect may stop it and on which
    /// nothing runs or is held (`IdlePlanner::may_relieve`, on the view the idle check reads,
    /// `idle_view`) and no fence lies; first one blocked at its entry, the longest-blocked first,
    /// then the one whose next wake is farthest (none counts as farthest). Relief's last resort
    /// (0.12.195, the owner's ruling of 12-27): with none of those left, by the same conditions and in
    /// the same order one whose idle action in effect keeps its emulator on (`none`, `return_home`,
    /// `close_app`; `IdlePlanner::may_relieve_always_on`), its stop told `always_on`. Fix round 1: only
    /// when `last_resort_due` (`ReliefMemory::last_resort_due`); before, nothing is chosen and nothing
    /// told (`LastResortWaits`). An instance only a wake no run answered keeps relief from is said once
    /// for that wake (`relief_withheld_outcome`), one of the last resort when no other could be
    /// chosen. The one chosen takes
    /// the idle plan's stop: the planner acts on `stop_emulator` with its wake from the plan (its
    /// next due time less the wake lead; `IdlePlanner::relief_wake`, for one asleep already no later
    /// than the wake it owes) and the action's emulator-control claim is queued, as for
    /// an action the check decided, so the instance sleeps and its wake is an automatic start
    /// the start gate holds. `plans`, when given (tests), stand for the scheduler's latest plan of
    /// the instances they name, each counting the end of every run; otherwise they are read under
    /// the policy guard without waiting, and a busy policy leaves the choice to the next sample.
    /// Fix round 1 (ruling 5): with no emulator of such an instance on, nothing is chosen and
    /// nothing is told (`NoneOn`); `Unavailable` is for emulators on of which none may be stopped.
    /// Each lock is taken as the idle check takes it. A failure to queue the claim is this
    /// instance's (#419); only a failure the Runtime does not survive is the error.
    pub(super) fn relief_pick(
        &self,
        sample: actingcommand_host_metrics::CommitSample,
        line_bytes: u64,
        last_resort_due: bool,
        plans: Option<&BTreeMap<String, IdlePlan>>,
    ) -> RuntimeHostResult<super::emulator_relief::ReliefPick> {
        use super::emulator_relief::{ReliefPick, ReliefStop};
        if self.fatal.is_shutdown_requested() || self.lifecycle_draining()? {
            return Ok(ReliefPick::Busy);
        }
        let instances = lock(&self.registered_instances, IdleLocation::Check)?
            .values()
            .filter(|instance| {
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && !instance.inert()
                    && matches!(instance.emulator_state, EmulatorRunningState::On { .. })
                    && !instance.endpoint_pending()
            })
            .map(|instance| (instance.instance_id(), instance.instance_alias.clone()))
            .collect::<Vec<_>>();
        let mut configured = Vec::with_capacity(instances.len());
        for (instance_id, alias) in instances {
            if let Some(config) = self.idle_settings(instance_id)? {
                configured.push((instance_id, alias, config));
            }
        }
        // Fix round 1 (ruling 5): with no emulator of an instance the idle check plans for on,
        // there is nothing to stop and nothing to tell.
        if configured.is_empty() {
            return Ok(ReliefPick::NoneOn);
        }
        let blocked = self.entry_block_gates()?;
        let latest = match plans {
            Some(given) => configured
                .iter()
                .map(|(_, alias, _)| (alias.clone(), (given.get(alias).copied(), false)))
                .collect::<BTreeMap<_, _>>(),
            None => {
                let policy = self.policy()?;
                let read = |policy: &crate::policy_host::PolicyHost| {
                    configured
                        .iter()
                        .map(|(_, alias, _)| {
                            (
                                alias.clone(),
                                (policy.idle_plan(alias), !policy.idle_runs_counted(alias)),
                            )
                        })
                        .collect::<BTreeMap<_, _>>()
                };
                match policy.try_lock() {
                    Ok(policy) => read(&policy),
                    Err(TryLockError::WouldBlock) => return Ok(ReliefPick::Busy),
                    Err(TryLockError::Poisoned(_)) => {
                        return Err(lock_poison_error(IdleLocation::Check));
                    }
                }
            }
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let mut planner = lock(&self.idle, IdleLocation::Check)?;
        let mut chosen = None::<ReliefCandidate>;
        let mut withheld = Vec::new();
        for (instance_id, alias, config) in configured {
            if self.resource_fenced(instance_id)? {
                continue;
            }
            // #479 PERSON fix round 1 (the coordinator's ruling 4): relief may stop a waiting
            // instance's emulator (its life first); its wake is then held owed by the person's
            // wait (`automatic_start_hold`) until a person's word ends it.
            let hold = self.automatic_start_hold_as(&alias, IdleLocation::Check, false)?;
            let (plan, run_uncounted) = latest.get(&alias).copied().unwrap_or((None, false));
            let view = self.idle_view(instance_id, true, hold.is_some(), run_uncounted)?;
            // Relief's last resort: an instance is of one kind or the other by its idle action.
            let always_on = view.may_stop_always_on(config.action);
            let cause = if always_on {
                ReliefCause::AlwaysOn
            } else if blocked.get(&alias).is_some() {
                ReliefCause::EntryBlocked
            } else {
                ReliefCause::Idle
            };
            if planner.relief_withheld(&alias, &config, view, plan, now_unix_ms) {
                withheld.push(ReliefWithheld {
                    instance_id,
                    alias,
                    cause,
                });
                continue;
            }
            if !planner.may_relieve(&alias, &config, view, plan, now_unix_ms)
                && !planner.may_relieve_always_on(&alias, &config, view, plan, now_unix_ms)
            {
                continue;
            }
            let Some(plan) = plan else {
                continue;
            };
            let order = match blocked.get(&alias) {
                Some(gate) => ReliefOrder {
                    always_on,
                    idle: false,
                    blocked_since_unix_ms: gate.since_unix_ms,
                    nearness: 0,
                    alias,
                },
                None => ReliefOrder {
                    always_on,
                    idle: true,
                    blocked_since_unix_ms: 0,
                    // The farthest next due time first; none counts as farthest.
                    nearness: plan.next_due_unix_ms().map_or(0, |due| u64::MAX - due),
                    alias,
                },
            };
            if chosen.as_ref().is_none_or(|best| order < best.order) {
                chosen = Some(ReliefCandidate {
                    order,
                    instance_id,
                    config,
                    plan,
                    cause,
                });
            }
        }
        // Fix round 1: what an unanswered wake keeps relief from, said once for the wake: of the last
        // resort only when its turn has come, no other being free. A record that fails is that
        // instance's failure (#419).
        let last_resort = chosen.as_ref().is_none_or(|best| best.order.always_on);
        for held in withheld {
            if held.cause == ReliefCause::AlwaysOn && !last_resort {
                continue;
            }
            let Some((wake, hold_end)) = planner.take_relief_withheld(&held.alias) else {
                continue;
            };
            if let Err(error) = self.record_idle(
                self.idle_links(held.instance_id)?,
                relief_withheld_outcome(&held.alias, &wake, hold_end, held.cause),
            ) {
                self.contain_idle_failure(
                    held.instance_id,
                    error,
                    self.idle_links(held.instance_id)?,
                )?;
            }
        }
        let Some(ReliefCandidate {
            order,
            instance_id,
            config,
            plan,
            cause,
        }) = chosen
        else {
            return Ok(ReliefPick::Unavailable);
        };
        let always_on = order.always_on;
        if always_on && !last_resort_due {
            return Ok(ReliefPick::LastResortWaits);
        }
        let alias = order.alias;
        // The wake as after an action the check decided, from the plan's next due time (at once
        // when that is now or has passed); fix round 1: one asleep already owes its own too.
        let next_due_unix_ms = plan.next_due_unix_ms();
        let wake_at_unix_ms = planner.relief_wake(&alias, stop_wake_at(&config, next_due_unix_ms));
        let taken = if always_on {
            planner.relieve_always_on(&alias, wake_at_unix_ms)
        } else {
            planner.relieve(&alias, wake_at_unix_ms)
        };
        if !taken {
            return Ok(ReliefPick::Unavailable);
        }
        let pending = PendingIdleAction {
            instance_id,
            instance_alias: alias.clone(),
            work: IdleWork::Act(IdleAction::StopEmulator),
            next_due_unix_ms,
            wake_at_unix_ms,
            min_gap_ms: crate::idle_action::action_min_gap_ms(&config, IdleAction::StopEmulator),
            readings_apart: false,
            standby: None,
            identity: None,
            causation_id: self
                .events
                .issuer()
                .mint_causation_id()
                .map_err(|_| runtime_identifier_error())?,
            relief: Some(ReliefStop {
                sample,
                line_bytes,
                cause,
            }),
            end_told: std::sync::Arc::default(),
        };
        if let Err(error) = self.request_idle_action(pending) {
            // The claim was not queued: nothing was sent, and the instance is again what it was.
            planner.abandoned(&alias);
            self.contain_idle_failure(instance_id, error, self.idle_links(instance_id)?)?;
        }
        // IDLE-1P: the closed instances as relief leaves them, kept for the next start.
        self.keep_idle_state(&mut planner)?;
        Ok(ReliefPick::Stopping(alias))
    }

    /// #503 MEM-3 (register §1.573, ruling 3 with the coordinator's fifth condition): whether the
    /// idle planner's wake could bring `instance_id` (`alias`) back if the ladder's
    /// emulator-restart rung left its emulator stopped (`rung_wake_config`). Judged at the rung's
    /// holding check before its Stop, on the ladder's key and under the instance's admission guard,
    /// and asked again by the hand-off (`sleep_after_rung`).
    pub(super) fn rung_wake_brings_back(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<bool> {
        Ok(self.rung_wake_config(instance_id, alias)?.is_some())
    }

    /// #503 MEM-3 (register §1.573, ruling 3): the idle keys in effect of `instance_id` (`alias`)
    /// when the idle planner's wake could bring it back after the ladder's emulator-restart rung
    /// left its emulator stopped, none when it could not. It asks what relief asks of an instance
    /// it stops, with relief's own functions: the idle check plans for it (its idle keys are in
    /// effect, `idle_settings`); fix round 1, the idle plan may stop its emulator
    /// (`IdleView::may_stop_emulator` of its configured action on the view's own members,
    /// `wakeable_view`: `stop_emulator`, or `auto` allowing that tier, with a startup package and
    /// its `start_emulator` on in effect; never `none` or `close_app`, nor (Workflow #526 A1)
    /// `return_home`); no fence lies on it; and (the coordinator's fifth condition) the planner
    /// holds it in a phase relief's hand-off takes as it is (`IdlePlanner::takes_relief_hand_off`:
    /// active or rested, or woken after `stop_emulator`). The planner's lock is taken here as the
    /// rung's owed startup run takes it under the same guard (`keep_startup_package`). While the
    /// ladder holds the key the planner's phase of the instance can only go from failed or rested
    /// to active (an idle check that finds it in use; relief, an idle action and a wake's claim
    /// need the key or a free instance); what can change between the look before the Stop and the
    /// hand-off is the configuration (a person's instruction) and a fence, which the hand-off's
    /// own look sees.
    fn rung_wake_config(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<Option<actingcommand_runtime_config::IdleConfig>> {
        let Some(config) = self.idle_settings(instance_id)? else {
            return Ok(None);
        };
        if !self
            .wakeable_view(instance_id)?
            .may_stop_emulator(config.action)
            || self.resource_fenced(instance_id)?
            || !lock(&self.idle, IdleLocation::Check)?.takes_relief_hand_off(alias)
        {
            return Ok(None);
        }
        Ok(Some(config))
    }

    /// #503 MEM-3 (register §1.573, ruling 3): the ladder's emulator-restart rung, whose Start the
    /// start gate held after its Stop, leaves the emulator of `instance_id` (`alias`) stopped and
    /// hands the instance to the idle planner exactly as relief's stop does, by relief's own
    /// hand-off. It first asks again whether the planner's wake could bring the instance back
    /// (`rung_wake_config`, fix round 1). Then the instance's queued startup claims are cancelled
    /// (`cancel_queued_startup_claims`, as a stop's hold cancels them), then an active or rested
    /// instance takes the idle plan's stop (`IdlePlanner::relieve`, its wake planned as relief
    /// plans it, `stop_wake_at`, from the scheduler's latest plan read without waiting as relief
    /// reads it; a busy policy leaves the wake to the next check's plan) and that stop's end as
    /// done (`IdlePlanner::finished`), and one woken after `stop_emulator` owes that wake again
    /// (`IdlePlanner::wake_held`, as a wake whose start a hold met); either is kept in
    /// `host.idle_state`. Called on the ladder's worker before the ladder releases its key, under
    /// the instance's admission guard: it takes the policy without waiting, and the scheduler, the
    /// planner and the fact store as the rung's owed startup run takes them there. `true` when the
    /// planner took the instance. `false` when it would not: when the look again says no (an
    /// instruction or a fence since the Stop), nothing was cancelled or changed; when the planner
    /// refused it after the startup claims were cancelled (its phase changed between the look and
    /// the hand-off, which by reading cannot happen while the ladder holds the key), those claims
    /// stay cancelled and the planner is as it was. On `false` the rung starts the emulator and
    /// runs the startup package itself, and says so (`recovery_emulator_start_hand_off_refused`).
    pub(super) fn sleep_after_rung(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<bool> {
        let Some(config) = self.rung_wake_config(instance_id, alias)? else {
            return Ok(false);
        };
        let plan = match self.policy()?.try_lock() {
            Ok(policy) => policy.idle_plan(alias),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Poisoned(_)) => return Err(lock_poison_error(IdleLocation::Check)),
        };
        self.cancel_queued_startup_claims(instance_id)
            .map_err(hand_off_failure)?;
        let mut planner = lock(&self.idle, IdleLocation::Check)?;
        let wake_at_unix_ms = stop_wake_at(&config, plan.and_then(|plan| plan.next_due_unix_ms()));
        let taken = if planner.relieve(alias, wake_at_unix_ms) {
            planner.finished(alias, IdleEnd::Done);
            true
        } else {
            planner.wake_held(alias)
        };
        self.keep_idle_state(&mut planner)?;
        Ok(taken)
    }

    /// `close_app` on the claim's `key`: the declared application, the check that it is the
    /// assigned one, then the existing application stop on the key, which stays with the claim
    /// whatever the stop's result. `Ok(Ok(application))` when it stopped; `Ok(Err(failure))`
    /// when it failed and `failure` is recorded; `Err` for a failure not recorded yet.
    /// `stop_sent` is set when the backend is called (`application_control`): a failure from
    /// there on leaves the application's state unknown.
    fn idle_close_app(
        &self,
        pending: &PendingIdleAction,
        key: &HostKey,
        links: EventLinksDraft,
        stop_sent: &std::cell::Cell<bool>,
        name_refused: &mut bool,
    ) -> RuntimeHostResult<Result<Option<String>, RuntimeHostError>> {
        let alias = pending.instance_alias.as_str();
        let declared = match self.declared_application(pending) {
            Ok(declared) => declared,
            Err(error) => {
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&error),
                    links,
                    None,
                )?;
                return Ok(Err(error));
            }
        };
        // The foreground query itself may connect to the device. Disallow even that query
        // before this claim has checked the emulator under its number.
        if let Err(failure) = self.confirm_emulator_before_access(pending.instance_id) {
            *name_refused = true;
            return Err(*failure.error);
        }
        // The read-only foreground query reports the instance's assigned application.
        let refusal = match self.execution()?.observe_foreground_application(alias) {
            Ok(observation) if observation.assigned == declared => None,
            Ok(observation) => Some(
                idle_error(
                    HostCode::InvalidApplicationIdentity,
                    IdleLocation::Action,
                    pending.instance_id,
                    format!(
                        "instance_alias={alias}; declared={declared}; assigned={}",
                        observation.assigned
                    ),
                )
                .with_outcome_values(|outcome| {
                    outcome.alias(alias).application_id(declared.as_str())
                }),
            ),
            Err(error) => {
                // The ADB baseline is gone, and an adb child or pipe left unconfirmed fences the
                // instance.
                self.invalidate_adb_baseline(pending.instance_id)?;
                let detail = format!("instance_alias={alias}; adb_failed={error}");
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    let mut unconfirmed = RuntimeHostError::fatal(
                        HostCode::ApplicationForegroundUnknown,
                        IdleLocation::Action,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                    .with_native_detail(detail.clone());
                    unconfirmed.lifecycle.instance_id = Some(pending.instance_id);
                    unconfirmed.lifecycle.resource_quiescence =
                        Some(ResourceQuiescence::Unconfirmed);
                    let _fence = self.settle_unconfirmed_adb(
                        unconfirmed,
                        pending.instance_id,
                        links.clone(),
                    )?;
                }
                Some(idle_error(
                    HostCode::ApplicationForegroundUnknown,
                    IdleLocation::Action,
                    pending.instance_id,
                    detail,
                ))
            }
        };
        if let Some(refusal) = refusal {
            self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&refusal),
                links,
                None,
            )?;
            return Ok(Err(refusal));
        }
        let action = actingcommand_contract::ApplicationLifecycleAction::Stop;
        let resolved = self
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?;
        let issuer = self.events.issuer();
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let message = RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(pending.causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: alias.to_owned(),
                holder_id: key.token.holder_id(),
                action,
            },
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let stop = message.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let stop_links = self
            .events
            .request_links(&stop, Some(pending.instance_id), None, None);
        for payload in [
            CommandPayloadDraft::received(action.event_action(), AuditInput::new()),
            CommandPayloadDraft::validated(
                action.event_action(),
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        ] {
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                stop_links.clone(),
                payload,
            )?;
        }
        // Workflow #437 ORD-1c fix round 1 (`contracts/device-group.md`, "The member in front"):
        // Only an attempted backend stop can have changed the front. A refusal before
        // dispatch leaves both the front and the previous wake alone.
        let result = self.application_control(
            &stop,
            &key.token,
            action,
            key.connection_id,
            None,
            ApplicationKey::CheckedStop(Some(stop_sent)),
        );
        if stop_sent.get() {
            self.forget_front(pending.instance_id, super::switch::FrontLoss::Member)?;
        } else if self.other_emulator_holds(pending.instance_id)? {
            *name_refused = true;
        }
        match result {
            Ok(_) => Ok(Ok(Some(declared))),
            Err(mut failure) => {
                if let UnconfirmedResources::Fenced(fence) = self.settle_unconfirmed_resources(
                    &failure.error,
                    Some(pending.instance_id),
                    EventLinksDraft::default(),
                )? {
                    *failure.error = fence;
                    failure.poison_runtime = false;
                }
                if failure.poison_runtime {
                    return Err((*failure.error).into_fatal());
                }
                if failure.error.is_fatal() {
                    return Err(*failure.error);
                }
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    stop_links,
                    None,
                )?;
                Ok(Err(*failure.error))
            }
        }
    }

    /// `stop_emulator` on the claim's `key` through the existing emulator-control path
    /// (`drive_idle_stop`), which records its own failure pair and ends the key's hold.
    /// `Ok(Err(failure))` when the stop failed and `failure` is recorded.
    fn idle_stop_emulator(
        &self,
        pending: &PendingIdleAction,
        validated: &ValidatedRuntimeRequest<'_>,
        links: EventLinksDraft,
        key: HostKey,
        name_refused: &mut bool,
    ) -> RuntimeHostResult<Result<Option<String>, RuntimeHostError>> {
        let resolved = match self.resolve_instance(&pending.instance_alias) {
            Ok(resolved) => resolved,
            Err(failure) => {
                self.release_host_key(&key)?;
                return Err(*failure.error);
            }
        };
        match self.drive_idle_stop(validated, &resolved, links, key) {
            Ok(()) => Ok(Ok(None)),
            Err(failure) if failure.poison_runtime => Err((*failure.error).into_fatal()),
            Err(failure) if failure.error.is_fatal() => Err(*failure.error),
            Err(failure) => {
                *name_refused = failure.state == RuntimeReceiptState::Denied
                    && (failure.error.code() == HostCode::EmulatorStateReadFailed.as_str()
                        || failure.error.code() == HostCode::EmulatorControlUnavailable.as_str());
                Ok(Err(*failure.error))
            }
        }
    }

    /// The application id `<standard_packs.root>/<game>/applications.json` declares for the
    /// instance's server (`servers.<server>.application_id`); #479 APP-SYS: on the instance's
    /// device system, its registration's (a handset's own system, an emulator's Android), by the
    /// one rule [`declared_application_id`] reads it with. `invalid_application_identity` (with
    /// what is missing) when there is no root, no file, no such member, the file does not read,
    /// or its `system_application_ids` breaks its rules.
    fn declared_application(&self, pending: &PendingIdleAction) -> RuntimeHostResult<String> {
        let missing = |detail: String| {
            idle_error(
                HostCode::InvalidApplicationIdentity,
                IdleLocation::Action,
                pending.instance_id,
                detail,
            )
            .with_outcome_values(|outcome| {
                let outcome = outcome.alias(pending.instance_alias.as_str());
                match &pending.identity {
                    Some((game, server)) => outcome.game(game.as_str()).server(server.as_str()),
                    None => outcome,
                }
            })
        };
        let (game, server) = pending.identity.as_ref().ok_or_else(|| {
            missing("no policy identity names the instance's game and server".to_owned())
        })?;
        let root = self
            .standard_packs
            .root()
            .ok_or_else(|| missing("no standard_packs.root is configured".to_owned()))?;
        // #479 APP-SYS: the instance's device system, as its registration holds it.
        let system = lock(&self.registered_instances, IdleLocation::Action)?
            .get(&pending.instance_id)
            .and_then(RegisteredInstance::handset_system)
            .unwrap_or(actingcommand_contract::DeviceSystem::Android);
        declared_application_id(&root.join(game), server, system)
            .map_err(|miss| missing(miss.to_string()))
    }

    /// One instance's idle failure through the one decision point (#419): a failure of the
    /// instance or of its operation is recorded under `links` and ends only this action; one
    /// that is the Runtime's latches it and is the error.
    fn contain_idle_failure(
        &self,
        instance_id: InstanceId,
        error: RuntimeHostError,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        match self.contain_failure(error, Some(instance_id), links.clone())? {
            Contained::Latched(error) => Err(error),
            Contained::Fenced(failure) | Contained::Failed(failure) => self
                .append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure),
                    links,
                    None,
                ),
        }
    }

    /// One instance's idle failure that its own path recorded already (the stop's failure pair,
    /// the close's `runtime.failed`), through the one decision point (#419), which decides only
    /// its scope here: a failure of the instance (its fence records itself) or of its operation
    /// ends only this action; one that is the Runtime's latches it and is the error.
    fn contain_recorded_idle_failure(
        &self,
        instance_id: InstanceId,
        recorded: RuntimeHostError,
        links: EventLinksDraft,
    ) -> RuntimeHostResult<()> {
        match self.contain_failure(recorded, Some(instance_id), links)? {
            Contained::Latched(error) => Err(error),
            Contained::Fenced(_) | Contained::Failed(_) => Ok(()),
        }
    }

    /// Whether the idle action holds the instance's emulator stopped (`stop_emulator` running or
    /// done, its wake not come yet): the emulator watch does not start it.
    pub(super) fn idle_holds_emulator_stopped(&self, alias: &str) -> RuntimeHostResult<bool> {
        Ok(lock(&self.idle, IdleLocation::Check)?.emulator_held_stopped(alias))
    }

    /// EMU-BIND fix 1 (0.12.28, review M1): whether the idle action holds the instance, whatever
    /// its action (closing or closed, its wake not come yet): the emulator watch recognizes no
    /// unprepared instance it holds, which its wake brings back.
    pub(super) fn idle_holds_instance(&self, alias: &str) -> RuntimeHostResult<bool> {
        Ok(lock(&self.idle, IdleLocation::Check)?
            .closed()
            .get(alias)
            .is_some_and(|kept| !kept.woken))
    }

    /// One `device_state_observed` record carrying `outcome` under the instance (`links`), and
    /// the same report line.
    fn record_idle(&self, links: EventLinksDraft, outcome: Outcome) -> RuntimeHostResult<()> {
        self.append_event_raw(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::DeviceStateObserved {
                    outcome: outcome.clone(),
                },
                AuditInput::new(),
            ),
        )?;
        self.report_emulator_autostart(outcome)
    }

    /// The links of the idle check's own records: the instance under fresh system links.
    fn idle_links(&self, instance_id: InstanceId) -> RuntimeHostResult<EventLinksDraft> {
        Ok(self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id)))
    }

    /// Test only: one more idle action's worker ended, whatever its result.
    #[cfg(test)]
    fn count_idle_action_end(&self) {
        if let Ok(mut planner) = self.idle.lock() {
            planner.ended_for_test += 1;
        }
        self.idle_action_ended.notify_all();
    }

    /// #484 IDLE-W2 fix round 1, test only: runs, once, the hook a test set for the moment an
    /// action carried out has told the planner its end while its claim still holds the key.
    #[cfg(test)]
    fn idle_action_finished_for_test(&self) {
        let hook = self
            .idle_action_finished_hook_for_test
            .lock()
            .ok()
            .and_then(|mut hook| hook.take());
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Workflow #526 A2, test only: runs, once, the hook a test set for the moment a rest holds its
    /// key, before it is checked there again.
    /// Workflow #526 rest here fix round 1: and, for one set by then, right before the idle check's
    /// switch looks for a hold and stops the member in front.
    #[cfg(test)]
    pub(super) fn idle_rest_on_key_for_test(&self) {
        let hook = self
            .idle_rest_on_key_hook_for_test
            .lock()
            .ok()
            .and_then(|mut hook| hook.take());
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Test only: the number of idle actions whose worker ended, once it reaches `ended`,
    /// waiting at most `wait`; `None` when it did not in time.
    #[cfg(test)]
    fn await_idle_action_ends(&self, ended: u64, wait: Duration) -> Option<u64> {
        let deadline = Instant::now() + wait;
        let mut planner = self.idle.lock().ok()?;
        loop {
            if planner.ended_for_test >= ended {
                return Some(planner.ended_for_test);
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            planner = self.idle_action_ended.wait_timeout(planner, left).ok()?.0;
        }
    }
}

/// Workflow #526 A1, tests: what the idle side hands a policy cycle as it starts, each by alias, as
/// the cycle reads it.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdlePolicyInputsForTest {
    /// The instances the idle action closed (`HostShared::idle_closed_for_policy`).
    pub(crate) closed: BTreeSet<String>,
    /// The instances whose emulator it stops or holds stopped.
    pub(crate) held_stopped: BTreeSet<String>,
    /// The instances whose application it closes or holds closed.
    pub(crate) held_closed: BTreeSet<String>,
    /// The instances whose idle action in effect can stop their emulator or close their
    /// application (`HostShared::idle_sleepers_for_policy`).
    pub(crate) sleepers: BTreeSet<String>,
    /// Workflow #526 rest plan (0.12.180): the instances whose idle plan a rest is decided by, read
    /// as a sleeper's by the plan alone (`HostShared::idle_resters_for_policy`).
    pub(crate) resters: BTreeSet<String>,
}

/// Workflow #526 rest plan, tests: what the idle check reads of one instance beside its plans, as
/// it reads it now.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdleCheckStateForTest {
    /// What the instance shows to the check (`HostShared::idle_view` over its emulator as the
    /// registry holds it, a person's wait read as a pause; no automatic start held, every run
    /// counted: the plans say those).
    pub(crate) view: IdleView,
    /// The planner's phase of the instance, in its debug form; none before its first check.
    pub(crate) phase: Option<String>,
    /// When a check last found the instance in use.
    pub(crate) in_use_at_unix_ms: Option<u64>,
}

/// Workflow #526 rest here fix round 3, tests: what a move of a device meets on the way
/// (`RuntimeHost::meet_at_move_step_for_test`).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveMeetsForTest {
    /// The handset's link broke and was restored.
    LinkRestored,
    /// A run of the instance ended on a page for a person.
    PersonAwaited,
    /// The instance is fenced for a failure of its own.
    Fenced,
    /// Work put the instance's application in front.
    PutInFront,
}

#[cfg(test)]
impl RuntimeHost {
    /// IDLE-1, tests: one idle check now, as at a policy cycle, with `plans` standing for the
    /// scheduler's latest plan of the instances they name (an instance they leave out has none).
    pub(crate) fn check_idle_instances_for_test(
        &self,
        plans: &BTreeMap<String, IdlePlan>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(IdleLocation::Check)?
            .check_idle(false, Some(plans), None, None)
    }

    /// Workflow #513 B1-4 fix round 1, tests: whether the startup package of `instance_id` (`alias`)
    /// waits queued behind a pause kept in `host.idle_state`, as an emulator start's hand-off keeps
    /// it (`keep_startup_package`).
    pub(crate) fn keep_startup_package_for_test(
        &self,
        instance_id: InstanceId,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(HostLocation::ScheduleStartupPackage)?
            .keep_startup_package(instance_id, alias)
    }

    /// #484 IDLE-W2, tests: [`Self::check_idle_instances_for_test`] with `due_tasks` standing for
    /// the task each plan counts due, by alias (a wake for a due task names it).
    pub(crate) fn check_idle_instances_with_due_tasks_for_test(
        &self,
        plans: &BTreeMap<String, IdlePlan>,
        due_tasks: &BTreeMap<String, String>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(IdleLocation::Check)?
            .check_idle(false, Some(plans), None, Some(due_tasks))
    }

    /// IDLE-2, tests: [`Self::check_idle_instances_for_test`] with `identities` standing for the
    /// game and the server the policy identities name, by alias (a rest reads its game's
    /// return-home package by them).
    pub(crate) fn check_idle_instances_with_identities_for_test(
        &self,
        plans: &BTreeMap<String, IdlePlan>,
        identities: &BTreeMap<String, (String, String)>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(IdleLocation::Check)?
            .check_idle(false, Some(plans), Some(identities), None)
    }

    /// Workflow #526 rest undispatchable, tests: one idle check now, as at a policy cycle, on the
    /// scheduler's latest plans as the policy host holds them (an evaluation's, or a schedule
    /// explanation a test put in their place, [`Self::replace_schedule_explanation_for_test`]);
    /// `identities`, when given, as [`Self::check_idle_instances_with_identities_for_test`] has it.
    pub(crate) fn check_idle_instances_on_latest_plans_for_test(
        &self,
        identities: Option<&BTreeMap<String, (String, String)>>,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(IdleLocation::Check)?
            .check_idle(false, None, identities, None)
    }

    /// Workflow #526 rest undispatchable, tests: on the worker, when the next rest holds its key and
    /// before it is checked there again, the scheduler's latest plans become `table`'s, as an
    /// evaluation that ran meanwhile replaces them.
    pub(crate) fn replace_schedule_explanation_on_idle_rest_key_for_test(
        &self,
        table: crate::schedule_explanation::ScheduleExplanationTable,
    ) -> RuntimeHostResult<()> {
        let shared = std::sync::Arc::clone(self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?);
        self.run_on_idle_rest_key_for_test(Box::new(move || {
            let policy = shared.policy().expect("the policy host");
            lock(policy, IdleLocation::Action)
                .expect("the policy guard")
                .replace_explanation_for_test(table);
        }))
    }

    /// Workflow #526 rest quiet, tests: on the worker, when the next rest holds its key and before
    /// it is checked there again, the application of `alias`, in front of its device, is noted
    /// stopped, as a stop of it that ran meanwhile notes it (`HostShared::forget_front`).
    pub(crate) fn front_down_on_idle_rest_key_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared = std::sync::Arc::clone(self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?);
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        self.run_on_idle_rest_key_for_test(Box::new(move || {
            shared
                .forget_front(instance_id, super::switch::FrontLoss::Member)
                .expect("the front left down");
        }))
    }

    /// IDLE-3 (#447), tests: the scheduler's latest plan of `alias` and whether it counts the end
    /// of every run the policy dispatched on the instance (`PolicyHost::idle_plan`,
    /// `PolicyHost::idle_runs_counted`), read under one policy guard as the idle check reads them.
    pub(crate) fn idle_plan_and_runs_counted_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<(Option<IdlePlan>, bool)> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let policy = lock(shared.policy()?, IdleLocation::Check)?;
        Ok((policy.idle_plan(alias), policy.idle_runs_counted(alias)))
    }

    /// Workflow #526 A3a fix round 1, tests: the scheduler's latest plans as `table` gives them, a
    /// schedule explanation the test recorded, in place of the policy's own
    /// (`PolicyHost::replace_explanation_for_test`): what a rest's key reads again
    /// (`idle_step_stands`); a check given its plans reads none of them.
    pub(crate) fn replace_schedule_explanation_for_test(
        &self,
        table: crate::schedule_explanation::ScheduleExplanationTable,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        lock(shared.policy()?, IdleLocation::Check)?.replace_explanation_for_test(table);
        Ok(())
    }

    /// #484 IDLE-W2, tests: the task the scheduler's latest plan of `alias` counts due
    /// (`PolicyHost::idle_due_task`), read under the policy guard as the idle check reads it.
    pub(crate) fn idle_due_task_for_test(&self, alias: &str) -> RuntimeHostResult<Option<String>> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let policy = lock(shared.policy()?, IdleLocation::Check)?;
        Ok(policy.idle_due_task(alias))
    }

    /// #486 ASLEEP-1 (ruling 6), tests: the latest admission of a scheduled run on `alias` the
    /// policy's dispatch journal holds (`PolicyHost::idle_latest_admission`), read under the policy
    /// guard as the idle check reads it.
    pub(crate) fn idle_latest_admission_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let policy = lock(shared.policy()?, IdleLocation::Check)?;
        Ok(policy.idle_latest_admission(alias))
    }

    /// Workflow #526 A1, tests: what the idle side hands a policy cycle as the cycle starts, read
    /// as the cycle reads it ([`IdlePolicyInputsForTest`]).
    pub(crate) fn idle_policy_inputs_for_test(&self) -> RuntimeHostResult<IdlePolicyInputsForTest> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        Ok(IdlePolicyInputsForTest {
            closed: shared.idle_closed_for_policy()?.into_keys().collect(),
            held_stopped: shared.idle_emulators_held_stopped()?,
            held_closed: shared.idle_applications_held_closed()?,
            sleepers: shared.idle_sleepers_for_policy()?,
            resters: shared.idle_resters_for_policy()?,
        })
    }

    /// #484 IDLE-W2 fix round 1, tests: runs `hook` once, on the instance's worker, when the next
    /// idle action carried out has told the planner its end and before its claim releases the key.
    pub(crate) fn run_when_idle_action_finished_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Action)?;
        *lock(
            &shared.idle_action_finished_hook_for_test,
            IdleLocation::Action,
        )? = Some(hook);
        Ok(())
    }

    /// Workflow #526 A2, tests: runs `hook` once, on the instance's worker, when the next rest holds
    /// its key and before it is checked there again.
    pub(crate) fn run_on_idle_rest_key_for_test(
        &self,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Action)?;
        *lock(&shared.idle_rest_on_key_hook_for_test, IdleLocation::Action)? = Some(hook);
        Ok(())
    }

    /// Workflow #526 standby read, tests: what `meanwhile` answers while the idle planner is held, as
    /// an idle check holds it for as long as one of its records waits for the ledger.
    pub(crate) fn while_idle_planner_held_for_test<T>(
        &self,
        meanwhile: impl FnOnce() -> T,
    ) -> RuntimeHostResult<T> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let _held = lock(&shared.idle, IdleLocation::Check)?;
        Ok(meanwhile())
    }

    /// Workflow #526 rest here fix round 1, tests: runs `hook` once, on the worker, at the `step`-th
    /// place from now, counted from 0, where a rest, or the idle check's switch, is about to look
    /// whether it still stands: holding its key, and, of a switch, right before it stops what is in
    /// front. A move of a device and the start after it failed are the steps 0 to 3.
    pub(crate) fn run_at_move_step_for_test(
        &self,
        step: usize,
        hook: Box<dyn FnOnce() + Send>,
    ) -> RuntimeHostResult<()> {
        let armed = arm_move_step(&self.shared_for_hook_for_test()?, step, hook);
        self.run_on_idle_rest_key_for_test(armed)
    }

    /// Workflow #526 rest here fix round 1, tests: `alias` is paused at the move's step `step`
    /// ([`Self::run_at_move_step_for_test`]), as a pause that came meanwhile.
    pub(crate) fn pause_at_move_step_for_test(
        &self,
        step: usize,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_for_hook_for_test()?;
        let alias = alias.to_owned();
        self.run_at_move_step_for_test(
            step,
            Box::new(move || {
                let reason = super::start_pause::instance_added().expect("a pause reason");
                shared
                    .hold_named_instance_pause_at_start(&alias, &reason)
                    .expect("the pause");
            }),
        )
    }

    /// Workflow #526 rest here fix round 1, tests: the device of `alias` is acted on at the move's step
    /// `step` ([`Self::run_at_move_step_for_test`]), as by work that came and went meanwhile.
    pub(crate) fn act_at_move_step_for_test(
        &self,
        step: usize,
        alias: &str,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_for_hook_for_test()?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        self.run_at_move_step_for_test(
            step,
            Box::new(move || {
                shared.note_device_acted(instance_id).expect("the act");
            }),
        )
    }

    /// Workflow #526 rest here fix round 3, tests: `what` happens to `alias` at the move's step `step`
    /// ([`Self::run_at_move_step_for_test`]), as the Runtime's own path of it leaves it.
    pub(crate) fn meet_at_move_step_for_test(
        &self,
        step: usize,
        alias: &str,
        what: MoveMeetsForTest,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_for_hook_for_test()?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let alias = alias.to_owned();
        self.run_at_move_step_for_test(
            step,
            Box::new(move || {
                match what {
                    MoveMeetsForTest::LinkRestored => shared.note_device_upkeep(instance_id),
                    MoveMeetsForTest::PersonAwaited => shared.record_person_required(
                        &alias,
                        "notice",
                        "person_required:test:rest_here".to_owned(),
                    ),
                    MoveMeetsForTest::Fenced => shared
                        .events
                        .system_links()
                        .and_then(|links| {
                            let fault = RuntimeHostError::instance_fault(
                                actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed,
                                IdleLocation::Action,
                                RuntimeErrorCode::CaptureFailed,
                                instance_id,
                            );
                            shared.fence_contained_failure(&fault, instance_id, links)
                        })
                        .map(|_| ()),
                    MoveMeetsForTest::PutInFront => shared.front_after_own_application_effect(
                        instance_id,
                        ApplicationLifecycleAction::Launch,
                        true,
                    ),
                }
                .expect("what the move meets");
            }),
        )
    }

    /// Workflow #526 rest here fix round 3, tests: the link of `alias`'s handset was restored, as its
    /// restore notes itself on the device (`HostShared::run_link_restore`).
    pub(crate) fn link_restored_for_test(&self, alias: &str) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.note_device_upkeep(instance_id)
    }

    /// The host as a hook on its worker holds it.
    fn shared_for_hook_for_test(&self) -> RuntimeHostResult<std::sync::Arc<HostShared>> {
        self.shared
            .as_ref()
            .map(std::sync::Arc::clone)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::RuntimeHostClosed,
                    IdleLocation::Action,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
            })
    }

    /// Workflow #526 A2, tests: whether `alias` rested in its current idle stretch: its rest
    /// carried out, or given up as it was decided or on its key.
    pub(crate) fn idle_rested_for_test(&self, alias: &str) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        Ok(lock(&shared.idle, IdleLocation::Check)?.rested(alias))
    }

    /// Relief, fix round 1, tests: `alias` is asleep after `close_app`, its application closed and its
    /// emulator on, owing its wake at `wake_at_unix_ms`, as a start restores such an instance. Nothing
    /// is sent to it.
    pub(crate) fn close_application_by_idle_for_test(
        &self,
        alias: &str,
        wake_at_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        self.asleep_by_idle_for_test(alias, IdleAction::CloseApp, wake_at_unix_ms)
    }

    /// Workflow #513 (an application between an emulator and a phone), tests: `alias` is asleep after
    /// `action`, owing its wake at `wake_at_unix_ms`, as a start restores such an instance. Nothing is
    /// sent to it.
    pub(crate) fn asleep_by_idle_for_test(
        &self,
        alias: &str,
        action: IdleAction,
        wake_at_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        lock(&shared.idle, IdleLocation::Check)?.restore(
            alias,
            KeptIdle {
                action,
                wake_at_unix_ms: Some(wake_at_unix_ms),
                woken: false,
                always_on: false,
            },
        );
        Ok(())
    }

    /// Workflow #526 A3a fix round 2, tests: whether the rest of the device of `alias`, a member
    /// of a device group of several, is its own now, as the idle check reads it from memory
    /// (`HostShared::member_rest` over the members in front); none for an instance alone on its
    /// device. Nothing is queued, run or recorded.
    pub(crate) fn idle_member_rest_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<MemberRest>> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.member_rest(instance_id, &shared.device_front_states()?)
    }

    /// Workflow #526 rest withheld, tests: [`Self::idle_member_rest_for_test`] with what withholds
    /// the device's rest from `alias` when it does: the word and the member it names
    /// (`HostShared::member_rest_held`). Nothing is queued, run or recorded.
    pub(crate) fn idle_member_held_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<(IdleHold, Option<String>)>> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(shared
            .member_rest_held(instance_id, &shared.device_front_states()?)?
            .and_then(|(_, held)| held))
    }

    /// Workflow #526 rest withheld, tests: spends the lease sweep's idle check at the Runtime's
    /// monotonic clock now, as a sweep does, so that while a manual clock's monotonic reading stays
    /// where it is no sweep checks again and the test's own checks are the only ones.
    pub(crate) fn spend_idle_sweep_for_test(&self) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let now_ms = shared.monotonic_ms()?;
        lock(&shared.idle, IdleLocation::Check)?.sweep_due(now_ms, IDLE_SWEEP_INTERVAL_MS);
        Ok(())
    }

    /// Workflow #526 rest plan, tests: what the idle check reads of `alias` now beside its plans
    /// ([`IdleCheckStateForTest`]). Nothing is queued, run or recorded.
    pub(crate) fn idle_check_state_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<IdleCheckStateForTest> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let emulator_on = lock(&shared.registered_instances, IdleLocation::Check)?
            .get(&instance_id)
            .is_some_and(|instance| {
                matches!(instance.emulator_state, EmulatorRunningState::On { .. })
                    && !instance.endpoint_pending()
            });
        let view = shared.idle_view(instance_id, emulator_on, false, false)?;
        let view = IdleView {
            paused: view.paused || shared.person_wait_holds(instance_id)?,
            ..view
        };
        let (phase, in_use_at_unix_ms) = lock(&shared.idle, IdleLocation::Check)?
            .phase_for_test(alias)
            .map_or((None, None), |(phase, at)| (Some(phase), at));
        Ok(IdleCheckStateForTest {
            view,
            phase,
            in_use_at_unix_ms,
        })
    }

    /// Workflow #526 A3a, tests: what keeps `alias`, a member of a device group of several, from
    /// its device now, as the policy admission reads it (`HostShared::admission_device_group_hold`);
    /// none for a free device or an instance alone on its device.
    pub(crate) fn device_group_hold_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<crate::policy_host::DeviceGroupHold>> {
        let shared = self.shared_ref(IdleLocation::Check)?;
        let instance_id = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let now_unix_ms = shared.runtime_clock_sample()?.unix_ms;
        shared.admission_device_group_hold(instance_id, now_unix_ms)
    }

    /// Workflow #526 A3a, tests: on the worker, when the next rest holds its key and before it is
    /// checked there again, what keeps the member `waiting` from its device as the policy admission
    /// reads it then ([`Self::device_group_hold_for_test`]), sent once to the receiver returned.
    pub(crate) fn device_group_hold_on_idle_rest_key_for_test(
        &self,
        waiting: &str,
    ) -> RuntimeHostResult<std::sync::mpsc::Receiver<Option<crate::policy_host::DeviceGroupHold>>>
    {
        let shared = std::sync::Arc::clone(self.shared.as_ref().ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeHostClosed,
                IdleLocation::Action,
                RuntimeErrorCode::RuntimeUnavailable,
            )
        })?);
        let instance_id = shared
            .resolve_instance(waiting)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let (sender, receiver) = std::sync::mpsc::channel();
        self.run_on_idle_rest_key_for_test(Box::new(move || {
            let now_unix_ms = shared
                .runtime_clock_sample()
                .expect("the Runtime clock")
                .unix_ms;
            let hold = shared
                .admission_device_group_hold(instance_id, now_unix_ms)
                .expect("the device group's hold");
            let _ = sender.send(hold);
        }))?;
        Ok(receiver)
    }

    /// IDLE-1, tests: the number of idle actions whose worker ended, once it reaches `ended`,
    /// waiting at most `wait`; `None` when it did not in time.
    pub(crate) fn await_idle_action_ends_for_test(
        &self,
        ended: u64,
        wait: Duration,
    ) -> Option<u64> {
        self.shared.as_deref()?.await_idle_action_ends(ended, wait)
    }

    /// Review N-3, tests: the two ends of an abandoned idle action of `instance_alias`, its key's
    /// release failing with `release` and its `host.idle_state` record with `record` when given
    /// (each as the instance's request failure at `run_idle_action`).
    pub(crate) fn contain_abandoned_idle_ends_for_test(
        &self,
        instance_alias: &str,
        release: Option<HostCode>,
        record: Option<HostCode>,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(IdleLocation::Action)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let ended = injected_idle_end(instance_alias, instance_id);
        shared
            .contain_idle_ends(instance_id, ended(release), ended(record), None)
            .unwrap_or(Ok(()))
    }

    /// Review N-5, tests: the two ends of an idle action carried out on `instance_alias`, as its
    /// `finished` path hands them over: its key's release failing with `release` and its
    /// `host.idle_state` record with `record` when given (each as the instance's request failure at
    /// `run_idle_action`), under its claim's links, which a fresh causation stands for here.
    /// Returns that causation, and whether the ends stopped the action before its own record (one
    /// of them failed).
    pub(crate) fn contain_finished_idle_ends_for_test(
        &self,
        instance_alias: &str,
        release: Option<HostCode>,
        record: Option<HostCode>,
    ) -> RuntimeHostResult<(actingcommand_contract::CausationId, bool)> {
        let shared = self.shared_ref(IdleLocation::Action)?;
        let instance_id = shared
            .resolve_instance(instance_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let causation = shared
            .events
            .issuer()
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let transport = *causation.transport();
        let links = shared.idle_links(instance_id)?.with_causation_id(causation);
        let ended = injected_idle_end(instance_alias, instance_id);
        match shared.contain_idle_ends(instance_id, ended(release), ended(record), Some(&links)) {
            Some(ended) => ended.map(|()| (transport, true)),
            None => Ok((transport, false)),
        }
    }
}

/// Workflow #526 rest here fix round 1, tests: `hook` behind `step` places that only pass it on to the
/// next (`RuntimeHost::run_at_move_step_for_test`).
#[cfg(test)]
fn arm_move_step(
    shared: &std::sync::Arc<HostShared>,
    step: usize,
    hook: Box<dyn FnOnce() + Send>,
) -> Box<dyn FnOnce() + Send> {
    (0..step).fold(hook, |next, _| {
        let shared = std::sync::Arc::clone(shared);
        Box::new(move || {
            *lock(&shared.idle_rest_on_key_hook_for_test, IdleLocation::Action)
                .expect("the hook's place") = Some(next);
        })
    })
}

/// Review N-3 and N-5, tests: one end of an idle action of `instance_alias`, failing with `code`
/// as the instance's request failure at `run_idle_action` when one is given.
#[cfg(test)]
fn injected_idle_end(
    instance_alias: &str,
    instance_id: InstanceId,
) -> impl Fn(Option<HostCode>) -> RuntimeHostResult<()> + '_ {
    move |code| match code {
        Some(code) => Err(idle_error(
            code,
            IdleLocation::Action,
            instance_id,
            format!("instance_alias={instance_alias}; injected by the test"),
        )),
        None => Ok(()),
    }
}
