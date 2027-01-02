// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run"; register
//! §1.342): the parts of the switch that brings a member of a device group of several to the
//! front before its run, and their one entry, [`HostShared::switch_application`].
//!
//! - **The stop of another member under the device's key** ([`HostShared::stop_member_application`]):
//!   the key of the run that holds the device is validated as the device's, and the other
//!   member's application is stopped with that member's registration, package and links, every
//!   record under one causation id shared with the switching run. A key of another device and a
//!   member outside the holder's group are refused before any device step.
//! - **The startup run on a borrowed key** (`HostShared::run_startup_package_on_borrowed_key`,
//!   `startup_package.rs`): the member's startup package runs on the key its own run holds, which
//!   is never renewed and never ended, and goes back to that run valid, on success and on
//!   failure.
//! - **The stopped member's page forgotten** (`HostShared::forget_stopped_application_facts`,
//!   `runtime_facts.rs`): its `application.foreground` and `task.page` are dropped.
//!
//! Workflow #437 MAPP-2b (register §1.353): the callers. A policy run (`run_scheduled_contained_task`)
//! and a direct run (`run_contained_task`) of a member switch after their own checks, timed so
//! that their own clock leaves the switch out ([`HostShared::switch_before_run`]); an
//! `ApplicationLifecycle` `launch` or `restart` of a member and the ladder's application restart
//! rung stop the member in front first ([`HostShared::stop_others_before_start`]). A failed
//! switch holds the member's candidates for the switch cooldown
//! (`scheduling.device_group.switch_failure_cooldown_ms`, in memory). Every part and every caller
//! begins from a member of a device group of several ([`HostShared::switch_applies`]), so an
//! instance alone on its device never reaches this code; the assembly refuses every such group but
//! one of handsets bound to one iOS device (Workflow #479 G7).
//!
//! Workflow #437 MAPP-2d (register §1.360): the lease across a switch. A member's dispatch is
//! granted the lease of an instance alone (its run's response deadline and the heartbeat
//! reserve), and the switch runs inside it: its startup run takes what is left of the key
//! ([`RunNeed::Renews`]). Once the startup run has handed the key back, the run renews its lease
//! to its own response deadline and the reserve, counted from then
//! (`HostShared::renew_after_switch`), before its request lifecycle. The renewal keeps the lease
//! and replaces its token, so the run's later steps resolve the token the scheduler holds
//! ([`HostShared::run_token`]).
//!
//! Workflow #437 ORD-1c (register §1.373; `contracts/device-group.md`, "The member in front"):
//! the member in front. The function the switch's two entries share notes what its own steps left
//! in front of the member's device, in one in-memory map by device key: the member once its
//! application is in front or started (`HostShared::note_front`, the one writer of a member into
//! it), none once the switch was refused or failed. Fix round 1: one remover of a member,
//! [`HostShared::forget_front`], at a switch's refusal or failure and where what is in front changes
//! without a switch (a stop or a failed start of a member, a ladder rung, the idle action's close).
//! Fix round 2: a task step's own application effect by the same rule, a start of it that succeeded
//! noting the member through the one writer ([`HostShared::front_after_own_application_effect`]). A
//! policy cycle reads the map for the order within one device
//! (`HostShared::policy_device_groups`); a start begins with none, and a stale entry costs at most
//! one switch, which reads the real foreground.
//!
//! Workflow #526 rest quiet (0.12.189; the coordinator's ruling of 12-26): the map tells a front that
//! is not known from one the Runtime left down ([`DeviceFront::Down`]): a switch or the ladder's
//! application restart that failed after its stops, a member in front whose application was stopped
//! (a person's stop, a step's, the stop at a maintenance page). The order within one device reads
//! both as none in front; the idle check rests neither and records a withheld rest of the first
//! alone. Fix round 1: a member's start whose own command failed, like a stop that failed, leaves
//! what is in front not known (the command may never have reached the application in front); so
//! does a switch refused once it had read what is in front, and the end of a scheduling pause makes
//! a front that was down not known again ([`HostShared::front_after_pause`]).
//!
//! Workflow #479 IOS-ENTRY (0.12.119; `contracts/device-group.md`, "A group of one is today"): the
//! switch before a run (and only it) takes an iOS handset alone on its device too
//! ([`HostShared::switches_before_run`]): with its application not in front, its own startup
//! package brings it there before the run, as a member's does, and nothing is stopped. Everything
//! else here (the stops of other members, a start outside a run, the member in front) stays a
//! group of several's.
//!
//! SWITCH-LONE (0.12.146; the coordinator's ruling of 12-08; `contracts/device-group.md`, "An
//! instance alone that declares a startup package"): the switch before a run takes every other
//! instance alone on its device that declares a startup package too (an emulator, an Android
//! handset), on the iOS handset's path: one foreground read, nothing more with its own application
//! in front, else its startup package on the run's key and the renewal after it. An instance alone
//! that declares none never meets the switch.
//!
//! SWITCH-LONE fix round 1 (the review's M1, M2 and S2; the coordinator's rulings of 12-08):
//! before a run's startup run, a key with less than the startup run's lease time left is renewed
//! to it first ([`HostShared::switch_application`], step 4), for every instance that switches; a
//! person's direct run of an instance alone takes no switch, as until 0.12.145
//! ([`HostShared::direct_run_switch_applies`]); and the package read in front before a startup run
//! is recorded as `application.foreground`.
//!
//! Since 0.12.185 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the
//! foreground gate, item 4) no input reads what is in front any more, so the switch before a run
//! is what keeps `application.foreground`: the package it read, the instance's own included, and
//! the instance's own again once its startup run succeeded, each written when it changed; never
//! of an iOS handset, which has no such fact.
//!
//! SWITCH-ALERT (0.12.147; the coordinator's ruling of 12-09; `contracts/device-group.md`, "A
//! switch that keeps failing"): a failed switch starts no ladder and writes no terminal, so a
//! switch that fails at every try told nobody. Each instance keeps its failed switches in a row in
//! memory ([`SwitchFailing`], `HostShared::switch_failing`): when the first failed, how many, the
//! latest one's step and that step's own code, and whether a person was told. Every
//! `application_switch_failed` of the switch before a run counts but one whose step's own code is
//! of the class `planned_stop` (the game's update dialog, a page for a person, a handset's start
//! gate: each has its own fact and its own word to a person). A switch of the instance that
//! succeeds, a scheduled or a direct run of it that succeeds, a resume of it or the global one (a
//! person's, or a tool's that hands back a pause it set itself; ended before the resume lifts the
//! pause) and its removal end the series; a restart drops it. The lease sweep tells a person once
//! per series ([`HostShared::tell_failing_switches`], `instance_switch_failing_awaiting_person`)
//! once it holds two failures and has lasted `scheduling.unavailable_probe.attention_after_ms`
//! from the first, unless something owns the instance then, as AVAIL-1's attention: a pause, a
//! fence, an idle stop, or a wait for a person (the instance's own, or another member's of its
//! device). Nothing else changes: the cooldown, the settlement and the absence of a ladder are as
//! before.
//!
//! FG-LOST (the coordinator's ruling of 12-11; `contracts/device-group.md`, "Never a ladder from a
//! failed switch"): a foreground read that fails and fences nothing is recorded as itself too
//! (`application_foreground_unknown` under the member, with adb's own text,
//! `HostShared::switch_read_failed`), so direction ①
//! counts it; the shipped trigger item `foreground_lost` starts a ladder at its third such failure
//! within its window. The switch's own `application_switch_failed`, its settlement and the
//! cooldown are as before, and the run's end still starts no ladder. Fix round 1 (the review's
//! M1): where a ladder brings the instance back, its series of failed switches ends too
//! ([`HostShared::end_switch_failing`]), so the hour's word to a person is left to an instance no
//! ladder brought back.
//!
//! Workflow #526 rest here (0.12.193; `contracts/device-group.md`, "The member the device rests on"):
//! the idle check moves an idle device of several to the member it is told to rest on by these same
//! steps, on its own claim's key ([`HostShared::switch_to_rest`]). Two things differ, since nobody
//! waits for that member and a person may be using the device. The steps go on only when the read
//! finds the member the host holds in front (or, after a move of its own that failed, the home
//! screen); with any other application, or none it can tell, the device is left as it is, nothing
//! stopped or started, and what is in front is not known any more ([`RestSwitched::LeftAlone`]). And
//! the startup package runs as a rest does, waking, unlocking and holding no handset
//! (`HostPackageRun::IdleStartup`). It opens no cooldown and counts in no series of failed switches.
//! Fix round 1 (the independent review): the member itself in front while the host holds another
//! there is such an application too; a pause that came since the key's look keeps the member in
//! front from the stop ([`RestSwitched::Held`]); after the stop the front is read once more, and what
//! shows there is told and (fix round 2) started over ([`HostShared::note_taken_meanwhile`]); and the
//! same steps start the member that was stopped again when the start after it failed
//! ([`RestFrom::Failed`]). Fix round 3: the switch says whose stop it asked for however it ended, and a
//! stop whose force-stop went through leaves the front down though the close after it failed.
//!
//! Workflow #437 LADDER-FRONT (0.12.205): the ladder's return-home rung asks step 1 alone before its
//! package runs ([`HostShared::own_application_in_front`]), so that on a device of several it never
//! runs over another member's application.

use super::resource_fence::UnconfirmedResources;
use super::startup_package::HostPackageRun;
use super::unavailable_probe::ProbeHold;
use super::*;
use crate::codes::{ApplicationSwitchStep, HostCode, HostLocation, IdleHold};
use crate::failure_identity::identifier_text;
use actingcommand_contract::IssuedCausationId;
use actingcommand_contract::codes::ContractCode;
use actingcommand_contract::outcome::{CodeStr, LadderClass, Outcome};
use actingcommand_device::{DeviceResourceQuiescence, IosFront, IosFrontMismatch, IosFrontUnknown};
use std::collections::btree_map::Entry;

/// SWITCH-ALERT: a series is told once it holds this many failed switches at least (the
/// coordinator's ruling of 12-09: one failure with no task due after it is no series to tell of).
const SWITCH_FAILING_TOLD_FROM: u32 = 2;

/// SWITCH-ALERT (`contracts/device-group.md`, "A switch that keeps failing"): one instance's
/// failed switches in a row, as `HostShared::switch_failing` keeps them (memory only).
#[derive(Debug, Clone)]
pub(super) struct SwitchFailing {
    /// When the first of them failed, on the Runtime clock (Unix time).
    since_unix_ms: u64,
    /// How many failed.
    count: u32,
    /// The step the latest failed at.
    step: ApplicationSwitchStep,
    /// That step's own code (`failure_code` of its `application_switch_failed`).
    failure_code: CodeStr,
    /// Whether a person was told (`instance_switch_failing_awaiting_person`), once per series.
    told: bool,
}

impl SwitchFailing {
    /// Whether a person is to be told of the series at `now_unix_ms`: nobody told yet, at least
    /// [`SWITCH_FAILING_TOLD_FROM`] failures, the first `limit_ms` ago or longer.
    fn due(&self, now_unix_ms: u64, limit_ms: u64) -> bool {
        !self.told
            && self.count >= SWITCH_FAILING_TOLD_FROM
            && now_unix_ms.saturating_sub(self.since_unix_ms) >= limit_ms
    }
}

/// SWITCH-ALERT: the step and the step's own code of `failure` when it counts in its instance's
/// series of failed switches: an `application_switch_failed` whose step's own code is of no class
/// `planned_stop`. The class is the embedded catalog's (`ladder_class_of`), never a list of names.
/// `None` for any other failure (a refusal as itself, an `application_switch_failed` of a planned
/// stop), which neither counts nor ends a series.
fn counted_switch_failure(failure: &RuntimeHostError) -> Option<(ApplicationSwitchStep, CodeStr)> {
    if failure.code() != HostCode::ApplicationSwitchFailed.as_str() {
        return None;
    }
    let outcome = failure.outcome();
    let step = outcome
        .value("application_switch_step")
        .and_then(serde_json::Value::as_str)
        .and_then(|spelling| {
            ApplicationSwitchStep::ALL
                .iter()
                .copied()
                .find(|step| step.as_str() == spelling)
        });
    let failure_code = outcome
        .value("failure_code")
        .and_then(serde_json::Value::as_str)
        .map(|spelling| Outcome::relayed(spelling).code().clone());
    // `switch_failed`, the code's one producer, writes both values.
    debug_assert!(step.is_some() && failure_code.is_some(), "{outcome:?}");
    let (step, failure_code) = (step?, failure_code?);
    if actingcommand_runtime_config::ladder_class_of(failure_code.as_str())
        == Some(LadderClass::PlannedStop)
    {
        return None;
    }
    Some((step, failure_code))
}

/// What a member's run still needs on the device's key after the startup run of the switch before
/// it: the startup run's deadline on the borrowed key leaves it (`HostShared::borrowed_key_admits`
/// says what the key's remaining time must cover before the startup run).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunNeed {
    /// This much time on the key from each moment the switch reads the key: the key's remaining
    /// time must cover the startup run's lease time and it (Workflow #437 MAPP-2a's form, which
    /// the public entry [`RuntimeHost::switch_application`] takes).
    For(u64),
    /// Workflow #437 MAPP-2d: nothing, because the run renews its lease once the startup run has
    /// handed the key back (`HostShared::renew_after_switch`). The startup run takes what is left
    /// of the key: its deadline is the earlier of its response deadline and the key's expiry less
    /// the heartbeat reserve, and the key is too little for it to start at all when no more than
    /// the reserve is left (that deadline would not lie after now). SWITCH-LONE fix round 1 (the
    /// review's M1): a key with more than the reserve but less than the startup run's lease time
    /// left is renewed to that time before the startup run (`HostShared::renew_for_startup_run`),
    /// so what is left is then its whole response deadline.
    Renews,
}

impl RunNeed {
    /// The time this need keeps on the key after the startup run.
    pub(super) const fn after_ms(self) -> u64 {
        match self {
            Self::For(after_ms) => after_ms,
            Self::Renews => 0,
        }
    }
}

/// Workflow #526 rest quiet (0.12.189; `contracts/device-group.md`, "The member in front"): what the
/// host holds of the front of a device of several (`HostShared::device_fronts`). No entry: what is
/// in front is not known (since the start, or since something whose result the host cannot tell).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DeviceFront {
    /// This member's application is in front, or was started.
    Member(InstanceId),
    /// No member's application that works: the Runtime stopped the one in front, or stopped it to
    /// start another and failed. The order within the device reads it as none in front
    /// ([`HostShared::device_fronts`]); the idle check, that there is nothing to rest.
    Down,
}

/// Workflow #437 ORD-1c fix round 1: what a change that leaves no member in front does to what the
/// host holds of a device's front ([`HostShared::forget_front`]). Workflow #526 rest quiet: whether
/// it leaves the front down ([`DeviceFront::Down`]) or not known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FrontLoss {
    /// The member's own application stopped: the device's front is down if the member was the one in
    /// front.
    Member,
    /// A command on the member's own application failed (a stop, a launch or a restart; fix round
    /// 1): it may never have been sent, and the application may still be in front, so the front is
    /// not known if the member was the one in front.
    CommandFailed,
    /// A switch, or the ladder's application restart, failed after it had stopped every member it
    /// had to stop: the front is down, whoever was in front.
    SwitchFailed,
    /// A switch failed with what is in front not read (its foreground read itself, or before it):
    /// the front is not known, whoever was in front; one that was down stays down.
    SwitchUnread,
    /// Fix round 1: a switch failed once it had read what is in front, before its stops were done
    /// (the key's time, a stop): the front is not known, whoever was in front, down or not.
    SwitchRefused,
    /// Every application of the device may have stopped (an emulator restart, a switch's
    /// Runtime-level failure): the front is not known, whoever was in front.
    Device,
}

impl FrontLoss {
    /// What the application command `action` on a member, which `succeeded` or not, does to the
    /// member in front; none when it started the member's application. Fix round 1 (the review's
    /// M2): a failed command says nothing of what is in front, whatever it was to do: the key may
    /// have gone before it was sent, or the stop a restart begins with may be what failed.
    pub(super) const fn after_effect(
        action: ApplicationLifecycleAction,
        succeeded: bool,
    ) -> Option<Self> {
        match (action, succeeded) {
            (_, false) => Some(Self::CommandFailed),
            (ApplicationLifecycleAction::Stop, true) => Some(Self::Member),
            (ApplicationLifecycleAction::Launch | ApplicationLifecycleAction::Restart, true) => {
                None
            }
        }
    }
}

/// Workflow #437 LADDER-FRONT (0.12.205): what one read of a member's device says of the member's own
/// application ([`HostShared::own_application_in_front`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OwnFront {
    /// It is in front.
    InFront,
    /// It is not, and the device said so: another application or the home screen is there, or an iOS
    /// handset answered that its own is not installed, does not run or is suspended.
    NotInFront,
    /// The device did not say: no resumed activity reported, or no answer of an iOS handset, with why
    /// where the read gave a cause.
    Untold(Option<IosFrontUnknown>),
}

impl OwnFront {
    /// What `acib front` answered of an iOS handset, of either shape. `orientation_differs` says
    /// nothing of what is in front: both shapes were asked about, so the interface turned meanwhile.
    const fn of_ios(front: IosFront) -> Self {
        match front {
            IosFront::InFront(_) => Self::InFront,
            IosFront::NotInFront(
                IosFrontMismatch::IosNotInstalled
                | IosFrontMismatch::IosNotRunning
                | IosFrontMismatch::IosSuspended,
            ) => Self::NotInFront,
            IosFront::Unknown(why) => Self::Untold(Some(why)),
            IosFront::NotInFront(IosFrontMismatch::IosOrientationDiffers)
            | IosFront::PressUnsettled => Self::Untold(None),
        }
    }
}

/// Workflow #526 rest quiet: how far the steps of a switch came ([`HostShared::switch_steps`]),
/// which says what a switch that failed leaves in front ([`Self::loss`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SwitchReach {
    /// What is in front was not read.
    Unread,
    /// What is in front was read; a member the switch had to stop may still run.
    FrontRead,
    /// Every member the switch had to stop is stopped.
    OthersStopped,
}

impl SwitchReach {
    /// What a switch that failed having come so far does to the front.
    const fn loss(self) -> FrontLoss {
        match self {
            Self::Unread => FrontLoss::SwitchUnread,
            Self::FrontRead => FrontLoss::SwitchRefused,
            Self::OthersStopped => FrontLoss::SwitchFailed,
        }
    }
}

/// Workflow #437 MAPP-2b: a Runtime-level failure of the switch before a run (the `Err` of its
/// entry), as the run's failure: a fatal one poisons, as on every run path; any other fails the
/// run before its request lifecycle.
pub(super) fn switch_runtime_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(error)
    } else {
        RequestFailure::request(error, RuntimeReceiptState::Failed, None)
    }
}

/// What the switch before a member's run did (Workflow #437 MAPP-2a).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ApplicationSwitch {
    /// The package the device reported in front through the member's registration; `None` when
    /// it reported no resumed activity, and for an instance alone on its device that the switch
    /// leaves alone.
    pub front: Option<String>,
    /// The members whose applications the switch stopped, by alias, in the order it stopped them.
    pub stopped: Vec<String>,
    /// Whether the member's startup package ran on the run's key and reached its home.
    pub started: bool,
}

/// Workflow #526 rest here: why the switch of an idle device to the member it is told to rest on left
/// the device as it was, with the member the word names, by alias.
pub(super) type LeftAlone = (IdleHold, Option<String>);

/// Workflow #526 rest here: how a switch that did not fail ended, of an idle device to the member it is
/// told to rest on ([`HostShared::switch_to_rest`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RestSwitched {
    /// The member's startup package put it in front.
    Started,
    /// Somebody may be using the device: no application was stopped or started.
    LeftAlone(LeftAlone),
    /// Fix round 1: a hold that came since the key's look kept the switch from sending anything; what
    /// the host holds in front stays as it was.
    Held(LeftAlone),
}

/// Workflow #526 rest here: what the read of such a switch must find in front for the switch to go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RestFrom {
    /// The member the host holds in front, which is then stopped.
    Front(InstanceId),
    /// On a front the Runtime left down, the home screen, with nothing to stop.
    Down,
    /// Fix round 1: right after the start of the member `moved_to` failed, that member, which is then
    /// stopped. Fix round 2: or anything else but the member to start itself, with nothing to stop.
    /// Fix round 3: once the device was acted on since that failure (`acted`), something it tells.
    Failed { moved_to: InstanceId, acted: bool },
}

/// Workflow #526 rest here: what the steps of such a switch ask beside a run's (`from`), how they
/// ended once they started nothing (`left`), and (fix round 3) the member whose stop they asked for,
/// whatever came of it (`stopped`).
struct RestSwitch {
    from: RestFrom,
    left: Option<RestSwitched>,
    stopped: Option<InstanceId>,
}

/// `instance_mismatch` at the switch: a key that is not the device's of the member it names, a
/// member outside the key holder's device group, or an instance alone on its device that takes no
/// part in a switch.
pub(super) fn member_mismatch() -> RuntimeHostError {
    RuntimeHostError::request(
        RuntimeErrorCode::InstanceMismatch,
        HostLocation::SwitchApplication,
        RuntimeErrorCode::InstanceMismatch,
    )
}

/// `application_effect_requires_assigned_application` at the switch: the registration names no
/// application (package) for the instance, so the switch cannot tell it in front.
fn no_assigned_application() -> RuntimeHostError {
    RuntimeHostError::request(
        SharedCode::ApplicationEffectRequiresAssignedApplication,
        HostLocation::SwitchApplication,
        RuntimeErrorCode::InvalidRequest,
    )
}

/// `application_switch_failed` of the switch before `alias`'s run, at `step`, concerning
/// `application_id`: `failure_code` is the step's own code and the step's failure is its cause.
fn switch_failed(
    alias: &str,
    step: ApplicationSwitchStep,
    application_id: &str,
    cause: &RuntimeHostError,
) -> RuntimeHostError {
    let failure_code = Code::relayed(cause.code())
        .unwrap_or_else(|| ContractCode::OutcomeRelayUnregistered.code());
    let mut error = RuntimeHostError::request(
        HostCode::ApplicationSwitchFailed,
        HostLocation::SwitchApplication,
        RuntimeErrorCode::BackendOperationFailed,
    )
    .with_outcome_values(|outcome| {
        outcome
            .alias(alias)
            .application_switch_step(step)
            .failure_code(failure_code)
            .application_id(application_id)
    })
    .with_caused_by(cause.outcome());
    error.lifecycle.instance_id = cause.lifecycle.instance_id;
    error
}

impl HostShared {
    /// The registration of `instance_id`, `None` when the registry holds none.
    fn switch_registration(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<RegisteredInstance>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .cloned())
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): whether the
    /// switch and everything MAPP-2b builds around it (the lease sized for it, the clock that
    /// leaves it out, the cooldown) applies to `instance_id`: a member of a device group of
    /// several. An instance alone on its device never meets any of it. Workflow #479 IOS-ENTRY:
    /// the run paths ask [`Self::run_switch_applies`] instead, which takes an iOS handset alone
    /// too (SWITCH-LONE: and an instance alone that declares a startup package); a start outside
    /// a run and a step's own application effect keep this question.
    pub(super) fn switch_applies(&self, instance_id: InstanceId) -> bool {
        #[cfg(test)]
        if self.switch_off_for_test.load(Ordering::Acquire) {
            return false;
        }
        self.in_group_of_several(instance_id)
    }

    /// Workflow #479 IOS-ENTRY (0.12.119): whether `instance_id` is an iOS handset, bound or not,
    /// alone on its device or not.
    pub(super) fn ios_handset(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        let system = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::handset_system);
        Ok(system == Some(actingcommand_contract::DeviceSystem::Ios))
    }

    /// Workflow #479 IOS-ENTRY (`contracts/device-binding.md`, "A portrait frame at the entry"):
    /// whether a run on `instance_id` whose first frame is of the other orientation than its
    /// package's met a screen no package knows: a run on an iOS handset, and (Workflow #522, since
    /// 0.12.205) one on any other handset that the host did not start itself (`host_package`).
    pub(super) fn portrait_start_is_unknown(
        &self,
        instance_id: InstanceId,
        host_package: bool,
    ) -> RuntimeHostResult<bool> {
        let system = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::handset_system);
        Ok(match system {
            Some(actingcommand_contract::DeviceSystem::Ios) => true,
            Some(_) => !host_package,
            None => false,
        })
    }

    /// Workflow #479 IOS-ENTRY (0.12.119; `contracts/device-group.md`, "A group of one is today",
    /// "The switch before a run"): whether the switch before a run takes part in a run of
    /// `instance_id`: a member of a device group of several, or an iOS handset, alone on its
    /// device too (a group of one), whose application its own startup package brings to the front
    /// when `acib front` does not answer it in front. SWITCH-LONE (0.12.146; "An instance alone
    /// that declares a startup package"): or any other instance alone on its device that declares
    /// a startup package, on the iOS handset's path. An instance alone that declares none never
    /// meets the switch. A start outside a run ([`Self::stop_others_before_start`]), the stops of
    /// other members and the member in front stay a group of several's. The instance table is read
    /// for an instance alone that is no iOS handset; the start admitted it before any run.
    pub(super) fn switches_before_run(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        if self.switches_before_direct_run(instance_id)? {
            return Ok(true);
        }
        self.has_startup_package(instance_id)
    }

    /// SWITCH-LONE fix round 1 (the review's M2; the coordinator's ruling of 12-08: a direct run
    /// takes no switch on an instance alone): whether the switch takes part in a person's direct
    /// run of `instance_id` (`RunContainedTask`: the Lab's and MCP's `run start`, a trial, `lab
    /// run`): a member of a device group of several or an iOS handset, the question of 0.12.145. A
    /// person chose the state a direct run starts from (a cold start from the desktop among them),
    /// and its failed switch would hold the instance's scheduled candidates for the cooldown, so an
    /// instance alone that declares a startup package switches before a scheduled run only.
    fn switches_before_direct_run(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(self.in_group_of_several(instance_id) || self.ios_handset(instance_id)?)
    }

    /// Workflow #479 IOS-ENTRY (0.12.119): the run paths' question ([`Self::switches_before_run`]),
    /// which, in this crate's test build only, the test-only switch turns off as it turns off
    /// [`Self::switch_applies`]. SWITCH-LONE fix round 1: the scheduled path's (a fact refresh's
    /// run included); a direct run asks [`Self::direct_run_switch_applies`].
    pub(super) fn run_switch_applies(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        if self.switch_off_for_test.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.switches_before_run(instance_id)
    }

    /// SWITCH-LONE fix round 1 (the review's M2): the direct path's question
    /// ([`Self::switches_before_direct_run`]), which the test-only switch turns off as it turns
    /// off [`Self::run_switch_applies`].
    pub(super) fn direct_run_switch_applies(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        if self.switch_off_for_test.load(Ordering::Acquire) {
            return Ok(false);
        }
        self.switches_before_direct_run(instance_id)
    }

    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run"): the one
    /// entry of the switch before a run of the member `token` names, on that run's key (`token`
    /// on `connection_id`); `links` are the member's run's request links with the member and the
    /// key's lease (the startup package's scheduling record carries them), `request` that run's
    /// request, and `need` the time that run still needs on the key after the switch's startup
    /// run.
    ///
    /// 1. An instance alone on its device is left alone: nothing is read, stopped or run. Workflow
    ///    #479 IOS-ENTRY: but an iOS handset, which has no other member to stop, and (SWITCH-LONE)
    ///    an instance alone that declares a startup package ([`Self::switches_before_run`]).
    /// 2. The key must still validate as the device's, and the member's application must be
    ///    known; then one foreground read through the member's registration. Its ADB failure
    ///    drops the member's ADB facts, and an unconfirmed cleanup fences the member. The member's
    ///    own package in front: nothing more is done (the contract's step 1), and since 0.12.185
    ///    the package is recorded as `application.foreground` when it changed (never an iOS
    ///    handset's). Workflow #479 G3: of an iOS handset the
    ///    read is `acib front` of the member's own bundle (the registry's
    ///    `observe_foreground_application`): `in_front` is its own package in front, any other
    ///    answer no package in front, so every other member is stopped.
    /// 3. Otherwise, before any stop, the key's remaining time must cover the startup
    ///    run and `need` (`HostShared::borrowed_key_admits`). SWITCH-LONE fix round 1 (the
    ///    review's S2): the package read in front, when one was, is then recorded as
    ///    `application.foreground`, written when it changed (never of an iOS handset). The
    ///    member in front, when the package in front is another member's, is stopped; with no
    ///    member's package in front, or none, every other member is stopped, in id order, one stop
    ///    each. All share one fresh causation id, and each stopped member's page is forgotten.
    /// 4. The member's startup package runs on the key under the same causation id, and the key
    ///    goes back to the member's run. SWITCH-LONE fix round 1 (the review's M1): with
    ///    `RunNeed::Renews`, a key with less than the startup run's lease time left is first
    ///    renewed to it under `request` ([`Self::renew_for_startup_run`]), and the startup run
    ///    takes the renewed token; a renewal the scheduler refuses fails the step `lease_renewal`.
    ///    A startup run that succeeded has the member's own package recorded as
    ///    `application.foreground` again (since 0.12.185): its success is the observation, and
    ///    nothing is read a second time.
    ///
    /// A failed step is `application_switch_failed` with its step, the step's code and the
    /// package it concerned (`Ok(Err)`); the steps before it stay done. A member or a member to
    /// stop that the registry does not hold (`instance_mismatch`), or whose registration assigns
    /// no application (`application_effect_requires_assigned_application`), is refused as itself
    /// (`Ok(Err)`): the code's required `alias` or `application_id` would name nothing. `Err` is a
    /// Runtime-level failure of the step's own records.
    pub(super) fn switch_application(
        &self,
        links: EventLinksDraft,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        need: RunNeed,
    ) -> RuntimeHostResult<Result<ApplicationSwitch, RuntimeHostError>> {
        self.switch_front(links, token, connection_id, Some((request, need)), None)
    }

    /// Workflow #526 rest here (`contracts/device-group.md`, "The member the device rests on"): the
    /// idle check's switch of a device of several to `token`'s member, which the device is told to
    /// rest on, on the claim's key (`token` on `connection_id`, `request` the claim's own request,
    /// `links` its links with the member and the key's lease). The steps of
    /// [`Self::switch_application`] with `RunNeed::Renews`, but:
    ///
    /// - before the read, a handset whose screen reads dark or locked now is left as it is
    ///   (`handset_unready`; `HostShared::screen_awake_now`), what is in front staying as held;
    /// - the read must find what `from` says ([`RestFrom`]): the member the host holds in front, which is
    ///   then stopped, or, on a front the Runtime left down, the home screen, with nothing to stop. An
    ///   iOS handset names no application but the one it is asked of, so its member in front is asked
    ///   for itself. Any other application is left alone (`outside_in_front`; `other_in_front` naming
    ///   another member, or, fix round 1, `token`'s own, which the host does not hold there, so that
    ///   somebody opened it), and so is a device that tells none (`front_unknown`): nothing is stopped
    ///   or started, nothing of what was read is recorded, and the front is not known from then on;
    /// - fix round 1: right before the stop a hold is looked for once more (`HostShared::rest_switch_held`):
    ///   one that came since the key's look ends the switch with nothing sent ([`RestSwitched::Held`]);
    /// - fix rounds 1 and 2: once the member in front is stopped the front is read again, but on an iOS
    ///   handset, which cannot name it: an application there that is neither the home screen nor the
    ///   member's own is told (`instance_idle_rest_here_taken_meanwhile`) and started over
    ///   ([`Self::note_taken_meanwhile`]);
    /// - the startup package runs as `HostPackageRun::IdleStartup`.
    ///
    /// Fix round 1: with [`RestFrom::Failed`] it starts again the member such a switch had stopped before
    /// its own start failed, by the same steps. Fix round 3: once the device was acted on since that
    /// failure, not where the read tells nothing in front (`front_unknown`,
    /// [`RestSwitched::Held`]); a read that fails fails the switch, as in any.
    ///
    /// Fix round 3: `stopped` is set to the member whose stop the switch asked for, whatever came of it
    /// and however the switch ended: that member may be stopped, so the caller brings it back or says
    /// that it is not.
    ///
    /// No cooldown, no renewal after it and no series of failed switches: those are the switch before
    /// a run's ([`Self::switch_before_run`]).
    pub(super) fn switch_to_rest(
        &self,
        links: EventLinksDraft,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        from: RestFrom,
        stopped: &mut Option<InstanceId>,
    ) -> RuntimeHostResult<Result<RestSwitched, RuntimeHostError>> {
        let Some(resolved) = self.switch_registration(token.instance_id())? else {
            return Ok(Err(member_mismatch()));
        };
        let alias = resolved.instance_alias.as_str();
        let Some(own) = self.execution()?.assigned_application_id(alias) else {
            return Ok(Err(no_assigned_application()));
        };
        match self.screen_awake_now(alias) {
            Ok(true) => {}
            Ok(false) => {
                return Ok(Ok(RestSwitched::LeftAlone((
                    IdleHold::HandsetUnready,
                    None,
                ))));
            }
            Err(error) if error.is_fatal() => return Err(error),
            Err(error) => {
                return Ok(Err(switch_failed(
                    alias,
                    ApplicationSwitchStep::ForegroundRead,
                    &own,
                    &error,
                )));
            }
        }
        let mut resting = RestSwitch {
            from,
            left: None,
            stopped: None,
        };
        let switched = self.switch_front(
            links,
            token,
            connection_id,
            Some((request, RunNeed::Renews)),
            Some(&mut resting),
        );
        *stopped = resting.stopped;
        Ok(switched?.map(|_| resting.left.unwrap_or(RestSwitched::Started)))
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run", "Where the
    /// switch runs"): before a start of the member's own application outside a run (an
    /// `ApplicationLifecycle` `launch` or `restart`, the ladder's application restart rung), the
    /// switch's steps 1 and 2 on the key `token` (the request's or the ladder's): the member in
    /// front stopped, or every other member with the front unknown, and nothing when the
    /// member's own package is in front. No startup run follows, since the caller's own action
    /// starts the member's application; so no time is asked of the key. `links` are the caller's
    /// links with the member and the key's lease. The result as
    /// [`Self::switch_application`]'s.
    pub(super) fn stop_others_before_start(
        &self,
        links: EventLinksDraft,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Result<ApplicationSwitch, RuntimeHostError>> {
        self.switch_front(links, token, connection_id, None, None)
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): the switch
    /// before a member's run ([`Self::switch_application`]), timed on the Runtime clock: how long
    /// it took (the time the run's own clock leaves out; no sample of it is kept), and its result.
    /// A switch that failed with `application_switch_failed` starts the member's switch cooldown
    /// before it returns, so the run's failed settlement that follows finds it running.
    ///
    /// Workflow #437 MAPP-2d: the switch runs inside the run's own lease, its startup run taking
    /// what is left of the key ([`RunNeed::Renews`]); once a startup run has handed the key back,
    /// the run renews its lease to `lease_ttl_ms` (its response deadline and the heartbeat
    /// reserve) from then (`HostShared::renew_after_switch`, its records under `request`, the
    /// run's request), inside the time measured here, so the renewal adds no time to the run's
    /// own. A switch that ran no startup run (the member's own package in front) renews nothing.
    /// SWITCH-LONE fix round 1 (the review's M1): the startup run may have run on a key renewed
    /// for it ([`Self::renew_for_startup_run`]), so the renewal after it takes the token the
    /// scheduler holds for the lease ([`Self::run_token`]).
    ///
    /// SWITCH-ALERT (0.12.147): beside the cooldown, the switch's result goes to the instance's
    /// series of failed switches ([`Self::note_switch_result`]): a success ends it, a failure that
    /// counts adds to it.
    pub(super) fn switch_before_run(
        &self,
        links: EventLinksDraft,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        lease_ttl_ms: u64,
    ) -> RuntimeHostResult<(u64, Result<ApplicationSwitch, RuntimeHostError>)> {
        let started_ms = self.monotonic_ms()?;
        let mut switched =
            self.switch_application(links, request, token, connection_id, RunNeed::Renews)?;
        if matches!(&switched, Ok(switch) if switch.started) {
            let current = self.run_token(token, connection_id)?;
            if let Err(failure) =
                self.renew_after_switch(request, &current, connection_id, lease_ttl_ms)?
            {
                switched = Err(failure);
            }
        }
        let took_ms = self.monotonic_ms()?.saturating_sub(started_ms);
        if let Err(failure) = &switched
            && failure.code() == HostCode::ApplicationSwitchFailed.as_str()
        {
            self.start_switch_cooldown(token.instance_id())?;
        }
        self.note_switch_result(token.instance_id(), &switched)?;
        Ok((took_ms, switched))
    }

    /// SWITCH-ALERT (`contracts/device-group.md`, "A switch that keeps failing"): the switch
    /// before a run of `instance_id` ended with `switched`. A success ends the instance's series of
    /// failed switches; a failure that counts ([`counted_switch_failure`]) adds one to it, or
    /// begins it now on the Runtime clock, and names the latest step and its code; any other
    /// failure leaves it as it is. A series told already stays told until something ends it.
    fn note_switch_result(
        &self,
        instance_id: InstanceId,
        switched: &Result<ApplicationSwitch, RuntimeHostError>,
    ) -> RuntimeHostResult<()> {
        let failure = match switched {
            Ok(_) => return self.end_switch_failing(instance_id),
            Err(failure) => failure,
        };
        let Some((step, failure_code)) = counted_switch_failure(failure) else {
            return Ok(());
        };
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let mut failing = lock(&self.switch_failing, HostLocation::SwitchApplication)?;
        match failing.entry(instance_id) {
            Entry::Occupied(mut occupied) => {
                let series = occupied.get_mut();
                series.count = series.count.saturating_add(1);
                series.step = step;
                series.failure_code = failure_code;
            }
            Entry::Vacant(vacant) => {
                vacant.insert(SwitchFailing {
                    since_unix_ms: now_unix_ms,
                    count: 1,
                    step,
                    failure_code,
                    told: false,
                });
            }
        }
        Ok(())
    }

    /// SWITCH-ALERT: ends `instance_id`'s series of failed switches, if it has one: its switch
    /// before a run succeeded ([`Self::note_switch_result`]), or a scheduled or a direct run of it
    /// succeeded (`HostShared::append_contained_task_terminal`; a run the host starts itself, a
    /// startup package or a ladder rung's, ends none). FG-LOST fix round 1 (the review's M1;
    /// `recovery_ladder.rs`): or a recovery ladder of it ended `recovered`, or its emulator
    /// restart rung, the start gate holding its Start, left the emulator stopped and handed the
    /// instance to the idle plan (#503 MEM-3).
    pub(super) fn end_switch_failing(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        lock(&self.switch_failing, HostLocation::SwitchApplication)?.remove(&instance_id);
        Ok(())
    }

    /// SWITCH-ALERT: a resume of `scope` (a person's, or the one a tool sends to hand back a pause
    /// it set itself) ends the series of failed switches of the instance it resumes, or of every
    /// instance for the global scope. Fix round 1: it is called before the resume lifts the pause
    /// (`requests.rs`, `ResumeScheduling`), so no lease sweep tick between the two finds the
    /// instance free and its series due; a resume refused after it leaves the series ended (the
    /// instance stays paused, so no switch of it fails meanwhile, and only a resume ends that
    /// pause). An alias the registry does not name has no series to end, as
    /// `HostShared::person_wait_holding_alias` reads it: no failure.
    pub(super) fn end_switch_failing_at_resume(
        &self,
        scope: &actingcommand_contract::SchedulingPauseScope,
    ) -> RuntimeHostResult<()> {
        match scope.instance_alias() {
            Some(instance_alias) => {
                let instance_id = lock(
                    &self.registered_instances,
                    HostLocation::ReadInstanceRegistry,
                )?
                .values()
                .find(|instance| instance.instance_alias == instance_alias)
                .map(RegisteredInstance::instance_id);
                match instance_id {
                    Some(instance_id) => self.end_switch_failing(instance_id),
                    None => Ok(()),
                }
            }
            None => {
                lock(&self.switch_failing, HostLocation::SwitchApplication)?.clear();
                Ok(())
            }
        }
    }

    /// SWITCH-ALERT (`contracts/device-group.md`, "A switch that keeps failing"): the lease
    /// sweep's step after the entry blocks', for each instance whose switches keep failing: a
    /// series of at least two failed switches that has lasted
    /// `scheduling.unavailable_probe.attention_after_ms` from its first, nobody told yet, tells a
    /// person once (`instance_switch_failing_awaiting_person`), unless something owns the instance
    /// now (`HostShared::probe_hold`'s `ProbeHold::Owned`, as AVAIL-1's attention): a pause, a
    /// fence, an idle stop, or a wait for a person (the instance's own, or another member's of
    /// its device). The series' clock runs on meanwhile, and it is told at the first tick nothing
    /// owns the instance. A told series stays until something ends it. Fix round 1 (the review's
    /// S1): with no series kept, the step takes the table's lock once and returns, reading neither
    /// the clock nor the configuration. Only a failure the Runtime does not survive is returned.
    pub(super) fn tell_failing_switches(&self) -> RuntimeHostResult<()> {
        if self.fatal.is_shutdown_requested() {
            return Ok(());
        }
        if lock(&self.switch_failing, HostLocation::SwitchApplication)?.is_empty() {
            return Ok(());
        }
        let now_unix_ms = self.runtime_clock_sample()?.unix_ms;
        let limit_ms = self.unavailable_probe_config()?.attention_after_ms;
        let due = lock(&self.switch_failing, HostLocation::SwitchApplication)?
            .iter()
            .filter(|(_, series)| series.due(now_unix_ms, limit_ms))
            .map(|(instance_id, _)| *instance_id)
            .collect::<Vec<_>>();
        for instance_id in due {
            let alias = lock(
                &self.registered_instances,
                HostLocation::ReadInstanceRegistry,
            )?
            .get(&instance_id)
            .map(|instance| instance.instance_alias.clone());
            let Some(alias) = alias else {
                continue;
            };
            if self.probe_hold(instance_id, &alias)? == ProbeHold::Owned {
                continue;
            }
            let told = lock(&self.switch_failing, HostLocation::SwitchApplication)?
                .get_mut(&instance_id)
                .filter(|series| series.due(now_unix_ms, limit_ms))
                .map(|series| {
                    series.told = true;
                    series.clone()
                });
            if let Some(series) = told {
                self.record_switch_failing(instance_id, &series, now_unix_ms, limit_ms)?;
            }
        }
        Ok(())
    }

    /// SWITCH-ALERT: one `instance_switch_failing_awaiting_person` of `instance_id`, whose
    /// `series` has lasted from its first failure to `now_unix_ms`, `limit_ms` the threshold it
    /// reached: a warning `runtime.failed` record under the instance's links, handed to the
    /// daemon's log too.
    fn record_switch_failing(
        &self,
        instance_id: InstanceId,
        series: &SwitchFailing,
        now_unix_ms: u64,
        limit_ms: u64,
    ) -> RuntimeHostResult<()> {
        let operation = HostLocation::SwitchApplication;
        let failure_code = series
            .failure_code
            .registered()
            .unwrap_or_else(|| ContractCode::OutcomeRelayUnregistered.code());
        let outcome = Outcome::new(HostCode::InstanceSwitchFailingAwaitingPerson)
            .operation(operation)
            .instance_id(identifier_text(&instance_id))
            .elapsed_ms(now_unix_ms.saturating_sub(series.since_unix_ms))
            .limit_ms(limit_ms)
            .count(series.count)
            .application_switch_step(series.step)
            .failure_code(failure_code);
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
                    "application_switch",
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

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): the
    /// member's switch failed, so it does not compete for its device until now plus
    /// `scheduling.device_group.switch_failure_cooldown_ms` in effect, on the Runtime's monotonic
    /// clock, in memory only (a restart drops it). A later failure starts it again.
    fn start_switch_cooldown(&self, member: InstanceId) -> RuntimeHostResult<()> {
        let cooldown_ms = self.switch_failure_cooldown_ms()?;
        let until_monotonic_ms = self.monotonic_ms()?.saturating_add(cooldown_ms);
        lock(&self.switch_cooldowns, HostLocation::SwitchApplication)?
            .insert(member, until_monotonic_ms);
        Ok(())
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The member's switch cooldown"): every
    /// registered member whose switch cooldown still runs as a policy cycle starts at
    /// `now_unix_ms`, by alias, with the Unix instant it ends; a cooldown that has ended is
    /// forgotten here. Empty while no switch has failed, so for every instance alone on its
    /// device.
    pub(super) fn policy_switch_cooldowns(
        &self,
        now_unix_ms: u64,
    ) -> RuntimeHostResult<BTreeMap<String, u64>> {
        let running = {
            let mut cooldowns = lock(&self.switch_cooldowns, HostLocation::SwitchApplication)?;
            if cooldowns.is_empty() {
                return Ok(BTreeMap::new());
            }
            let now_monotonic_ms = self.monotonic_ms()?;
            cooldowns.retain(|_, until| *until > now_monotonic_ms);
            cooldowns
                .iter()
                .map(|(member, until)| (*member, until.saturating_sub(now_monotonic_ms)))
                .collect::<Vec<_>>()
        };
        let registered = lock(
            &self.registered_instances,
            HostLocation::ReadPolicyInstanceRegistry,
        )?;
        let mut held = BTreeMap::new();
        for (member, remaining_ms) in running {
            let Some(instance) = registered.get(&member) else {
                continue;
            };
            let until_unix_ms = now_unix_ms.checked_add(remaining_ms).ok_or_else(|| {
                policy_admission_fatal(
                    HostCode::PolicyAdmissionClockOverflow,
                    HostLocation::ReadPolicyInstanceOccupancy,
                )
            })?;
            held.insert(instance.instance_alias.clone(), until_unix_ms);
        }
        Ok(held)
    }

    /// Workflow #437 MAPP-2d (`contracts/device-group.md`, "The switch before a run", step 4 and
    /// "The key's time"): after the switch's startup run has handed the key back, the run renews
    /// its lease to `lease_ttl_ms` (its response deadline and the heartbeat reserve) counted from
    /// now, with the host's renewal of a Runtime-held lease (`HostShared::renew_held_lease`,
    /// `scheduler.admitted`, `lease.transition_intent` and `lease.renewed` under `request`, the
    /// run's request). The renewal keeps the lease (its id, holder, instance and owner epoch) and
    /// replaces its token; the run's later steps take that token through [`Self::run_token`]. The
    /// queue is not read: a claim queued on the device stays queued behind the run. A renewal the
    /// scheduler refuses (the lease lost, lapsed or taken over) is `application_switch_failed` at
    /// step `lease_renewal`, caused by the refusal, with the member's own package; a Runtime-level
    /// failure of its records is the error.
    fn renew_after_switch(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        lease_ttl_ms: u64,
    ) -> RuntimeHostResult<Result<(), RuntimeHostError>> {
        let Some(resolved) = self.switch_registration(token.instance_id())? else {
            return Ok(Err(member_mismatch()));
        };
        let alias = resolved.instance_alias.as_str();
        let Some(own) = self.execution()?.assigned_application_id(alias) else {
            return Ok(Err(no_assigned_application()));
        };
        #[cfg(test)]
        let refused_for_test = self.renewal_token_for_test(token);
        #[cfg(test)]
        let token = refused_for_test.as_ref().unwrap_or(token);
        match self.renew_held_lease(request, token, connection_id, lease_ttl_ms) {
            Ok(_) => Ok(Ok(())),
            Err(failure) if failure.poison_runtime => Err((*failure.error).into_fatal()),
            Err(failure) if failure.error.is_fatal() => Err(*failure.error),
            Err(failure) => Ok(Err(switch_failed(
                alias,
                ApplicationSwitchStep::LeaseRenewal,
                &own,
                &failure.error,
            ))),
        }
    }

    /// SWITCH-LONE fix round 1 (the review's M1; `contracts/device-group.md`, "The key's time"):
    /// the key a run's switch hands its startup run (`need` `RunNeed::Renews`). A fact refresh's
    /// run holds `60 000 + R` ms, too little for a startup package that starts the application
    /// cold, so a key `token` with less than the startup run's lease time left (its response
    /// deadline and the heartbeat reserve, `D_s + R`) is first renewed to that time, with the
    /// host's renewal of a Runtime-held lease (`HostShared::renew_held_lease`, its records under
    /// `request`, the run's request), within the scheduler's cap of a grant; the startup run then
    /// takes the renewed token, and the run renews again after it, as before
    /// ([`Self::renew_after_switch`]). Every instance that switches takes this path, a member, an
    /// iOS handset and an instance alone alike. A key with that time left, a member without a
    /// startup package (refused at the startup run) and `RunNeed::For` (whose caller keeps the
    /// token it holds) renew nothing and keep `token`. `Ok(Err)` is the renewal's refusal by the
    /// scheduler; `Err` a Runtime-level failure of its records.
    fn renew_for_startup_run(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        need: RunNeed,
    ) -> RuntimeHostResult<Result<LeaseToken, RuntimeHostError>> {
        if !matches!(need, RunNeed::Renews) {
            return Ok(Ok(token.clone()));
        }
        let Some(startup) = self.startup_package(token.instance_id())? else {
            return Ok(Ok(token.clone()));
        };
        let startup_lease_ms = self
            .contained_task_lease_ttl(&startup)
            .map_err(|failure| *failure.error)?;
        let left_ms = token
            .expires_at_monotonic_ms()
            .saturating_sub(self.monotonic_ms()?);
        if left_ms >= startup_lease_ms {
            return Ok(Ok(token.clone()));
        }
        match self.renew_held_lease(request, token, connection_id, startup_lease_ms) {
            Ok(renewed) => Ok(Ok(renewed)),
            Err(failure) if failure.poison_runtime => Err((*failure.error).into_fatal()),
            Err(failure) if failure.error.is_fatal() => Err(*failure.error),
            Err(failure) => Ok(Err(*failure.error)),
        }
    }

    /// Workflow #437 MAPP-2d (`contracts/device-group.md`, "The key's time"): the token of the
    /// lease `granted` names, as the scheduler holds it now. A member's run renews its lease once
    /// the switch's startup run has handed the key back, and the renewal replaces the token (the
    /// lease id, holder, instance and owner epoch stay), so every step of the run after the switch
    /// takes its token here: the device's lease with the same lease id and holder on
    /// `connection_id`, found as `release_host_key` finds a host key. When the device holds no
    /// such lease any more (it ended, lapsed or was handed on), the granted token itself, so what
    /// then validates or releases it meets that end as before. An instance alone on its device
    /// never renews: its granted token is returned and nothing is read. Workflow #479 IOS-ENTRY:
    /// but an iOS handset, whose switch may renew ([`Self::switches_before_run`]), and
    /// (SWITCH-LONE) an instance alone that declares a startup package.
    pub(super) fn run_token(
        &self,
        granted: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<LeaseToken> {
        if !self.run_switch_applies(granted.instance_id())? {
            return Ok(granted.clone());
        }
        Ok(lock(&self.scheduler, HostLocation::ReadHostKey)?
            .active_lease(granted.instance_id())
            .filter(|lease| {
                lease.token().lease_id() == granted.lease_id()
                    && lease.token().holder_id() == granted.holder_id()
                    && lease.connection_id() == connection_id
            })
            .map_or_else(|| granted.clone(), |lease| lease.token().clone()))
    }

    /// The switch's steps on the key `token` (`connection_id`) of the member it names: steps 1
    /// and 2 always, and with `startup` (the run's request and its need) the time check before
    /// any stop and step 3, the startup run on the borrowed key ([`Self::switch_application`],
    /// [`Self::stop_others_before_start`]).
    ///
    /// Workflow #437 ORD-1c (`contracts/device-group.md`, "The member in front"): the function both
    /// entries share notes, for a member of a device group of several, what the steps left in
    /// front of its device ([`Self::note_front`]): the member when they ended with its
    /// application in front or started (`Ok(Ok)`), none when the switch was refused or failed
    /// (`Ok(Err)`), and (fix round 1, the coordinator's ruling) none when the steps end with a
    /// Runtime-level failure (`Err`), since a stop may already have run then too. A lease renewal
    /// after the steps (`HostShared::switch_before_run`) changes nothing here: the device's state
    /// is what counts. Workflow #526 rest quiet: a switch that failed once its stops were done left
    /// the front down, one that failed before them leaves it not known ([`SwitchReach`],
    /// [`FrontLoss`]).
    ///
    /// Workflow #479 IOS-ENTRY (0.12.119): a run's switch (`startup`) takes an iOS handset alone
    /// on its device too ([`Self::switches_before_run`]), which has no other member to stop and
    /// no member in front to note; so does (SWITCH-LONE) an instance alone that declares a startup
    /// package. A start outside a run stays a group of several's.
    ///
    /// Workflow #526 rest here: `resting`, for the idle check's switch alone
    /// ([`Self::switch_to_rest`]); steps that left the device to whoever uses it note no member in
    /// front, and what they read makes the front not known, as a switch refused once it had read it.
    /// One that could not read it, and (fix round 1) one held before its stop, changes nothing of what
    /// is held: it is tried again.
    fn switch_front(
        &self,
        links: EventLinksDraft,
        token: &LeaseToken,
        connection_id: ConnectionId,
        startup: Option<(&ValidatedRuntimeRequest<'_>, RunNeed)>,
        mut resting: Option<&mut RestSwitch>,
    ) -> RuntimeHostResult<Result<ApplicationSwitch, RuntimeHostError>> {
        #[cfg(test)]
        self.switch_entries_for_test.fetch_add(1, Ordering::AcqRel);
        let member = token.instance_id();
        let several = self.in_group_of_several(member);
        let applies = if startup.is_some() {
            self.switches_before_run(member)?
        } else {
            several
        };
        if !applies {
            return Ok(Ok(ApplicationSwitch::default()));
        }
        let mut reach = SwitchReach::Unread;
        let steps = self.switch_steps(
            links,
            token,
            connection_id,
            startup,
            resting.as_deref_mut(),
            &mut reach,
        );
        #[cfg(test)]
        let steps = self.take_switch_steps_failure_for_test().map_or(steps, Err);
        let switched = match steps {
            Ok(switched) => switched,
            Err(error) => {
                self.forget_front(member, FrontLoss::Device)?;
                return Err(error);
            }
        };
        if several {
            let left = resting.as_deref().and_then(|resting| resting.left.as_ref());
            match left {
                Some(RestSwitched::Held(_)) => {}
                Some(_) => self.forget_front(member, FrontLoss::SwitchRefused)?,
                None if switched.is_ok() => self.note_front(member)?,
                None if resting.is_none() || reach != SwitchReach::Unread => {
                    self.forget_front(member, reach.loss())?;
                }
                None => {}
            }
        }
        Ok(switched)
    }

    /// Workflow #437 ORD-1c fix round 1 (the review's point 3, as the coordinator ruled on board
    /// #437; register §1.373): the one remover of the member in front, called at a switch's failure
    /// and where what is in front of `member`'s device changes without a switch, each
    /// call one line: `FrontLoss::Device` forgets the
    /// device's entry whoever it names (an emulator restart, a switch's Runtime-level failure),
    /// `FrontLoss::Member` and `FrontLoss::CommandFailed` forget it only while it names `member`
    /// (its application stopped, or a command on it failed). Workflow #526 rest quiet: what is left
    /// is a front that is down or one that is not known, as each [`FrontLoss`] says. Nothing for an
    /// instance alone on its device. The map's lock is a leaf: nothing else is taken while it is
    /// held.
    pub(super) fn forget_front(
        &self,
        member: InstanceId,
        loss: FrontLoss,
    ) -> RuntimeHostResult<()> {
        if !crate::policy_host::queue_order_on() || !self.in_group_of_several(member) {
            return Ok(());
        }
        let device = self.device_key(member);
        let mut fronts = lock(&self.device_fronts, HostLocation::SwitchApplication)?;
        let held = fronts.get(&device).copied();
        let was_in_front = held == Some(DeviceFront::Member(member));
        let left = match loss {
            FrontLoss::Member if was_in_front => Some(DeviceFront::Down),
            FrontLoss::CommandFailed if was_in_front => None,
            FrontLoss::Member | FrontLoss::CommandFailed => held,
            FrontLoss::SwitchFailed => Some(DeviceFront::Down),
            FrontLoss::SwitchUnread => held.filter(|front| *front == DeviceFront::Down),
            FrontLoss::SwitchRefused | FrontLoss::Device => None,
        };
        match left {
            Some(front) => {
                fronts.insert(device, front);
            }
            None => {
                fronts.remove(&device);
            }
        }
        Ok(())
    }

    /// Workflow #526 rest quiet, fix round 1 (the review's S1; the coordinator's ruling of 12-26;
    /// `contracts/device-group.md`, "The member in front"): a scheduling pause of `member` ended (by
    /// a resume, a person's or a tool's that hands the instance back, or at its deadline), or the
    /// global one did (none). Someone may have put an application in front by hand meanwhile, so a
    /// front held as down, of the member's device or of every device, is not known any more. A
    /// member held in front stays so, as the pause itself left it. Nothing reaches the device.
    pub(super) fn front_after_pause(&self, member: Option<InstanceId>) -> RuntimeHostResult<()> {
        let device = member.map(|member| self.device_key(member));
        lock(&self.device_fronts, HostLocation::SwitchApplication)?.retain(|key, front| {
            *front != DeviceFront::Down || device.is_some_and(|device| device != *key)
        });
        Ok(())
    }

    /// Workflow #437 ORD-1c fix round 2 (the review on board #437; `contracts/device-group.md`,
    /// "Who forgets it"): what a task step's own application effect on `member` (`stop`, `launch`
    /// or `restart`, on its run's key) leaves in front of the member's device, by the rule of the
    /// `ApplicationLifecycle` request (`host/input.rs`). A stop, and a launch or restart whose
    /// command failed (`succeeded` false), forget the member ([`Self::forget_front`], as
    /// [`FrontLoss::after_effect`] says). A launch or restart that succeeded leaves the member's
    /// own application in front or started, so the member is noted in front as the switch's own
    /// steps note it ([`Self::note_front`]), for a member the switch applies to: after a stop by an
    /// earlier step of the same run, the device would otherwise keep none in front until the
    /// member's next switch. Nothing for an instance alone on its device.
    pub(super) fn front_after_own_application_effect(
        &self,
        member: InstanceId,
        action: ApplicationLifecycleAction,
        succeeded: bool,
    ) -> RuntimeHostResult<()> {
        if let Some(loss) = FrontLoss::after_effect(action, succeeded) {
            return self.forget_front(member, loss);
        }
        if !self.switch_applies(member) {
            return Ok(());
        }
        self.note_front(member)
    }

    /// Workflow #437 ORD-1c (`contracts/device-group.md`, "The member in front"; the
    /// coordinator's rulings 1 and 4 on board #437): the one writer of a member into the map of the
    /// members in front (`HostShared::device_fronts`): `member`, of a device group of several, is
    /// now in front of its device, and every queue wait of its pairs is forgotten (the policy
    /// host's `PolicyHost::forget_queue_waits_of`). Memory only. The device's other members' waits
    /// are left as they are: a member that lost the front waits anew from the first evaluated round
    /// after it.
    fn note_front(&self, member: InstanceId) -> RuntimeHostResult<()> {
        if !crate::policy_host::queue_order_on() {
            return Ok(());
        }
        let device = self.device_key(member);
        lock(&self.device_fronts, HostLocation::SwitchApplication)?
            .insert(device, DeviceFront::Member(member));
        let Some(registration) = self.switch_registration(member)? else {
            return Ok(());
        };
        lock(self.policy()?, HostLocation::SwitchApplication)?
            .forget_queue_waits_of(&registration.instance_alias);
        Ok(())
    }

    /// Workflow #437 ORD-1c: the member the host holds in front of each device of several, by
    /// device key, as a policy cycle reads it (`HostShared::policy_device_groups`); a front that is
    /// down names none.
    pub(super) fn device_fronts(&self) -> RuntimeHostResult<BTreeMap<InstanceId, InstanceId>> {
        Ok(self
            .device_front_states()?
            .into_iter()
            .filter_map(|(device, front)| match front {
                DeviceFront::Member(member) => Some((device, member)),
                DeviceFront::Down => None,
            })
            .collect())
    }

    /// Workflow #526 rest quiet: what the host holds of the front of each device of several, by
    /// device key, as the idle check reads it (`HostShared::member_rest_held`).
    pub(super) fn device_front_states(
        &self,
    ) -> RuntimeHostResult<BTreeMap<InstanceId, DeviceFront>> {
        Ok(lock(
            &self.device_fronts,
            HostLocation::ReadPolicyInstanceRegistry,
        )?
        .clone())
    }

    /// Step 1 of a switch for `alias`, `token`'s member: the key must still validate as the device's,
    /// then one foreground read through the member's registration (`read`). The step's own failure
    /// otherwise: the scheduler's refusal, before any device step, or the read's
    /// ([`Self::switch_read_failed`], its records under `links`).
    fn read_front<T>(
        &self,
        links: EventLinksDraft,
        token: &LeaseToken,
        connection_id: ConnectionId,
        alias: &str,
        read: impl FnOnce(&ExecutionKernel) -> actingcommand_device::DeviceResult<T>,
    ) -> RuntimeHostResult<Result<T, RuntimeHostError>> {
        let now = self.monotonic_ms()?;
        if let Err(error) = lock(&self.scheduler, HostLocation::ValidateRuntimeLease)?
            .validate_write(token, connection_id, now)
        {
            return Ok(Err(RuntimeHostError::scheduler(
                HostLocation::SwitchApplication,
                &error,
            )
            .naming_lease(token.lease_id())));
        }
        match read(self.execution()?) {
            Ok(answer) => Ok(Ok(answer)),
            Err(error) => self
                .switch_read_failed(links, token.instance_id(), alias, &error)
                .map(Err),
        }
    }

    /// Workflow #437 LADDER-FRONT (0.12.205; `contracts/device-group.md`, "Where the switch runs"):
    /// whether the application of `token`'s member is in front of its device ([`OwnFront`]), by step
    /// 1 of a switch ([`Self::read_front`]) and nothing more: nothing is stopped, started or
    /// recorded, and what the host holds in front stays as it was. Of an iOS handset the answer is the
    /// device layer's own, since a switch takes an application that is not in front and no answer
    /// alike. The failure of the step is the step's own, as [`Self::switch_application`] refuses a
    /// member it cannot tell.
    pub(super) fn own_application_in_front(
        &self,
        links: EventLinksDraft,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Result<OwnFront, RuntimeHostError>> {
        let Some(resolved) = self.switch_registration(token.instance_id())? else {
            return Ok(Err(member_mismatch()));
        };
        let alias = resolved.instance_alias.as_str();
        let Some(own) = self.execution()?.assigned_application_id(alias) else {
            return Ok(Err(no_assigned_application()));
        };
        if resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios) {
            return Ok(self
                .read_front(links, token, connection_id, alias, |execution| {
                    execution.observe_ios_application_front(alias)
                })?
                .map(OwnFront::of_ios));
        }
        Ok(self
            .read_front(links, token, connection_id, alias, |execution| {
                execution.observe_foreground_application(alias)
            })?
            .map(|observation| {
                if observation.shows(&own, observation.assigned_user) {
                    OwnFront::InFront
                } else if observation.foreground.is_some() {
                    OwnFront::NotInFront
                } else {
                    OwnFront::Untold(None)
                }
            }))
    }

    /// The switch's steps for `token`'s member, a member of a device group of several
    /// ([`Self::switch_front`]). Workflow #526 rest quiet: `reach` is moved on as they go: once what
    /// is in front was read, and once every member the switch had to stop is stopped. Workflow #526
    /// rest here: with `resting` only what the host holds in front is stopped, and the steps end once
    /// the read finds anything else or a hold came before the stop ([`Self::switch_to_rest`]).
    fn switch_steps(
        &self,
        links: EventLinksDraft,
        token: &LeaseToken,
        connection_id: ConnectionId,
        startup: Option<(&ValidatedRuntimeRequest<'_>, RunNeed)>,
        mut resting: Option<&mut RestSwitch>,
        reach: &mut SwitchReach,
    ) -> RuntimeHostResult<Result<ApplicationSwitch, RuntimeHostError>> {
        let member = token.instance_id();
        let Some(resolved) = self.switch_registration(member)? else {
            return Ok(Err(member_mismatch()));
        };
        let alias = resolved.instance_alias.as_str();
        let Some(own) = self.execution()?.assigned_application_id(alias) else {
            return Ok(Err(no_assigned_application()));
        };
        let read = self.read_front(links.clone(), token, connection_id, alias, |execution| {
            execution.observe_foreground_application(alias)
        })?;
        let observation = match read {
            Ok(observation) => observation,
            Err(cause) => {
                return Ok(Err(switch_failed(
                    alias,
                    ApplicationSwitchStep::ForegroundRead,
                    &own,
                    &cause,
                )));
            }
        };
        *reach = SwitchReach::FrontRead;
        // The coordinator's rulings of 12-25 on the foreground gate, item 4: the switch before a
        // run writes `application.foreground`; a start outside a run writes none, and an iOS
        // handset has no such fact.
        let ios = resolved.handset_system() == Some(actingcommand_contract::DeviceSystem::Ios);
        let records_front = startup.is_some() && !ios;
        // Workflow #515 T3: on an Android handset a member is its package under its Android user,
        // so a clone of the same package under another user is another member (or none).
        if observation.shows(&own, observation.assigned_user) {
            // Workflow #526 rest here, fix round 1 (the review's M1): the host does not hold the member
            // in front when such a switch begins, so somebody opened it: left alone as any other
            // application, and rested on by nobody.
            if let Some(resting) = resting.as_deref_mut() {
                resting.left = Some(RestSwitched::LeftAlone((
                    IdleHold::OtherInFront,
                    Some(alias.to_owned()),
                )));
                return Ok(Ok(ApplicationSwitch {
                    front: observation.foreground,
                    ..ApplicationSwitch::default()
                }));
            }
            if records_front {
                self.record_foreground_application(member, &own)?;
            }
            return Ok(Ok(ApplicationSwitch {
                front: observation.foreground,
                stopped: Vec::new(),
                started: false,
            }));
        }
        // Workflow #526 rest here: an iOS handset names no application but the one it is asked of, so
        // the member the host holds in front is asked for itself.
        let observation = match resting.as_deref() {
            Some(RestSwitch {
                from: RestFrom::Front(held) | RestFrom::Failed { moved_to: held, .. },
                ..
            }) if ios => {
                let Some(held) = self.switch_registration(*held)? else {
                    return Ok(Err(member_mismatch()));
                };
                match self
                    .execution()?
                    .observe_foreground_application(&held.instance_alias)
                {
                    Ok(observation) => observation,
                    Err(error) => {
                        let cause = self.switch_read_failed(links, member, alias, &error)?;
                        return Ok(Err(switch_failed(
                            alias,
                            ApplicationSwitchStep::ForegroundRead,
                            &own,
                            &cause,
                        )));
                    }
                }
            }
            _ => observation,
        };
        let others = self
            .device_members(member)
            .into_iter()
            .filter(|other| *other != member)
            .collect::<Vec<_>>();
        let in_front = self.member_shown(&others, &observation)?;
        let front = observation.foreground;
        // Workflow #526 rest here: the idle check's switch stops the member the host holds in front
        // and no other, and only once the read found it there.
        let run = if resting.is_some() {
            HostPackageRun::IdleStartup
        } else {
            HostPackageRun::StartupPackage
        };
        let to_stop = match resting.as_deref_mut() {
            None => in_front.map_or(others, |other| vec![other]),
            Some(resting) => {
                let stops = match (resting.from, in_front, front.as_deref()) {
                    (
                        RestFrom::Front(held) | RestFrom::Failed { moved_to: held, .. },
                        Some(shown),
                        _,
                    ) if held == shown => Some(vec![held]),
                    // Fix round 3: the device was acted on since the move failed and tells nothing in
                    // front, so whether it can be started now is not known. What is held in front
                    // stays, so the move is tried again after its hold.
                    (RestFrom::Failed { acted: true, .. }, None, None) => {
                        resting.left = Some(RestSwitched::Held((IdleHold::FrontUnknown, None)));
                        return Ok(Ok(ApplicationSwitch::default()));
                    }
                    (RestFrom::Failed { .. }, _, _) => Some(Vec::new()),
                    (RestFrom::Down, None, Some(package)) if !ios => {
                        match self.rest_home_shown(alias, &own, package)? {
                            Ok(home) => home.then(Vec::new),
                            Err(failure) => return Ok(Err(failure)),
                        }
                    }
                    _ => None,
                };
                let Some(stops) = stops else {
                    resting.left = Some(RestSwitched::LeftAlone(match in_front {
                        Some(other) => (
                            IdleHold::OtherInFront,
                            self.switch_registration(other)?
                                .map(|instance| instance.instance_alias),
                        ),
                        None if front.is_some() => (IdleHold::OutsideInFront, None),
                        None => (IdleHold::FrontUnknown, None),
                    }));
                    return Ok(Ok(ApplicationSwitch {
                        front,
                        ..ApplicationSwitch::default()
                    }));
                };
                stops
            }
        };
        if let Some((_, need)) = startup
            && let Err(refusal) = self.borrowed_key_admits(token, connection_id, need)?
        {
            return Ok(Err(switch_failed(
                alias,
                ApplicationSwitchStep::StartupPackage,
                &own,
                &refusal,
            )));
        }
        #[cfg(test)]
        if resting.is_some() {
            self.idle_rest_on_key_for_test();
        }
        // Workflow #526 rest here, fix round 1 (the review's S1): somebody who paused an application
        // since the key's look keeps it.
        if let Some(resting) = resting.as_deref_mut()
            && let Some(held) = self.rest_switch_held(member, &to_stop)?
        {
            resting.left = Some(RestSwitched::Held(held));
            return Ok(Ok(ApplicationSwitch {
                front,
                ..ApplicationSwitch::default()
            }));
        }
        // SWITCH-LONE fix round 1 (the review's S2): a run's switch about to run the startup
        // package records the package it read in front, so the ledger keeps why the startup run
        // ran. Nothing is written with no resumed activity reported.
        if records_front && let Some(read) = front.as_deref() {
            self.record_foreground_application(member, read)?;
        }
        let causation_id = self
            .events
            .issuer()
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let mut stopped = Vec::new();
        for other in to_stop {
            let mut force_stopped = false;
            let ended = self.stop_member_application(
                token,
                connection_id,
                other,
                causation_id,
                &mut force_stopped,
            );
            // Workflow #526 rest here, fix round 3: whatever fails from here on, the idle check's switch
            // says whose stop it asked for; and one whose force-stop went through left the front down,
            // though the close of its session then failed.
            if let Some(resting) = resting.as_deref_mut() {
                resting.stopped = Some(other);
                if force_stopped {
                    *reach = SwitchReach::OthersStopped;
                }
            }
            match ended? {
                Ok(stopped_alias) => stopped.push(stopped_alias),
                Err(failure) => return Ok(Err(failure)),
            }
        }
        *reach = SwitchReach::OthersStopped;
        // Workflow #437 MAPP-2b: before a start outside a run the caller's own action starts the
        // member's application; only a run's switch runs its startup package.
        let Some((request, need)) = startup else {
            return Ok(Ok(ApplicationSwitch {
                front,
                stopped,
                started: false,
            }));
        };
        // SWITCH-LONE fix round 1 (the review's M1): the startup run gets its own lease time on
        // the key, renewed for it when less is left.
        let token = match self.renew_for_startup_run(request, token, connection_id, need)? {
            Ok(token) => token,
            Err(cause) => {
                return Ok(Err(switch_failed(
                    alias,
                    ApplicationSwitchStep::LeaseRenewal,
                    &own,
                    &cause,
                )));
            }
        };
        // Workflow #526 rest here, fix rounds 1 and 2: what the member is started over is told, and
        // keeps nothing from starting. From a front held down it is the home screen just read.
        if resting.is_some_and(|resting| resting.from != RestFrom::Down) && !ios {
            self.note_taken_meanwhile(links.clone(), member, alias, &own)?;
        }
        match self.run_startup_package_on_borrowed_key(
            &token,
            connection_id,
            links,
            request.request_id(),
            causation_id,
            need,
            run,
        )? {
            Ok(_) => {
                // The startup run that succeeded brought the member's application to the front:
                // the fact names it again, with no second read.
                if records_front {
                    self.record_foreground_application(member, &own)?;
                }
                Ok(Ok(ApplicationSwitch {
                    front,
                    stopped,
                    started: true,
                }))
            }
            // No startup step ran. Keep this one-attempt refusal as itself: wrapping it
            // would start a switch cooldown and count it as a failing switch.
            Err(cause)
                if cause.code() == HostCode::EmulatorStateReadFailed.as_str()
                    && cause.operation() == HostLocation::CheckEmulatorName.as_str() =>
            {
                Ok(Err(cause))
            }
            Err(cause) => Ok(Err(switch_failed(
                alias,
                ApplicationSwitchStep::StartupPackage,
                &own,
                &cause,
            ))),
        }
    }

    /// Which of `members` `observation` shows in front, by its application and (Workflow #515 T3) its
    /// Android user; none when it shows none of theirs.
    fn member_shown(
        &self,
        members: &[InstanceId],
        observation: &crate::ForegroundApplicationObservation,
    ) -> RuntimeHostResult<Option<InstanceId>> {
        if observation.foreground.is_none() {
            return Ok(None);
        }
        for member in members {
            let Some(registration) = self.switch_registration(*member)? else {
                continue;
            };
            let execution = self.execution()?;
            let alias = &registration.instance_alias;
            if let Some(application) = execution.assigned_application_id(alias)
                && observation.shows(&application, execution.assigned_android_user(alias))
            {
                return Ok(Some(*member));
            }
        }
        Ok(None)
    }

    /// Workflow #526 rest here: whether `package`, read in front, is the home screen
    /// (`HostShared::home_screen_in_front`), as a step of the switch to `alias`, whose application is
    /// `own`: a read that failed short of fatal fails the switch at its foreground read.
    fn rest_home_shown(
        &self,
        alias: &str,
        own: &str,
        package: &str,
    ) -> RuntimeHostResult<Result<bool, RuntimeHostError>> {
        match self.home_screen_in_front(alias, package) {
            Ok(home) => Ok(Ok(home)),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => Ok(Err(switch_failed(
                alias,
                ApplicationSwitchStep::ForegroundRead,
                own,
                &error,
            ))),
        }
    }

    /// Workflow #526 rest here, fix round 1 (the review's S2): the front read once more after the stop
    /// of the member in front, right before `member` (`alias`, its application `own`) is started:
    /// one info record naming the application in front (`HostShared::record_rest_taken`) when that is
    /// neither the home screen nor the member's own, which is then started over it. Fix round 2 (the
    /// coordinator's ruling): it keeps nothing from starting. What a stop uncovers is mostly an
    /// application left below it, not one opened in that second, and one that keeps no handset's
    /// screen on must not stay in front with the stopped one gone. So a read that failed is recorded as
    /// itself and the start goes on.
    fn note_taken_meanwhile(
        &self,
        links: EventLinksDraft,
        member: InstanceId,
        alias: &str,
        own: &str,
    ) -> RuntimeHostResult<()> {
        let observation = match self.execution()?.observe_foreground_application(alias) {
            Ok(observation) => observation,
            Err(error) => {
                let _recorded = self.switch_read_failed(links, member, alias, &error)?;
                return Ok(());
            }
        };
        let Some(package) = observation
            .foreground
            .as_deref()
            .filter(|_| !observation.shows(own, observation.assigned_user))
        else {
            return Ok(());
        };
        match self.home_screen_in_front(alias, package) {
            Ok(true) => Ok(()),
            Ok(false) => self.record_rest_taken(links, alias, package),
            Err(error) if error.is_fatal() => Err(error),
            Err(error) => self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&error),
                links,
                None,
            ),
        }
    }

    /// The switch's foreground read through `member`'s registration failed: the member's
    /// `device.connected`, `application.foreground` and
    /// `task.page` are dropped with `adb_unreachable`, and an adb child or pipe left unconfirmed
    /// fences the member, under `links` (the caller's, with the member and the key's lease). The
    /// cause is `instance_resources_fenced` then, else `application_foreground_unknown`.
    ///
    /// FG-LOST (the coordinator's ruling of 12-11; `contracts/device-group.md`, "Never a ladder
    /// from a failed switch"): a read that fenced nothing is recorded as itself too (its lifecycle
    /// failure, `runtime.failed`, the read's
    /// native text on it as a foreign `caused_by`), under `links`, so direction ① counts it under
    /// the member; no `command.rejected` is written, since no input was asked for. A fenced read
    /// is the fence's, as before.
    fn switch_read_failed(
        &self,
        links: EventLinksDraft,
        member: InstanceId,
        alias: &str,
        error: &actingcommand_device::DeviceError,
    ) -> RuntimeHostResult<RuntimeHostError> {
        self.invalidate_adb_baseline(member)?;
        let detail = format!("instance_alias={alias}; adb_failed={error}");
        if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
            let mut unconfirmed = RuntimeHostError::fatal(
                HostCode::ApplicationForegroundUnknown,
                HostLocation::SwitchApplication,
                RuntimeErrorCode::RuntimeHalted,
            )
            .with_native_detail(detail);
            unconfirmed.lifecycle.instance_id = Some(member);
            unconfirmed.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
            return self.settle_unconfirmed_adb(unconfirmed, member, links);
        }
        let mut unknown = RuntimeHostError::request(
            HostCode::ApplicationForegroundUnknown,
            HostLocation::SwitchApplication,
            RuntimeErrorCode::InvalidRequest,
        )
        .with_native_detail(detail);
        unknown.lifecycle.instance_id = Some(member);
        self.append_lifecycle_failure(
            RuntimeLifecycleFailureStage::OperationCleanup,
            RuntimeLifecycleFailure::Host(&unknown),
            links,
            None,
        )?;
        Ok(unknown)
    }

    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run", step 2): the
    /// application of `member`, another member of the device group whose key `token` is (the
    /// key of the run that holds the device), force-stopped under that key; the stopped
    /// member's alias.
    ///
    /// Before any device step: the key's holder must be a member of a device group of several
    /// and `member` another member of it, and the key must validate as the device's
    /// (`validate_write`); otherwise the stop is refused, `instance_mismatch` or the scheduler's
    /// refusal. Then a host-minted `ApplicationLifecycle { stop }` request for `member`, under
    /// `causation_id`, writes `command.received` and `command.validated` and runs the existing
    /// application command on the member (`control_member_application`): `scheduler.admitted`,
    /// `application.intent` and `application.completed` (or `application.failed`), all under
    /// the member's links with the key's lease. Once the force-stop succeeded, the stopped
    /// member's `application.foreground` and `task.page` are dropped; then the session the stop
    /// used is closed under the key, whatever the stop's result. A failure of the stop is
    /// written as the rung's stop writes it (the command's records, then the lifecycle failure);
    /// it, or a failed close, is returned as `application_switch_failed` at step `stop`, with the
    /// stopped member's package. The key stays with its run whatever the result. Workflow #526 rest
    /// here, fix round 3: `force_stopped` is set once the force-stop succeeded, whatever the close then
    /// does.
    pub(super) fn stop_member_application(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        member: InstanceId,
        causation_id: IssuedCausationId,
        force_stopped: &mut bool,
    ) -> RuntimeHostResult<Result<String, RuntimeHostError>> {
        let holder = token.instance_id();
        let Some(holder_registration) = self.switch_registration(holder)? else {
            return Ok(Err(member_mismatch()));
        };
        let Some(target) = self.switch_registration(member)? else {
            return Ok(Err(member_mismatch()));
        };
        let Some(application_id) = self
            .execution()?
            .assigned_application_id(&target.instance_alias)
        else {
            return Ok(Err(no_assigned_application()));
        };
        let failed = |cause: &RuntimeHostError| {
            switch_failed(
                &holder_registration.instance_alias,
                ApplicationSwitchStep::Stop,
                &application_id,
                cause,
            )
        };
        if !self.in_group_of_several(holder)
            || member == holder
            || !self.device_members(holder).contains(&member)
        {
            return Ok(Err(failed(&member_mismatch())));
        }
        let now = self.monotonic_ms()?;
        if let Err(error) = lock(&self.scheduler, HostLocation::ValidateRuntimeLease)?
            .validate_write(token, connection_id, now)
        {
            let refusal = RuntimeHostError::scheduler(HostLocation::SwitchApplication, &error)
                .naming_lease(token.lease_id());
            return Ok(Err(failed(&refusal)));
        }
        let action = ApplicationLifecycleAction::Stop;
        let issuer = self.events.issuer();
        let (actor, source) = scheduled_request_transport_origin(target.provenance());
        let invalid = || {
            RuntimeHostError::fatal(
                HostCode::HostKeyRequestInvalid,
                HostLocation::SwitchApplication,
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        let message = RuntimeRequest::new(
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
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: target.instance_alias.clone(),
                holder_id: token.holder_id(),
                action,
            },
        )
        .map_err(|_| invalid())?;
        let stop = message.validate().map_err(|_| invalid())?;
        let stop_links = self.events.request_links(&stop, Some(member), None, None);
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
        let stop_failure =
            match self.control_member_application(&stop, token, &target, action, connection_id) {
                // F4: once the force-stop succeeded the member shows no page any more, whatever
                // the close of its session below then does.
                Ok(_) => {
                    *force_stopped = true;
                    self.forget_stopped_application_facts(member)?;
                    None
                }
                Err(mut failure) => {
                    // Workflow #403: an unconfirmed close fences the stopped member (or, when no
                    // single instance owns it, retains the owner and marks the Runtime fatal);
                    // the key stays with its run.
                    if let UnconfirmedResources::Fenced(fence) = self.settle_unconfirmed_resources(
                        &failure.error,
                        Some(member),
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
                        stop_links.clone(),
                        None,
                    )?;
                    Some(*failure.error)
                }
            };
        // A member of a group of several keeps no session while another member holds the
        // device: the session the stop used is closed under the key, whatever the stop's result.
        // The close path records its own failure and settles an unconfirmed close.
        let close_failure = {
            let instance_guard = self
                .instance_guard(holder)
                .map_err(|failure| *failure.error)?;
            let _admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
            match self.close_member_resources_result(
                token,
                member,
                connection_id,
                stop_links.clone(),
            ) {
                Ok(closed) => closed.err().map(|close_error| {
                    RuntimeHostError::execution(HostLocation::CloseExecutionSession, &close_error)
                }),
                // Workflow #475 (`contracts/read-session-resource-close.md`): the run's key
                // lapsed before this close, and the lapsed lease refused it before it began
                // (`expiry_close_refused`). Nothing was closed. As at the lease's expiry (#458)
                // the refusal is recorded once, fences the stopped member only and the close of
                // its session is owed under the key (`fence_expired_close_of`), still under the
                // device's admission guard; the key's end (the run's, or the expiry) hands the
                // device to no one and makes that close once the lease has ended. The stop fails
                // with the refusal as its close's failure (`application_switch_failed`, step
                // `stop`). A failure of the Runtime itself in the fence stays fatal. Fix round 1:
                // the refusal the close met was made fatal where the close path built it
                // (`retire_instance_resources`), so the stop hands on a refusal of its own that is
                // not: the scheduler's `lease_expired` naming the key's lease, at this close. The
                // stop's preparation meets the same refusal in `control_application_of`, which
                // answers it the same way, so its failure above is not fatal either.
                Err(refused) if self.expiry_close_refused(&refused.error) => {
                    self.fence_expired_close_of(token, member, *refused.error, stop_links)?;
                    Some(
                        RuntimeHostError::scheduler(
                            HostLocation::CloseExecutionSession,
                            &SchedulerError::LeaseExpired,
                        )
                        .naming_lease(token.lease_id()),
                    )
                }
                Err(failure) => return Err(*failure.error),
            }
        };
        #[cfg(test)]
        let close_failure = close_failure.or_else(|| self.take_member_close_failure_for_test());
        match (stop_failure, close_failure) {
            (Some(stop_failure), Some(close_failure)) => {
                return Ok(Err(failed(
                    &stop_failure.with_related_failure("cleanup", &close_failure),
                )));
            }
            (Some(failure), None) | (None, Some(failure)) => return Ok(Err(failed(&failure))),
            (None, None) => {}
        }
        Ok(Ok(target.instance_alias))
    }
}

impl RuntimeHost {
    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run"): the one
    /// entry of the switch before a run of the member `token` names, on that run's key (`token`
    /// on `connection_id`); `request` is the run's request and `after_ms` the time the run needs
    /// on the key after the switch. Workflow #437 MAPP-2b: the run paths call the switch inside
    /// the host (`HostShared::switch_before_run`); this entry stays for a caller that holds a
    /// member's key itself. An instance alone on its device is left alone (an empty
    /// [`ApplicationSwitch`]), but an iOS handset (Workflow #479 IOS-ENTRY) and an instance alone
    /// that declares a startup package (SWITCH-LONE). `Ok(Err)` is the switch's failure,
    /// `application_switch_failed` with its step; `Err` a Runtime-level failure.
    pub fn switch_application(
        &self,
        request: &RuntimeRequest,
        token: &LeaseToken,
        connection_id: ConnectionId,
        after_ms: u64,
    ) -> RuntimeHostResult<Result<ApplicationSwitch, RuntimeHostError>> {
        let validated = request.validate().map_err(|_| {
            RuntimeHostError::request(
                RuntimeErrorCode::InvalidRequest,
                HostLocation::SwitchApplication,
                RuntimeErrorCode::InvalidRequest,
            )
        })?;
        let shared = self.work_ref(HostLocation::SwitchApplication)?;
        let links = shared.events.request_links(
            &validated,
            Some(token.instance_id()),
            Some(token.lease_id()),
            None,
        );
        shared.switch_application(
            links,
            &validated,
            token,
            connection_id,
            RunNeed::For(after_ms),
        )
    }
}

/// Workflow #437 MAPP-2a, tests: the failed close a test asked for.
#[cfg(test)]
impl HostShared {
    /// The failure of the close of the session a member's stop used, once, when a test asked for
    /// it ([`RuntimeHost::fail_next_member_close_for_test`]); `None` otherwise.
    fn take_member_close_failure_for_test(&self) -> Option<RuntimeHostError> {
        self.member_close_failure_for_test
            .swap(false, Ordering::AcqRel)
            .then(|| {
                RuntimeHostError::request(
                    RuntimeErrorCode::BackendOperationFailed,
                    HostLocation::CloseExecutionSession,
                    RuntimeErrorCode::BackendOperationFailed,
                )
            })
    }

    /// Workflow #437 MAPP-2d: once, when a test asked for it
    /// ([`RuntimeHost::refuse_next_switch_renewal_for_test`]), the token the next renewal after a
    /// switch is asked with: `token`'s lease with an expiry the scheduler does not hold, as a token
    /// left behind by a renewal or a takeover elsewhere, so the scheduler refuses it
    /// (`lease_mismatch`) and the key itself is untouched; `None` otherwise.
    fn renewal_token_for_test(&self, token: &LeaseToken) -> Option<LeaseToken> {
        if !self
            .switch_renewal_refusal_for_test
            .swap(false, Ordering::AcqRel)
        {
            return None;
        }
        LeaseToken::new(
            token.owner_epoch(),
            token.lease_id(),
            token.instance_id(),
            token.holder_id(),
            token.expires_at_monotonic_ms().saturating_add(1),
        )
        .ok()
    }

    /// Workflow #437 MAPP-2d: once, when a test asked for it
    /// ([`RuntimeHost::fail_next_run_after_switch_for_test`]), the failure of the next member's
    /// run right after its switch (its renewal included) and before anything else of the run:
    /// `backend_operation_failed`, as a failure of the run's next step would be; `None`
    /// otherwise.
    pub(super) fn take_run_failure_after_switch_for_test(&self) -> Option<RequestFailure> {
        self.run_failure_after_switch_for_test
            .swap(false, Ordering::AcqRel)
            .then(|| {
                RequestFailure::request(
                    RuntimeHostError::request(
                        RuntimeErrorCode::BackendOperationFailed,
                        HostLocation::SwitchApplication,
                        RuntimeErrorCode::BackendOperationFailed,
                    ),
                    RuntimeReceiptState::Failed,
                    None,
                )
            })
    }

    /// Workflow #437 ORD-1c fix round 1: once, when a test asked for it
    /// ([`RuntimeHost::fail_next_switch_steps_for_test`]), a Runtime-level failure of the switch's
    /// steps after they ran (`backend_operation_failed`, not fatal); `None` otherwise.
    fn take_switch_steps_failure_for_test(&self) -> Option<RuntimeHostError> {
        self.switch_steps_failure_for_test
            .swap(false, Ordering::AcqRel)
            .then(|| {
                RuntimeHostError::request(
                    RuntimeErrorCode::BackendOperationFailed,
                    HostLocation::SwitchApplication,
                    RuntimeErrorCode::BackendOperationFailed,
                )
            })
    }

    /// Workflow #437 MAPP-2d fix round 1: once, when a test asked for it
    /// ([`RuntimeHost::release_failed_policy_run_with_granted_token_for_test`]), `granted`, the
    /// token a policy run was granted, for the release of its failed settlement in place of the
    /// token [`Self::run_token`] resolves, as a build that released with the granted token would;
    /// `None` otherwise.
    pub(super) fn take_granted_token_release_for_test(
        &self,
        granted: &LeaseToken,
    ) -> Option<LeaseToken> {
        self.granted_token_release_for_test
            .swap(false, Ordering::AcqRel)
            .then(|| granted.clone())
    }
}

/// Workflow #437 MAPP-2a, tests: the switch's parts one by one, and how often its entry was
/// reached.
#[cfg(test)]
impl RuntimeHost {
    /// The stop part ([`HostShared::stop_member_application`]): `member_alias`'s application
    /// stopped under `token`'s key, with a fresh causation id.
    pub(crate) fn stop_member_application_for_test(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        member_alias: &str,
    ) -> RuntimeHostResult<Result<String, RuntimeHostError>> {
        let location = crate::codes::test_spellings::TestLocation::StopMemberApplicationForTest;
        let shared = self.shared_ref(location)?;
        let member = shared
            .resolve_instance(member_alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let causation_id = shared
            .events
            .issuer()
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        shared.stop_member_application(token, connection_id, member, causation_id, &mut false)
    }

    /// The startup part (`HostShared::run_startup_package_on_borrowed_key`): the startup package
    /// of `token`'s member on that key, under the links of `request` (the member's run's request)
    /// and a fresh causation id.
    pub(crate) fn run_borrowed_startup_for_test(
        &self,
        request: &RuntimeRequest,
        token: &LeaseToken,
        connection_id: ConnectionId,
        after_ms: u64,
    ) -> RuntimeHostResult<Result<(), RuntimeHostError>> {
        let location = crate::codes::test_spellings::TestLocation::RunBorrowedStartupForTest;
        let shared = self.shared_ref(location)?;
        let validated = request.validate().map_err(|_| {
            RuntimeHostError::request(
                RuntimeErrorCode::InvalidRequest,
                location,
                RuntimeErrorCode::InvalidRequest,
            )
        })?;
        let causation_id = shared
            .events
            .issuer()
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let links = shared.events.request_links(
            &validated,
            Some(token.instance_id()),
            Some(token.lease_id()),
            None,
        );
        Ok(shared
            .run_startup_package_on_borrowed_key(
                token,
                connection_id,
                links,
                validated.request_id(),
                causation_id,
                RunNeed::For(after_ms),
                HostPackageRun::StartupPackage,
            )?
            .map(|_| ()))
    }

    /// The next close of the session a member's stop used fails after the stop (once), as a
    /// paired session's close can; the fake device keeps nothing open there to fail.
    pub(crate) fn fail_next_member_close_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::FailNextMemberCloseForTest;
        self.shared_ref(location)?
            .member_close_failure_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 MAPP-2d: the next renewal after a member's switch is asked with a token the
    /// scheduler does not hold, so the scheduler refuses it (`lease_mismatch`); the key stays the
    /// run's, untouched (`HostShared::renewal_token_for_test`).
    pub(crate) fn refuse_next_switch_renewal_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::RefuseNextSwitchRenewalForTest;
        self.shared_ref(location)?
            .switch_renewal_refusal_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 MAPP-2d: the next member's run fails right after its switch, its renewal
    /// included, before anything else of the run (`backend_operation_failed`): a policy run before
    /// its request lifecycle, so its failed settlement releases its key; a direct run before its
    /// deadline is set again, so its failure path releases it.
    pub(crate) fn fail_next_run_after_switch_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::FailNextRunAfterSwitchForTest;
        self.shared_ref(location)?
            .run_failure_after_switch_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 MAPP-2d fix round 1: the next release of a policy run's failed settlement
    /// (`HostShared::ensure_scheduled_policy_lease_released`) takes the token the run was granted,
    /// not the one the scheduler holds (`HostShared::take_granted_token_release_for_test`): what a
    /// build that released with the granted token would do after a renewal.
    pub(crate) fn release_failed_policy_run_with_granted_token_for_test(
        &self,
    ) -> RuntimeHostResult<()> {
        let location =
            crate::codes::test_spellings::TestLocation::ReleaseFailedPolicyRunWithGrantedTokenForTest;
        self.shared_ref(location)?
            .granted_token_release_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 MAPP-2b: with `off`, nothing of MAPP-2b applies to any instance from now on
    /// (`HostShared::switch_applies` answers `false`), as before the slice. It exists in this
    /// crate's test build only (the field and its check in `switch_applies` are `#[cfg(test)]`):
    /// a member's run with it off shows that the group check is the slice's only entry.
    pub(crate) fn switch_off_for_test(&self, off: bool) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::SwitchOffForTest;
        self.shared_ref(location)?
            .switch_off_for_test
            .store(off, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 MAPP-2b: the time left of `alias`'s switch cooldown on the Runtime clock,
    /// `None` when none runs (as the host keeps it, in memory).
    pub(crate) fn switch_cooldown_remaining_ms_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let location = crate::codes::test_spellings::TestLocation::SwitchCooldownForTest;
        let shared = self.shared_ref(location)?;
        let member = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let now = shared.monotonic_ms()?;
        Ok(lock(&shared.switch_cooldowns, location)?
            .get(&member)
            .filter(|until| **until > now)
            .map(|until| until - now))
    }

    /// SWITCH-ALERT: `alias`'s series of failed switches as the host keeps it (memory only): when
    /// its first failed (the Runtime clock's Unix time), how many failed, and whether a person was
    /// told; `None` while it has none.
    pub(crate) fn switch_failing_for_test(
        &self,
        alias: &str,
    ) -> RuntimeHostResult<Option<(u64, u32, bool)>> {
        let location = crate::codes::test_spellings::TestLocation::SwitchCooldownForTest;
        let shared = self.shared_ref(location)?;
        let instance = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(lock(&shared.switch_failing, location)?
            .get(&instance)
            .map(|series| (series.since_unix_ms, series.count, series.told)))
    }

    /// SWITCH-ALERT: one tick of the series of failed switches at the host clock, as the lease
    /// sweep runs it (`HostShared::tell_failing_switches`).
    pub(crate) fn switch_failing_tick_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::SwitchCooldownForTest;
        self.shared_ref(location)?.tell_failing_switches()
    }

    /// Workflow #437 MAPP-2b: how many members the host keeps a switch cooldown for, ended ones
    /// included until a policy cycle forgets them.
    pub(crate) fn switch_cooldown_entries_for_test(&self) -> RuntimeHostResult<usize> {
        let location = crate::codes::test_spellings::TestLocation::SwitchCooldownForTest;
        Ok(lock(&self.shared_ref(location)?.switch_cooldowns, location)?.len())
    }

    /// Workflow #437 MAPP-2b: the switch time the settlement of the dispatch `decision_id` will
    /// take out of its run's own time, as its dispatch clock holds it now; `None` when the
    /// dispatch has no clock.
    pub(crate) fn policy_switch_ms_for_test(
        &self,
        decision_id: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let location = crate::codes::test_spellings::TestLocation::PolicySwitchTimeForTest;
        Ok(
            lock(&self.shared_ref(location)?.policy_dispatch_clocks, location)?
                .get(decision_id)
                .map(|clock| clock.switch_ms),
        )
    }

    /// Workflow #437 ORD-1c: the alias of the member the host holds in front of `alias`'s device,
    /// `None` when it holds none (as the map of the members in front has it, in memory).
    pub(crate) fn device_front_for_test(&self, alias: &str) -> RuntimeHostResult<Option<String>> {
        let location = crate::codes::test_spellings::TestLocation::QueueOrderForTest;
        let shared = self.shared_ref(location)?;
        let member = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        let Some(DeviceFront::Member(front)) = lock(&shared.device_fronts, location)?
            .get(&shared.device_key(member))
            .copied()
        else {
            return Ok(None);
        };
        Ok(lock(&shared.registered_instances, location)?
            .get(&front)
            .map(|instance| instance.instance_alias.clone()))
    }

    /// Workflow #526 A3a, tests: notes `alias`, a member of a device group of several, in front of
    /// its device, as its switch does when its steps end with the member's application in front
    /// (`HostShared::note_front`).
    pub(crate) fn note_device_front_for_test(&self, alias: &str) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::QueueOrderForTest;
        let shared = self.shared_ref(location)?;
        let member = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.note_front(member)
    }

    /// Workflow #437 ORD-1c fix round 1: the next switch's steps run and then end with a
    /// Runtime-level failure (`HostShared::take_switch_steps_failure_for_test`), as a failure of
    /// their own records would.
    pub(crate) fn fail_next_switch_steps_for_test(&self) -> RuntimeHostResult<()> {
        let location = crate::codes::test_spellings::TestLocation::QueueOrderForTest;
        self.shared_ref(location)?
            .switch_steps_failure_for_test
            .store(true, Ordering::Release);
        Ok(())
    }

    /// Workflow #437 ORD-1c: the start of the queue wait of `task_id` on `alias` that the next
    /// evaluation passes, the last evaluation's verdicts applied; `None` when the pair has none.
    pub(crate) fn queue_wait_start_for_test(
        &self,
        task_id: &str,
        alias: &str,
    ) -> RuntimeHostResult<Option<u64>> {
        let location = crate::codes::test_spellings::TestLocation::QueueOrderForTest;
        let shared = self.shared_ref(location)?;
        Ok(lock(shared.policy()?, location)?.queue_wait_start_for_test(task_id, alias))
    }

    /// How many times the switch's entry was reached since the host started.
    pub(crate) fn switch_entries_for_test(&self) -> RuntimeHostResult<u64> {
        let location = crate::codes::test_spellings::TestLocation::SwitchEntriesForTest;
        Ok(self
            .shared_ref(location)?
            .switch_entries_for_test
            .load(Ordering::Acquire))
    }

    /// Workflow #479 IOS-ENTRY: whether the switch before a run takes part in a run of `alias`
    /// (`HostShared::switches_before_run`): a member of a device group of several, an iOS
    /// handset, or (SWITCH-LONE) an instance alone that declares a startup package.
    pub(crate) fn switches_before_run_for_test(&self, alias: &str) -> RuntimeHostResult<bool> {
        let location = crate::codes::test_spellings::TestLocation::SwitchEntriesForTest;
        let shared = self.shared_ref(location)?;
        let instance = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        shared.switches_before_run(instance)
    }

    /// Workflow #437 LADDER-FRONT: whether `alias` is a member of a device group of several the
    /// switch applies to (`HostShared::switch_applies`), which the ladder's return-home rung asks
    /// before it renews or reads anything.
    pub(crate) fn switch_applies_for_test(&self, alias: &str) -> RuntimeHostResult<bool> {
        let location = crate::codes::test_spellings::TestLocation::SwitchEntriesForTest;
        let shared = self.shared_ref(location)?;
        let instance = shared
            .resolve_instance(alias)
            .map_err(|failure| *failure.error)?
            .instance_id();
        Ok(shared.switch_applies(instance))
    }

    /// Workflow #437 LADDER-FRONT: the look the ladder's return-home rung takes before a run of its
    /// package, on the key `token` (`HostShared::own_application_in_front`).
    pub(crate) fn own_application_in_front_for_test(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Result<OwnFront, RuntimeHostError>> {
        let location = crate::codes::test_spellings::TestLocation::SwitchEntriesForTest;
        self.shared_ref(location)?.own_application_in_front(
            EventLinksDraft::default(),
            token,
            connection_id,
        )
    }

    /// The time `token` has left on the Runtime clock while the scheduler still takes it, whole
    /// (expiry included), as the device's key on `connection_id`; `None` once it does not.
    pub(crate) fn key_remaining_ms_for_test(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<Option<u64>> {
        let location = crate::codes::test_spellings::TestLocation::KeyRemainingForTest;
        let shared = self.shared_ref(location)?;
        let now = shared.monotonic_ms()?;
        Ok(lock(&shared.scheduler, location)?
            .validate_write(token, connection_id, now)
            .ok()
            .map(|()| token.expires_at_monotonic_ms().saturating_sub(now)))
    }
}
