// SPDX-License-Identifier: AGPL-3.0-only

//! The stuck-recovery ladder (Runtime slice #316-B4; Workflow #369 H-1, H-3; Workflow #387 D1c).
//!
//! Workflow #387 D1c (frozen model M387 v1.2): everything the ladder decides by comes from the
//! `recovery_ladder` configuration in effect (`crates/runtime-config`), never from a code
//! constant (Alice 10-09). A ladder takes the section as its snapshot when it is admitted and
//! climbs by that one to its end, queue included (§4.7); `recovery_ladder_started` names its
//! digest. The triggers are an ordered list of trigger items matched by a code's class or by
//! the code (§3.1), with an exclusion list:
//!
//! - the task stage: a policy run's failed lease end (`cleanup_scheduled_failure_with_run_links`,
//!   to which only the policy-run path passes a `LadderTrigger`), and a direct run's (CLI or
//!   console task-run, MCP `ac_run_pack`) failed end only under `rules.direct_runs = trigger`
//!   (B1; Workflow #369-3, coordinator rulings Q1 and P1);
//! - the startup and connection preparation stages: a failed daemon-start or connection
//!   preparation (emulator start or restart, resume, self-check) whose resources were disposed
//!   of safely;
//! - direction ① (`stability_warnings`, §3.4): the `count`-th failure of an item's classes or
//!   codes on one instance within `window_ms`, counted in memory as records are committed (one
//!   failure once, however many records it commits: Workflow #387 D1c-H) and admitted by the
//!   lease sweep, never on the write path;
//! - a resource fence (Workflow #403), which matches no trigger item: a fence that manual work
//!   met starts none while `rules.direct_runs = exempt` (B1, coordinator ruling 4).
//!
//! A scheduled run's ladder is decided inside the run's failed lease end: an admitted ladder
//! that starts `immediately` turns that end into a transfer of the key to the ladder's claim,
//! so nothing can take the instance between the failure and the climb; one that waits for
//! performance release, or that is queued behind another ladder (B3 `queue`), waits in the
//! instance's queue instead. A daemon-start preparation's ladder is queued as a claim after the
//! preparation released its dedicated lease; after a preparation on a held key, the key's
//! release hands the key straight to the ladder's claim (`release_to_preparation_ladder`).
//! Either way the ladder climbs on its instance's worker (`host_claims`) and holds the key from
//! its first rung to its end (H-3): rung runs run on its token, each after the ladder queued
//! its own continuation, to which the run's release hands the key back; the ladder renews
//! before every step whose bound exceeds what is left; at every step it checks the rules that
//! stay in code (`ladder_invariants`, §2.2b); and it releases once.
//!
//! The rungs, in the configured order, are existing work under the instance's key:
//! `return_home` runs the failed run's bound recovery package as a standalone contained task
//! (when it bound none, the return-home package actingd configures for its package's game and
//! server, with the configured deadline; Workflow #336 L2d; a ladder without a failed run takes
//! the instance's startup package's), `application_restart` force-stops the instance's assigned
//! application and then schedules and runs the instance's startup package (Workflow #369-2),
//! and `emulator_restart` confirms Stop before Start through the existing control owner, then
//! prepares the discovered binding. Environment readiness and a configured package's target
//! attainment are separate facts. Missing packages skip only the affected rung; an unavailable
//! entry channel skips it or fails it (B5). A trigger item may start the climb at a later rung;
//! the rungs before it are skipped (`before_start_rung`). The original task is never re-run.
//!
//! #411 B37 (A35-S1): a rung run that completes on a mapping its package marks `busy` (the
//! instance still shows an activity in progress) does not recover the instance. The ladder holds
//! its key for `recovery_ladder.busy.outcome.recheck_ms` and runs the return-home rung again,
//! within `busy.outcome.max_wait_ms` of the climb's first busy end; at that limit
//! `busy.outcome.on_exhausted` ends the ladder without a restart (`stop`) or goes on to the next
//! rung (`escalate`). A rung is escalated past at most once; the return-home rung runs again
//! after a busy hold, and `rungs_tried` counts distinct rungs.
//!
//! Workflow #437 LADDER-FRONT (0.12.205; `contracts/device-group.md`, "Where the switch runs"): on a
//! member of a device group of several the return-home package runs only with the member's own
//! application in front, read before every run of it (`return_home_kept_back`): a ladder that
//! waited for its key gets it with another member's application there, whose pages the package may
//! know, and a person may have opened one during a hold. Otherwise the rung is skipped and the
//! application restart, which switches, recovers it. Where the device does not say, the application
//! is in front if the ladder saw it there under the lease it holds, and is not otherwise.
//!
//! One ladder per instance per cool-down window: a trigger while a ladder holds or waits for
//! the instance (read from the scheduler) is suppressed or queued behind it (B3); one inside the
//! window (opened when a ladder got the key, or at every matched trigger, B4) is suppressed
//! unless its item ignores the cool-down. Every fact is a `runtime.lifecycle_observed` linked
//! to the instance and the trigger's correlation id, under the ladder's own request and
//! causation ids; the `return_home` run carries that causation id, the startup package runs the
//! one of their scheduling event.
//!
//! Workflow #386 SR-4a3 (`contracts/scheduling-blackout.md`, "Complete silence"): a blackout is
//! complete silence for the ladder, whatever its trigger stage. A ladder whose instance a
//! blackout covers is dropped at its admission, never queued: one `recovery_ladder_suppressed`
//! `blackout` (Info, `until_unix_ms` the blackout's end; rule A7); so is a claim that waits for
//! the key when the blackout starts (the lease sweep) or is granted inside it (its climb's
//! start). A climbing ladder starts no rung, and no busy or screen hold reruns its return-home
//! rung, whose own time limit plus `scheduling.blackout.quiet_margin_ms` reaches the next
//! blackout: it ends with the same suppression and releases its key. Nothing is raised again
//! after the blackout, and direction ① counts no record made inside one. A person's self-check
//! still runs; a ladder its failure would raise is dropped.

use super::contained_task::{
    BusyEnd, ConfiguredReturnHome, FailedTaskTerminal, PackageIdentity, RunEntry,
};
use super::emulator_autostart::RungGate;
use super::entry_blocks::EntryClimb;
use super::failure_scope::{GlobalFamily, global_family};
use super::host_claims::{HostClaimWork, HostKey};
use super::lease::{ClaimGrantSlot, HostClaim, HostClaimAdmission};
use super::resource_fence::manual_claim;
use super::runtime_config::ladder_profile;
use super::startup_package::{HostPackageRun, PendingStartupPackage};
use super::switch::OwnFront;
use super::*;
use crate::codes::ApplicationUpdateCode;
use crate::codes::EntryRecoveryEnd;
use crate::codes::HostCode;
use crate::codes::HostLocation;
use crate::codes::MaintenanceCode;
use crate::codes::PersonRequiredCode;
use crate::error::spelled;
use crate::failure_identity::identifier_text;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, CodeStr, Outcome};
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, ContainedTaskRecoveryBinding,
    EmulatorInstanceAction, HolderId, InstanceStuckRecovery, IssuedCausationId,
    IssuedCorrelationId, IssuedRequestId, LeasePriority, RecoveryDrillMode, RecoveryLadderDrill,
    RecoveryLadderOutcome, RecoveryLadderSuppression, RecoveryLadderTrigger, RecoveryRung,
    RecoveryRungOutcome, RecoveryRungPlan, RecoveryRungSkipReason, RecoveryRungState,
    RecoveryTriggerMatch, RecoveryTriggerStage, RecoveryTriggerStart, SchedulingResumeSelfCheck,
};
use actingcommand_device::DeviceResourceQuiescence;
// #411 A35 (A35-S2): the Runtime's one frame-change measure (#411 B12), through the kernel.
use actingcommand_execution_kernel::{ColorDigest, frame_change_milli};
use actingcommand_runtime_config::{
    AlreadyRunning, ConfigCode, CooldownOpensOn, DeviceBounds, DirectRuns, EntryUnavailable,
    LadderConfig, LadderProfile, LadderRules, MatchedBy, OnExhausted, PreparationSuperseded,
    RungConfig, TriggerItem, TriggerVerdict, ladder_class_of,
};

const LADDER_OPERATION: HostLocation = HostLocation::RunRecoveryLadder;
/// The application stop's own bound (one ADB application command: the bound endpoint's
/// `ensure_device` and `am force-stop`), the device fact rung 2's entry hold must cover.
const APPLICATION_STOP_BOUND: Duration = Duration::from_secs(60);

/// Workflow #387 D1c (M387 §4.2; D1b deviation 14): the device layer's own bounds of the steps a
/// ladder's rungs take, which the `recovery_ladder` check reads: a rung configured shorter than
/// the device would time out every time. An emulator Stop is the control dispatch, the stopped
/// state's wait, the last `info` poll and the last process listing; a Start is the control
/// dispatch, the running state's wait and the last `info` poll.
pub fn recovery_ladder_device_bounds() -> DeviceBounds {
    let ms = |bound: Duration| u64::try_from(bound.as_millis()).unwrap_or(u64::MAX);
    DeviceBounds {
        application_stop_ms: ms(APPLICATION_STOP_BOUND),
        emulator_stop_ms: ms(actingcommand_device::MUMU_MANAGER_CONTROL_TIMEOUT
            + actingcommand_device::MUMU_MANAGER_STATE_WAIT_STOP
            + actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT
            + actingcommand_device::MUMU_MANAGER_PROCESS_LIST_TIMEOUT),
        emulator_start_ms: ms(actingcommand_device::MUMU_MANAGER_CONTROL_TIMEOUT
            + actingcommand_device::MUMU_MANAGER_STATE_WAIT_START
            + actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT),
    }
}

/// M387 §2.2b (Alice 10-10, §12 question 4): the rules of the ladder that stay in code, whatever
/// its configuration says. `ladder_invariants` names the first one, in this order, that stops a
/// ladder; A8 is `ladder_exhausted_severity`. A9 (Alice 10-13, board #387 ruling of 09:3x JST)
/// came with Workflow #398 RD-2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LadderInvariant {
    /// A1: only a physical instance has an application or an emulator to restart.
    NotPhysical,
    /// A2: the ladder's own preparation never starts a ladder (no unbounded loop).
    RecoveryPreparation,
    /// A3: the Runtime is shutting down.
    Shutdown,
    /// A4: the ladder no longer holds its instance's key.
    KeyLost,
    /// A3: the host's admission is stopping. Workflow #434 LAB-6S4a (0.12.63): with the install
    /// drain gone, only a shutdown accepted after the holding check read the shutdown request.
    Drain,
    /// A6: a scheduling pause holds the instance (a person's input comes first).
    Paused,
    /// A5: business capacity refuses new work (the ledger could not record it).
    CapacityRefused,
    /// A7: a blackout window keeps the instance silent (Workflow #386 SR-4a3): set at every
    /// admission and at a climb's start when a blackout covers the instance, which records the
    /// `blackout` suppression (register S3) until its end. A climbing ladder checks each rung
    /// against the blackouts before it starts (`ladder_rung_quiet`).
    Blackout,
    /// A9: the instance's handset left `device`: there is no device to act on (as A1 and A4),
    /// so the climb is interrupted and ends at warning (model-398 v1.1 §4.5).
    DeviceLinkLost,
}

impl LadderInvariant {
    /// The reason a holding check ends a climb with (§4.4); a refused admission is
    /// `recovery_admission_denied`.
    fn interruption(self) -> &'static str {
        match self {
            Self::Shutdown => HostCode::RecoveryLadderShutdownRequested.as_str(),
            Self::KeyLost => HostCode::RecoveryLadderKeyLost.as_str(),
            Self::Drain => HostCode::RecoveryLadderDrainRequested.as_str(),
            Self::DeviceLinkLost => HostCode::DeviceLinkLost.as_str(),
            Self::NotPhysical
            | Self::RecoveryPreparation
            | Self::Paused
            | Self::CapacityRefused
            | Self::Blackout => HostCode::RecoveryAdmissionDenied.as_str(),
        }
    }
}

/// What the rules of §2.2b read. A site sets what it knows; the rest stays passing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LadderFacts {
    pub(super) physical: bool,
    pub(super) recovery_preparation: bool,
    pub(super) shutdown: bool,
    pub(super) holds_key: bool,
    pub(super) draining: bool,
    pub(super) paused: bool,
    pub(super) capacity: bool,
    pub(super) blackout: bool,
    /// A9: whether the instance's device link is `device` (an emulator's always is).
    pub(super) device_linked: bool,
}

impl LadderFacts {
    /// Facts under which no rule stops a ladder.
    pub(super) const PASSING: Self = Self {
        physical: true,
        recovery_preparation: false,
        shutdown: false,
        holds_key: true,
        draining: false,
        paused: false,
        capacity: true,
        blackout: false,
        device_linked: true,
    };
}

/// §2.2b A1–A7 and A9: the first rule, in `LadderInvariant` order, that stops a ladder under
/// `facts`.
/// It reads no configuration: no `recovery_ladder` value changes it.
pub(super) const fn ladder_invariants(facts: &LadderFacts) -> Option<LadderInvariant> {
    if !facts.physical {
        Some(LadderInvariant::NotPhysical)
    } else if facts.recovery_preparation {
        Some(LadderInvariant::RecoveryPreparation)
    } else if facts.shutdown {
        Some(LadderInvariant::Shutdown)
    } else if !facts.holds_key {
        Some(LadderInvariant::KeyLost)
    } else if facts.draining {
        Some(LadderInvariant::Drain)
    } else if facts.paused {
        Some(LadderInvariant::Paused)
    } else if !facts.capacity {
        Some(LadderInvariant::CapacityRefused)
    } else if facts.blackout {
        Some(LadderInvariant::Blackout)
    } else if !facts.device_linked {
        Some(LadderInvariant::DeviceLinkLost)
    } else {
        None
    }
}

/// §2.2b A8: an exhausted climb's severity is its outcome's category (#378): `warning` when a
/// holding interruption ended it, `error` when its rungs failed on their own.
pub(super) const fn ladder_exhausted_severity(interrupted: bool) -> EventSeverity {
    if interrupted {
        EventSeverity::Warning
    } else {
        EventSeverity::Error
    }
}

/// M387 §2.2a: what each of the five rules decides, one function per rule; the ladder's code
/// paths read them, so each rule's two values lead to its two behaviours (D1-L8).
///
/// B1: manual work is left alone while `direct_runs` is `exempt`: a direct run's terminal, and
/// for direction ① every record committed while manual work holds the instance's key (the set a
/// resource fence treats as manual, `manual_claim`; Workflow #387 D1c-H).
pub(super) fn direct_run_exempt(rules: &LadderRules, direct: bool) -> bool {
    direct && rules.direct_runs == DirectRuns::Exempt
}

/// B2: a preparation ladder is suppressed when a later preparation superseded its own and
/// `preparation_superseded` is `suppress`.
pub(super) fn preparation_superseded_suppresses(rules: &LadderRules, superseded: bool) -> bool {
    superseded && rules.preparation_superseded == PreparationSuperseded::Suppress
}

/// What the admission of a ladder decides (§4.5, B3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Admission {
    /// Admitted; `behind_ladder` when another ladder holds or waits for the instance and it
    /// queues behind that one.
    Admitted {
        behind_ladder: bool,
    },
    Suppressed(RecoveryLadderSuppression),
}

/// B3 and the cool-down at admission: a ladder holds or waits for the instance (suppressed, or
/// queued behind it under `already_running = queue`), or the window it respects is open.
pub(super) fn admission(rules: &LadderRules, ladder_active: bool, cooling_down: bool) -> Admission {
    if ladder_active {
        match rules.already_running {
            AlreadyRunning::Suppress => {
                Admission::Suppressed(RecoveryLadderSuppression::AlreadyRunning)
            }
            AlreadyRunning::Queue => Admission::Admitted {
                behind_ladder: true,
            },
        }
    } else if cooling_down {
        Admission::Suppressed(RecoveryLadderSuppression::Cooldown)
    } else {
        Admission::Admitted {
            behind_ladder: false,
        }
    }
}

/// B4: whether the cool-down window opens at this moment: when a trigger item matched
/// (`on_trigger`) under `triggered`, or when a ladder got the key under `admitted`.
pub(super) fn opens_cooldown_window(rules: &LadderRules, on_trigger: bool) -> bool {
    match rules.cooldown_opens_on {
        CooldownOpensOn::Admitted => !on_trigger,
        CooldownOpensOn::Triggered => on_trigger,
    }
}

/// B5: what an unavailable entry channel makes of a rung that has not acted yet: skipped for
/// `skip`, or failed with `refused`.
fn unavailable_entry(
    rules: &LadderRules,
    skip: RecoveryRungSkipReason,
    refused: &'static str,
) -> RungAttempt {
    match rules.entry_unavailable {
        EntryUnavailable::Skip => RungAttempt::Skipped { reason: skip },
        EntryUnavailable::Fail => RungAttempt::Failed {
            run_id: None,
            reason: refused,
        },
    }
}

/// One admitted ladder: its trigger, the facts' links, its claim and the configuration it was
/// admitted with.
#[derive(Clone)]
pub(super) struct PendingRecoveryLadder {
    instance_id: InstanceId,
    instance_alias: String,
    trigger: RecoveryLadderTrigger,
    recovery: Option<ContainedTaskRecoveryBinding>,
    /// Workflow #336 L2d: when `recovery` is the registry's return-home package (the run bound
    /// none; Workflow #373 NAV-3a), the failed package it must match and its package id.
    recovery_configured: Option<ConfiguredReturnHome>,
    /// Instance, trigger correlation id, the ladder's request id and causation id.
    links: EventLinksDraft,
    /// The ladder's request id: task timing admission id of its rung runs, and its claim's.
    request_id: RequestId,
    correlation_id: IssuedCorrelationId,
    causation_id: IssuedCausationId,
    cooldown_ms: u64,
    /// Workflow #369 H-1: the ladder claim's own synthetic request (`AcquireLease` of the
    /// ladder's holder), whose links carry the claim's records; its key keeps it.
    claim: RuntimeRequest,
    holder_id: HolderId,
    /// Workflow #387 D1c (§4.7): the `recovery_ladder` section the ladder was admitted with.
    config: Arc<LadderConfig>,
    /// Workflow #398 RD-4 (model-398 §6.2): the profile of `config` the instance climbs by,
    /// taken at admission with the section; `None` for the section's `rungs`.
    profile: Option<LadderProfile>,
    /// The position in the rungs it climbs, from 1, its trigger starts the climb at (§4.1);
    /// `rules.start_beyond_profile` says what one beyond them does (model-398 §6.6).
    start_rung: usize,
    /// Whether the cool-down window holds this ladder (§4.6).
    respect_cooldown: bool,
    /// B3 `queue`: admitted behind a ladder that holds or waits for the instance; judged
    /// against the cool-down again when it gets the key.
    behind_ladder: bool,
    /// Workflow #390 DRILL-1: a person's drill, and what it may do; `None` for a ladder a
    /// trigger started. A drill's own records are tagged `drill`.
    drill: Option<RecoveryDrillMode>,
    /// Workflow #490 ENTRY-A fix round 1: its trigger is a scheduled run's failed lease end, whose
    /// settlement takes a recovery held back for it (a direct run's, and every other trigger's,
    /// is no such run).
    scheduled_run: bool,
    /// Workflow #490 ENTRY-A fix round 4 (ruling 4): a ladder of its instance's stretch of entry
    /// blocks ran the rung that restarts the emulator already, so this climb skips that rung
    /// (`recovery_rung_skipped_emulator_restarted_in_stretch`).
    skip_emulator: bool,
}

impl PendingRecoveryLadder {
    /// Workflow #390 DRILL-1: a plan drill never acts on the device and changes nothing the
    /// ladder keeps (the cool-down window, a resource fence's stage).
    fn plan_drill(&self) -> bool {
        self.drill == Some(RecoveryDrillMode::Plan)
    }

    pub(super) const fn claim(&self) -> &RuntimeRequest {
        &self.claim
    }

    /// Workflow #490 ENTRY-A: the failed scheduled run a task-stage trigger names, whose
    /// settlement is still to come when the ladder is held back; fix round 1: `None` for a direct
    /// run's trigger too (it settles nothing that could take the recovery), and for any other
    /// trigger (a preparation's, a burst's, a fence's, a drill's).
    pub(super) fn task_run(&self) -> Option<RunId> {
        self.trigger
            .run_id
            .filter(|_| self.scheduled_run && self.trigger.stage == RecoveryTriggerStage::Task)
    }

    /// Workflow #490 ENTRY-A fix round 1: the instance it recovers.
    pub(super) const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    /// Workflow #490 ENTRY-A fix round 1: its trigger's correlation, which a ladder admitted again
    /// from a hold keeps: how an entry block knows its own recoveries.
    pub(super) const fn correlation(&self) -> CorrelationId {
        *self.correlation_id.transport()
    }

    /// Workflow #490 ENTRY-A fix round 1: the trigger item it was admitted under, if any
    /// (`instance_entry_blocked_recovery_failed`'s `trigger_rule`).
    pub(super) fn rule(&self) -> Option<&str> {
        self.trigger.rule.as_deref()
    }

    /// Workflow #490 ENTRY-A fix round 1: whether the cool-down window holds it back (§4.6).
    pub(super) const fn respects_cooldown(&self) -> bool {
        self.respect_cooldown
    }

    /// Workflow #490 ENTRY-A fix round 1: whether it is a person's drill, which no entry block
    /// takes as its recovery.
    pub(super) const fn is_drill(&self) -> bool {
        self.drill.is_some()
    }

    /// Workflow #490 ENTRY-A fix round 2 (ruling 2; `contracts/policy-suspension.md`, "Where a
    /// block's recovery starts"): the climb starts at the first rung, in the rungs it climbs (its
    /// profile's, else the section's), whose kind restarts the application
    /// (`application_restart`, or `emulator_restart`, which restarts it with the emulator), the
    /// rungs before it skipped `before_start_rung`; a later start its trigger item names is kept.
    /// Told by each rung's kind (`RungConfig::action`), never by a name or a position. Rungs that
    /// hold no such kind leave the start as configured.
    pub(super) fn start_at_application_restart(&mut self) {
        let configured = self
            .profile
            .as_ref()
            .map_or(&self.config.rungs, |profile| &profile.rungs);
        if let Some(index) = configured
            .iter()
            .position(|rung| restarts_application(rung.action()))
        {
            self.start_rung = self.start_rung.max(index + 1);
        }
    }

    /// Workflow #490 ENTRY-A fix round 4 (ruling 4; `contracts/policy-suspension.md`, "Where a
    /// block's recovery starts and when"): the climb does not run the rung that restarts the
    /// emulator, which a ladder of its instance's stretch of entry blocks ran already; the rung's
    /// `recovery_rung_finished` records it `skipped` with the outcome
    /// `recovery_rung_skipped_emulator_restarted_in_stretch` (its plan lists it pending, as a plan
    /// drill's does), so the climb ends after the application's restart.
    pub(super) fn skip_emulator_restart(&mut self) {
        self.skip_emulator = true;
    }

    pub(super) const fn holder_id(&self) -> HolderId {
        self.holder_id
    }

    pub(super) const fn links(&self) -> &EventLinksDraft {
        &self.links
    }

    /// The TTL its claim and each continuation is granted with (§4.3 `hold.claim_ttl_ms`).
    pub(super) fn claim_ttl_ms(&self) -> u64 {
        self.config.hold.claim_ttl_ms
    }

    /// Whether a lease end hands its key to the ladder at once. A ladder that waits for
    /// performance release (§3.7), or one queued behind another ladder (B3), waits in the
    /// instance's queue instead.
    pub(super) fn hands_off(&self) -> bool {
        self.trigger.start == RecoveryTriggerStart::Immediately && !self.behind_ladder
    }

    /// Whether its claim waits until performance control releases the instance (§3.7).
    pub(super) fn awaits_performance_release(&self) -> bool {
        self.trigger.start == RecoveryTriggerStart::AfterPerformanceRelease
    }
}

/// An admitted ladder, or why its admission was suppressed with the `until_unix_ms` its
/// `recovery_ladder_suppressed` record names.
type LadderAdmission = Result<PendingRecoveryLadder, (RecoveryLadderSuppression, u64)>;

/// A task-stage trigger's match on one instance: the instance's `stuck_recovery` settings, the
/// trigger item and how it matched.
type TaskTriggerMatch<'a> = (InstanceStuckRecovery, &'a TriggerItem, RecoveryTriggerMatch);

/// Per instance: where the cool-down window ends, and the identity of the latest preparation
/// attempt (`PreparationSuperseded`). Whether a ladder holds or waits is the scheduler's
/// (Workflow #369 §3.5).
#[derive(Default)]
pub(super) struct RecoveryLadderWindow {
    until_unix_ms: u64,
    pub(super) preparation: Option<TerminalEvent>,
}

/// Workflow #369 H-1 (review M-1): what only a run that may start a ladder notes on its run's
/// control: a policy run, and (Workflow #387 D1c, B1) a direct run, whose failed end starts one
/// only under `rules.direct_runs = trigger`.
pub(super) struct LadderSource {
    pub(super) correlation_id: IssuedCorrelationId,
    pub(super) recovery: Option<ContainedTaskRecoveryBinding>,
    pub(super) direct: bool,
}

/// Workflow #369 H-1: the trigger a run's failed lease end passes on: the run's committed
/// `task.failed`, its correlation, its bound recovery package, its package's identity and
/// whether it was a direct run.
pub(super) struct LadderTrigger {
    terminal: FailedTaskTerminal,
    correlation_id: IssuedCorrelationId,
    recovery: Option<ContainedTaskRecoveryBinding>,
    package: Option<PackageIdentity>,
    direct: bool,
    /// Workflow #490 ENTRY-A fix round 3 (ruling 6): what the run's own entry facts said, as its
    /// control noted them in memory when they were recorded.
    entry: RunEntry,
}

impl LadderTrigger {
    pub(super) fn new(
        terminal: FailedTaskTerminal,
        source: &LadderSource,
        package: Option<PackageIdentity>,
        entry: RunEntry,
    ) -> Self {
        Self {
            terminal,
            correlation_id: source.correlation_id,
            recovery: source.recovery.clone(),
            package,
            direct: source.direct,
            entry,
        }
    }
}

/// Workflow #369 H-3: the ladder's continuation, queued before a rung run so that the run's
/// release hands the key back to the ladder.
pub(super) struct LadderContinuation {
    request_id: RequestId,
    grant: Arc<ClaimGrantSlot>,
}

/// Workflow #369-2: what the application restart rung does after its entry checks.
enum RestartEntry {
    /// A known unavailable entry channel or ADB, the game untouched: skipped, or failed with
    /// `refused` under `rules.entry_unavailable = fail` (B5).
    Unavailable {
        skip: RecoveryRungSkipReason,
        refused: &'static str,
    },
    /// The entry's ADB probe left its cleanup unconfirmed and fenced the instance (Workflow
    /// #387 D1c-G): the rung fails with `fence`, the fence's code, without touching the game.
    Fenced { fence: &'static str },
    /// The emulator under the configured number was not the one this rung may probe.
    NameRefused(&'static str),
    /// Stop the assigned application, then run the startup package.
    Stop,
    /// The startup package cannot be admitted, its prerequisite chain is refused, or it is
    /// incompatible with a startup run: run it without the stop, so its refusal is recorded as
    /// before.
    RunOnly,
}

enum RungAttempt {
    Recovered {
        run_id: RunId,
    },
    EnvironmentReady {
        event: TerminalEvent,
    },
    Skipped {
        reason: RecoveryRungSkipReason,
    },
    Failed {
        run_id: Option<RunId>,
        reason: &'static str,
    },
    /// #411 B37 (A35-S1, design §2.2): the rung's package run completed on a mapping its
    /// package marks `busy`; it did not recover the instance.
    Busy {
        run_id: RunId,
        busy: BusyEnd,
    },
    /// The rung did nothing and is recorded skipped with this outcome, without a skip reason word.
    /// #503 MEM-3 (register §1.573, ruling 5): the start gate held the emulator rung's Start,
    /// asked before its Stop on an instance its wake could not bring back
    /// (`recovery_rung_skipped_start_held`, caused by what held it). Workflow #437 LADDER-FRONT: the
    /// application of a member of a device group of several is not in front before its return-home
    /// package (`recovery_rung_skipped_not_in_front`, caused by `application_foreground_unknown` where
    /// the device did not say what is).
    SkippedBy {
        outcome: Outcome,
    },
    /// #503 MEM-3 (rulings 3 and 4): the start gate held the emulator rung's Start after its Stop,
    /// and the stopped instance was handed to the idle planner: the rung is recorded failed with
    /// `recovery_ladder_interrupted` caused by `outcome`, and the climb ends there as an interrupted
    /// climb.
    GateHeld {
        outcome: Outcome,
    },
}

/// #411 B37 (A35-S1; coordinator decision Q2): the distinct rungs a climb executed, its
/// `rungs_tried`. A rung skipped at its entry is not executed, and a return-home run after a
/// busy hold counts once with the return-home rung.
#[derive(Default)]
struct RungsTried(Vec<RecoveryRung>);

impl RungsTried {
    fn note(&mut self, rung: RecoveryRung) {
        if !self.0.contains(&rung) {
            self.0.push(rung);
        }
    }

    fn count(&self) -> u8 {
        u8::try_from(self.0.len()).unwrap_or(u8::MAX)
    }
}

/// #411 B37 (A35-S1, design §4.3): one climb's busy hold.
struct BusyHold {
    /// The deadline of the return-home rung a hold runs again: the climb's own rung, while the
    /// climb has a return-home package it can run; `None` otherwise (a busy end then goes on to
    /// the next rung, as under `on_exhausted = escalate`).
    return_home_deadline_ms: Option<u64>,
    /// When the climb's first busy end came, on the Runtime clock (monotonic milliseconds).
    since_ms: Option<u64>,
}

/// #411 B37 (A35-S1): what the climb does after a rung run that ended busy.
enum BusyStep {
    /// The hold ended and the return-home rung ran again, with this attempt; `failure` is the
    /// busy rung's recorded outcome.
    Rerun {
        failure: Outcome,
        attempt: RungAttempt,
    },
    /// The climb goes on to its next rung.
    Escalate { failure: Outcome },
    /// The climb ended (stopped at the limit, or interrupted during the hold), its records
    /// written.
    Ended,
}

/// #411 A35 (A35-S2, design §4.3): one climb's screen hold.
struct ScreenHold {
    /// When the climb's first "changing" verdict came, on the Runtime clock (monotonic
    /// milliseconds).
    since_ms: Option<u64>,
}

/// #411 A35 (A35-S2): what the climb does after a return-home failure, by the settle gate.
enum ScreenStep {
    /// The gate does not apply, or its first probe found the screen settled or could not be
    /// made: the failure is recorded and the climb goes on, as before the gate. `interruption`
    /// is a holding interruption (or a refused renewal) met before the probe, which ends the
    /// climb at its next holding check.
    AsToday { interruption: Option<&'static str> },
    /// The screen settled after a hold and the return-home rung ran again, with this attempt;
    /// `failure` is the last recorded `recovery_rung_screen_changing`.
    Rerun {
        failure: Outcome,
        attempt: RungAttempt,
    },
    /// The climb goes on to its next rung after a hold: its limit under `on_exhausted =
    /// escalate`, or a later probe that could not be made.
    Escalate { failure: Outcome },
    /// The climb ended (stopped at the limit, or interrupted), its records written.
    Ended,
}

/// #411 A35 (A35-S2, design §4.3 "the probe"): what one probe of the screen found.
enum ScreenProbe {
    /// Every two consecutive frames changed by at most `busy.screen.change_max_milli`.
    Settled,
    /// Two consecutive frames changed by more: `count` frames probed, `score_milli` the largest
    /// change between two consecutive ones, `frame` the last one (#411 A56).
    Changing {
        count: usize,
        score_milli: u32,
        frame: Box<ProbeFrame>,
    },
    /// The probe's capture failed or was refused (the capture path recorded why), or its frames
    /// could not be compared (recorded by the probe).
    Unavailable,
    /// The key's renewal before the probe was refused (`lease_expired`, `lease_missing`): no
    /// probe was made, and the refusal ends the climb.
    Refused { interruption: &'static str },
}

/// #411 A56 (P10): the last frame of a changing probe, which a recheck compares with the
/// return-home package's entry pages: its observation (its artifact and capture backend) and
/// the links its records carry. Workflow #522: and the geometry its producer recorded with it,
/// by which a calibrated instance's stored factor is found.
struct ProbeFrame {
    observation: ReadonlyObservation,
    links: EventLinksDraft,
    producer_geometry: actingcommand_contract::CaptureGeometryObservation,
}

/// Rung 3's bounds from the ladder's configuration (§4.2).
struct EmulatorRestartBounds<'a> {
    stop_bound_ms: u64,
    start_bound_ms: u64,
    readiness_window_ms: u64,
    readiness_backoff_ms: &'a [u64],
    readiness_poll_ms: u64,
}

/// Workflow #387 D1c (M387 §3.4): direction ①'s per-instance windows, memory only and untagged
/// (a restart starts every window empty, LEDG:932). A leaf lock: the append path takes it while
/// it holds `fact_write_gate` and takes nothing under it; the lease sweep admits what it
/// registered. Workflow #387 D1c-H (Alice 10-14): a window holds failures, not records; one
/// failure counts once, however many matching records it commits. The scheduler reports each
/// change of an instance key's holder under its own lock (scheduler → this leaf), so the write
/// path takes no lock but this one.
#[derive(Default)]
pub(super) struct StabilityCounter {
    /// The section in effect, refreshed whenever the configuration changes.
    config: Option<Arc<LadderConfig>>,
    /// The instances a ladder climbs on: their records are its own work.
    climbing: BTreeSet<InstanceId>,
    /// Per instance, the kind of claim the scheduler last reported holding its key (B1).
    key_holders: BTreeMap<InstanceId, ClaimKind>,
    /// Per instance and trigger item, when each counted failure counted, in time order, oldest
    /// first (#411 A24: not in the order their records were committed).
    windows: BTreeMap<InstanceId, BTreeMap<String, VecDeque<u64>>>,
    /// Per instance, the failures of recent records and the failures counted (D1c-H).
    failures: BTreeMap<InstanceId, InstanceFailures>,
    /// Bursts registered and not admitted yet, oldest first.
    bursts: Vec<StabilityBurst>,
    /// Codes met that the catalog does not list, not recorded yet.
    unclassified: Vec<String>,
    /// Workflow #386 SR-4a3: per instance, the blackout (`[start, end)`) the lease sweep last
    /// found covering it: a record made inside it counts for nothing (complete silence).
    silenced: BTreeMap<InstanceId, (u64, u64)>,
    /// Workflow #513 hot slice 4 fix rounds 1 and 2: the instances a changed file gave other backends,
    /// which have not opened since ([`HostShared::await_first_backend_open`]). Kept here, where the
    /// append path reads it under this lock alone: no failure of theirs enters a window.
    unopened: BTreeSet<InstanceId>,
}

/// Workflow #387 D1c-H: the failure a counted record belongs to, from the links the record
/// already carries, in this order: the run it belongs to; else the request it answers; else
/// the record its failure entered from (a `runtime.failed` record's `entered_event_id`), as
/// the failure that record belongs to; else the record itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum FailureIdentity {
    Run(RunId),
    Request(RequestId),
    Record(EventId),
}

/// Workflow #387 D1c-H: one instance's memory of failures. `records` names the failure each
/// recent record belongs to, so that a record entering from it joins that failure; `counted`
/// holds the failures that counted, each with when it counted. Both forget what is older than
/// the longest window.
#[derive(Default)]
struct InstanceFailures {
    records: BTreeMap<EventId, (u64, FailureIdentity)>,
    counted: BTreeMap<FailureIdentity, u64>,
}

impl InstanceFailures {
    fn forget_older_than(&mut self, at_unix_ms: u64, horizon_ms: u64) {
        self.records
            .retain(|_, (seen, _)| at_unix_ms.saturating_sub(*seen) <= horizon_ms);
        self.counted
            .retain(|_, counted| at_unix_ms.saturating_sub(*counted) <= horizon_ms);
    }

    /// The failure `record` belongs to; the record is remembered as part of it.
    fn identify(&mut self, record: &CountedRecord<'_>) -> FailureIdentity {
        let failure = match (record.run_id, record.request_id, record.entered_event_id) {
            (Some(run_id), _, _) => FailureIdentity::Run(run_id),
            (None, Some(request_id), _) => FailureIdentity::Request(request_id),
            (None, None, Some(entered)) => self
                .records
                .get(&entered)
                .map_or(FailureIdentity::Record(entered), |(_, failure)| *failure),
            (None, None, None) => FailureIdentity::Record(record.event_id),
        };
        self.records
            .insert(record.event_id, (record.at_unix_ms, failure));
        failure
    }
}

/// One burst direction ① registered (§3.4): its trigger item in the configuration it matched
/// by, the window's first and last failure and the last record's code.
pub(super) struct StabilityBurst {
    instance_id: InstanceId,
    config: Arc<LadderConfig>,
    item: usize,
    count: u32,
    window_ms: u64,
    first_unix_ms: u64,
    last_unix_ms: u64,
    failure_code: CodeStr,
}

/// What direction ① reads of one committed record: its instance, its own event id, its run and
/// request links, the record its failure entered from, when, how severe, and its code.
pub(super) struct CountedRecord<'a> {
    pub(super) instance_id: InstanceId,
    pub(super) event_id: EventId,
    pub(super) run_id: Option<RunId>,
    pub(super) request_id: Option<RequestId>,
    pub(super) entered_event_id: Option<EventId>,
    pub(super) at_unix_ms: u64,
    pub(super) severity: EventSeverity,
    pub(super) spelling: &'a str,
}

impl StabilityCounter {
    pub(super) fn configure(&mut self, config: Arc<LadderConfig>) {
        self.config = Some(config);
    }

    /// Workflow #513 B1-3a: everything of `instance_id`, an instance removed while the Runtime
    /// runs, as a start (with empty windows) holds nothing of it: its climb, its key's holder, its
    /// windows and failures, its bursts not admitted yet and its blackout.
    pub(super) fn forget_instance(&mut self, instance_id: InstanceId) {
        self.climbing.remove(&instance_id);
        self.key_holders.remove(&instance_id);
        self.windows.remove(&instance_id);
        self.failures.remove(&instance_id);
        self.bursts.retain(|burst| burst.instance_id != instance_id);
        self.silenced.remove(&instance_id);
        self.unopened.remove(&instance_id);
    }

    /// Workflow #513 hot slice 4 fix round 2: a changed file gave `instance_id` other backends. What
    /// failed until now is not theirs: its windows start empty and its bursts not admitted yet are
    /// dropped (a failure that counted stays counted, as after a burst). None enters a window until
    /// [`Self::backends_opened`].
    fn await_backends(&mut self, instance_id: InstanceId) {
        self.windows.remove(&instance_id);
        self.bursts.retain(|burst| burst.instance_id != instance_id);
        self.unopened.insert(instance_id);
    }

    /// Whether `instance_id` awaits the first open of backends a changed file gave it.
    pub(super) fn awaits_backends(&self, instance_id: InstanceId) -> bool {
        self.unopened.contains(&instance_id)
    }

    /// The backends a changed file gave `instance_id`, if one did, opened: its failures count from here.
    pub(super) fn backends_opened(&mut self, instance_id: InstanceId) {
        self.unopened.remove(&instance_id);
    }

    /// A ladder starts or ends its climb on `instance_id`.
    pub(super) fn set_climbing(&mut self, instance_id: InstanceId, climbing: bool) {
        if climbing {
            self.climbing.insert(instance_id);
        } else {
            self.climbing.remove(&instance_id);
        }
    }

    /// Workflow #386 SR-4a3 (`scheduling-blackout.md`, "Complete silence"): the blackout that
    /// covers `instance_id` now, as the lease sweep reads it (`None`: none). A blackout newly
    /// learnt forgets the failures counted from its start, so a failure made inside it before the
    /// sweep saw it raises nothing after its end either.
    pub(super) fn set_silenced(&mut self, instance_id: InstanceId, blackout: Option<(u64, u64)>) {
        let Some((start, end)) = blackout else {
            self.silenced.remove(&instance_id);
            return;
        };
        if self.silenced.insert(instance_id, (start, end)) == Some((start, end)) {
            return;
        }
        if let Some(windows) = self.windows.get_mut(&instance_id) {
            for window in windows.values_mut() {
                window.retain(|counted| *counted < start);
            }
        }
    }

    /// Workflow #387 D1c-H (B1): the scheduler reports which kind of claim holds
    /// `instance_id`'s key now (`None`: the key is free).
    pub(super) fn set_key_holder(&mut self, instance_id: InstanceId, holder: Option<ClaimKind>) {
        match holder {
            Some(kind) => {
                self.key_holders.insert(instance_id, kind);
            }
            None => {
                self.key_holders.remove(&instance_id);
            }
        }
    }

    /// Counts one committed record (§3.4): a warning or worse, on an instance no ladder climbs
    /// on, not committed while manual work holds the instance's key under
    /// `rules.direct_runs = exempt` (B1, the fence's set), whose code the first
    /// stability-warnings trigger item matches. emu-watch (Alice's ruling 35, R3): nor committed
    /// while an autostart claim holds the key: a configured emulator start (the daemon start's or
    /// the emulator watch's) is bounded by the watch's own restarts per window, and its failures
    /// admit no ladder whose emulator-restart rung would start the emulator beyond that bound.
    /// Workflow #387 D1c-H: the record counts only as
    /// the first matching record of its failure (`FailureIdentity`); the `count`-th failure
    /// within the item's window registers a burst. Whether it is then admitted or suppressed,
    /// every window of the instance starts empty again, and the failures it counted stay
    /// counted, so their later records do not count again. #411 A24: a record's time is its
    /// producer's, not its commit time, so records can arrive out of time order (a run's
    /// diagnostic stream failure is stamped with the stream's start and committed at the run's
    /// end); the window keeps its failures in time order and counts those within the item's
    /// `window_ms` of its latest failure, whatever order they arrived in. Workflow #513 hot slice 4 fix
    /// round 2: a failure of an instance that awaits the first open of its changed backends enters no
    /// window, and no later record of it does.
    pub(super) fn count(&mut self, record: &CountedRecord<'_>) {
        let Some(config) = self.config.clone() else {
            return;
        };
        if !matches!(
            record.severity,
            EventSeverity::Warning | EventSeverity::Error | EventSeverity::Fatal
        ) || self.climbing.contains(&record.instance_id)
            // Workflow #386 SR-4a3: nothing made inside a blackout counts.
            || self
                .silenced
                .get(&record.instance_id)
                .is_some_and(|(start, end)| (*start..*end).contains(&record.at_unix_ms))
            || self.key_holders.get(&record.instance_id) == Some(&ClaimKind::Autostart)
            || direct_run_exempt(
                &config.rules,
                self.key_holders
                    .get(&record.instance_id)
                    .copied()
                    .is_some_and(manual_claim),
            )
        {
            return;
        }
        let horizon_ms = config
            .triggers
            .iter()
            .filter_map(|item| item.burst)
            .map(|burst| burst.window_ms)
            .max()
            .unwrap_or(0);
        let failures = self.failures.entry(record.instance_id).or_default();
        failures.forget_older_than(record.at_unix_ms, horizon_ms);
        let failure = failures.identify(record);
        if ladder_class_of(record.spelling).is_none() {
            if !self
                .unclassified
                .iter()
                .any(|spelling| spelling == record.spelling)
            {
                self.unclassified.push(record.spelling.to_owned());
            }
            return;
        }
        let TriggerVerdict::Matched { item, .. } =
            config.classify(RecoveryTriggerStage::StabilityWarnings, record.spelling)
        else {
            return;
        };
        let Some(burst) = item.burst else {
            return;
        };
        let Some(position) = config
            .triggers
            .iter()
            .position(|candidate| candidate.id == item.id)
        else {
            return;
        };
        if failures.counted.contains_key(&failure) {
            return;
        }
        failures.counted.insert(failure, record.at_unix_ms);
        if self.unopened.contains(&record.instance_id) {
            return;
        }
        let window = self
            .windows
            .entry(record.instance_id)
            .or_default()
            .entry(item.id.clone())
            .or_default();
        let place = window.partition_point(|counted| *counted <= record.at_unix_ms);
        window.insert(place, record.at_unix_ms);
        let latest_unix_ms = window.back().copied().unwrap_or(record.at_unix_ms);
        while window
            .front()
            .is_some_and(|first| latest_unix_ms.saturating_sub(*first) > burst.window_ms)
        {
            window.pop_front();
        }
        if window.len() < usize::try_from(burst.count).unwrap_or(usize::MAX) {
            return;
        }
        let first_unix_ms = window.front().copied().unwrap_or(latest_unix_ms);
        self.windows.remove(&record.instance_id);
        self.bursts.push(StabilityBurst {
            instance_id: record.instance_id,
            config: Arc::clone(&config),
            item: position,
            count: burst.count,
            window_ms: burst.window_ms,
            first_unix_ms,
            last_unix_ms: latest_unix_ms,
            failure_code: Outcome::relayed(record.spelling).code().clone(),
        });
    }

    /// The bursts and unlisted codes registered since the last call.
    pub(super) fn take(&mut self) -> (Vec<StabilityBurst>, Vec<String>) {
        (
            std::mem::take(&mut self.bursts),
            std::mem::take(&mut self.unclassified),
        )
    }

    /// FG-LOST fix round 1 (the review's S3), tests: when each failure `instance_id`'s window of
    /// the trigger item `item` holds counted, oldest first, and how many bursts of that item and
    /// instance are registered and not admitted yet. A burst empties every window of its
    /// instance, so a window that still holds its failures registered none from them.
    #[cfg(test)]
    pub(super) fn window_for_test(&self, instance_id: InstanceId, item: &str) -> (Vec<u64>, usize) {
        let window: Vec<u64> = self
            .windows
            .get(&instance_id)
            .and_then(|windows| windows.get(item))
            .map(|window| window.iter().copied().collect())
            .unwrap_or_default();
        let pending = self
            .bursts
            .iter()
            .filter(|burst| {
                burst.instance_id == instance_id
                    && burst
                        .config
                        .triggers
                        .get(burst.item)
                        .is_some_and(|matched| matched.id == item)
            })
            .count();
        (window, pending)
    }
}

/// Binds the configured stuck-recovery settings to registered instances at startup; an alias
/// that is not registered fails with `stuck_recovery_instance_unknown`. An instance without
/// settings uses the configuration's.
pub(super) fn resolve_stuck_recovery(
    configured: &BTreeMap<String, InstanceStuckRecovery>,
    instances: &BTreeMap<InstanceId, RegisteredInstance>,
) -> RuntimeHostResult<BTreeMap<InstanceId, InstanceStuckRecovery>> {
    configured
        .iter()
        .map(|(alias, settings)| {
            instances
                .values()
                .find(|instance| instance.instance_alias == *alias)
                .map(|instance| (instance.instance_id(), *settings))
                .ok_or_else(|| {
                    RuntimeHostError::fatal(
                        HostCode::StuckRecoveryInstanceUnknown,
                        HostLocation::StartRuntimeHost,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                    .with_native_detail(format!("instance_alias={alias}"))
                })
        })
        .collect()
}

/// Folds a staging failure (always fatal: a lock, an identifier or the ledger) into the
/// run's own result.
pub(super) fn with_recovery_ladder_staging<T>(
    executed: Result<T, RequestFailure>,
    staged: RuntimeHostResult<()>,
) -> Result<T, RequestFailure> {
    match (executed, staged) {
        (executed, Ok(())) => executed,
        (Ok(_), Err(error)) => Err(RequestFailure::poison_without_terminal(error)),
        (Err(failure), Err(error)) => Err(failure.replace_with_poison(error)),
    }
}

fn ladder_invariant(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::fatal(code, LADDER_OPERATION, RuntimeErrorCode::RuntimeHalted)
}

/// Workflow #386 SR-4a3: the deadline the return-home rung runs its package with
/// (`recovery_return_home`): the configured deadline for the configured return-home package,
/// the default response deadline for a bound one.
fn return_home_limit_ms(
    pending: &PendingRecoveryLadder,
    configured_package_deadline_ms: u64,
) -> u64 {
    if pending.recovery_configured.is_some() {
        configured_package_deadline_ms
    } else {
        ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS
    }
}

/// How a trigger item matched, as the ladder records it (§6.1).
const fn trigger_match(by: MatchedBy) -> RecoveryTriggerMatch {
    match by {
        MatchedBy::Code => RecoveryTriggerMatch::Code,
        MatchedBy::Class(ladder_class) => RecoveryTriggerMatch::Class { ladder_class },
    }
}

impl HostShared {
    /// §3.1: the trigger item the code `failure_code` matches at `stage` in `config`, with how
    /// it matched; `None` when the exclusion list names the code or no item matches it. A code
    /// the catalog does not list is read as class `none` and recorded once.
    fn match_trigger<'a>(
        &self,
        config: &'a LadderConfig,
        stage: RecoveryTriggerStage,
        failure_code: &CodeStr,
    ) -> RuntimeHostResult<Option<(&'a TriggerItem, RecoveryTriggerMatch)>> {
        if ladder_class_of(failure_code.as_str()).is_none() {
            self.note_unclassified_code(failure_code.as_str())?;
        }
        Ok(match config.classify(stage, failure_code.as_str()) {
            TriggerVerdict::Matched { item, by } => Some((item, trigger_match(by))),
            TriggerVerdict::Excluded | TriggerVerdict::Unmatched => None,
        })
    }

    /// `recovery_ladder_code_unclassified` (warning), once per process and code (§3.1): the
    /// ladder met a code the embedded catalog does not list and read it as class `none`.
    pub(super) fn note_unclassified_code(&self, spelling: &str) -> RuntimeHostResult<()> {
        if !lock(
            &self.unclassified_codes,
            HostLocation::RecoveryUnclassifiedNote,
        )?
        .insert(spelling.to_owned())
        {
            return Ok(());
        }
        self.append_event_raw(
            // The envelope derives the record's severity from the outcome's category.
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            self.events.system_links()?,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                Outcome::new(ConfigCode::RecoveryLadderCodeUnclassified)
                    .raw_code(spelling.to_owned())
                    .operation(HostLocation::RecoveryUnclassifiedNote),
                DiagnosticDetailDraft::new(
                    "recovery_ladder",
                    HostLocation::RecoveryUnclassifiedNote,
                    "runtime_host",
                    HostLocation::RecoveryUnclassifiedNote.as_str(),
                ),
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }

    /// Workflow #369-1: whether a failed preparation is one a recovery readiness wait retries:
    /// Workflow #387 D1c, the configured trigger items name its code `spelling` for a connection
    /// preparation (the rule the preparation code table held before).
    pub(super) fn preparation_retryable(&self, spelling: Option<&str>) -> RuntimeHostResult<bool> {
        let Some(spelling) = spelling else {
            return Ok(false);
        };
        let config = self.ladder_config()?;
        Ok(matches!(
            config.classify(RecoveryTriggerStage::ConnectionPreparation, spelling),
            TriggerVerdict::Matched { .. }
        ))
    }

    /// The summary is appended only after original acquisition disposal and the existing
    /// session close/release path returned. Its event identity is the preparation attempt.
    /// Returns it with the ladder a failed preparation admitted, which is not queued yet: the
    /// caller queues it, or hands it the key it holds (`release_to_preparation_ladder`).
    /// `recoverable` says the attempt's resources were disposed of safely; which codes start a
    /// ladder is the configuration's (§3.5).
    pub(super) fn record_preparation_finished(
        &self,
        instance_id: InstanceId,
        links: EventLinksDraft,
        stage: RecoveryTriggerStage,
        observations: &[actingcommand_device::BackendOpenObservation],
        check: &SchedulingResumeSelfCheck,
        recoverable: bool,
    ) -> RuntimeHostResult<(TerminalEvent, Option<PendingRecoveryLadder>)> {
        let channel = |entry, passed| {
            if passed {
                return BackendObservationStatus::Passed;
            }
            observations
                .iter()
                .rev()
                .map(|value| &value.report)
                .find(|report| report.entry == entry || report.entry == BackendOpenEntry::NemuPair)
                .map_or(BackendObservationStatus::Unknown, |report| {
                    let own = if entry == BackendOpenEntry::Input {
                        report.input_check
                    } else {
                        report.capture_check
                    };
                    if [report.status, report.connection, own]
                        .contains(&BackendObservationStatus::Failed)
                    {
                        BackendObservationStatus::Failed
                    } else {
                        BackendObservationStatus::Unknown
                    }
                })
        };
        // Ledger revision 3: the preparation's failure is the record's outcome, the code the
        // self-check relays; a ladder it starts names that recorded code as its trigger.
        let preparation_failure = check.failure_code.as_deref().map(Outcome::relayed);
        let event = self.append_event_raw(
            if preparation_failure.is_some() {
                EventSeverity::Warning
            } else {
                EventSeverity::Info
            },
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            RuntimePayloadDraft::lifecycle_observed(
                self.owner_epoch,
                RuntimeLifecyclePhase::InstancePreparationFinished {
                    stage,
                    capture: channel(BackendOpenEntry::Capture, check.capture.ok),
                    input: channel(BackendOpenEntry::Input, check.touch.ok),
                    outcome: preparation_failure.clone(),
                },
                AuditInput::new(),
            ),
        )?;
        let event = terminal(&event);
        lock(
            &self.recovery_ladders,
            HostLocation::RecordPreparationAttempt,
        )?
        .entry(instance_id)
        .or_default()
        .preparation = Some(event);
        let awaits_backends = {
            let mut counter = lock(
                &self.stability_counter,
                HostLocation::RecordPreparationAttempt,
            )?;
            // Workflow #513 hot slice 4 fix round 1: the backends a changed file gave it opened.
            if check.failure_code.is_none() && check.capture.ok && check.touch.ok {
                counter.backends_opened(instance_id);
            }
            counter.awaits_backends(instance_id)
        };
        // Workflow #369-3 (coordinator ruling P1): the direct-run exemption covers task runs
        // only, which make no preparation of their own. A failed daemon-start or connection
        // preparation (emulator start or restart, resume, self-check) still starts a ladder, as
        // before: nothing else retries those. Only the ladder's own preparation never does (A2),
        // and none after a shutdown request (A3).
        let Some(preparation_failure) = &preparation_failure else {
            return Ok((event, None));
        };
        let gated = ladder_invariants(&LadderFacts {
            recovery_preparation: stage == RecoveryTriggerStage::RecoveryPreparation,
            shutdown: self.fatal.is_shutdown_requested(),
            ..LadderFacts::PASSING
        });
        // Workflow #513 hot slice 4 fix round 1 (the coordinator's ruling): as a switch's candidate
        // that fails (`PreparationPurpose::Switch`): backends a file changed that never opened are not
        // mended by restarting the application, and a phone's ladder would stop the one in front, which
        // may be another member's. The instance is unavailable with its code all the same.
        if !recoverable || awaits_backends || gated.is_some() {
            return Ok((event, None));
        }
        let config = self.ladder_config()?;
        let Some((item, matched)) =
            self.match_trigger(&config, stage, preparation_failure.code())?
        else {
            return Ok((event, None));
        };
        let settings = self.instance_stuck_recovery(instance_id, &config)?;
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadPreparationInstance,
        )?
        .get(&instance_id)
        .cloned()
        .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderInstanceMissing))?;
        let physical = resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice;
        if !settings.enabled
            || ladder_invariants(&LadderFacts {
                physical,
                ..LadderFacts::PASSING
            })
            .is_some()
        {
            return Ok((event, None));
        }
        let profile = ladder_profile(&resolved, &config)?;
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let correlation_id = issuer
            .mint_correlation_id()
            .map_err(|_| runtime_identifier_error())?;
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let claim = self.ladder_claim_request(
            &resolved,
            request_id,
            correlation_id,
            causation_id,
            holder_id,
        )?;
        // Workflow #369 H-1, P1: the admitted ladder goes back to the preparation. After a
        // daemon-start preparation, whose dedicated lease was released before this record, it
        // is queued and the pump grants it on the free instance; after a preparation on a held
        // key (an emulator start or restart, a resume's reconnect, a self-check), the key's
        // holder hands that key straight to it at its release (`release_to_preparation_ladder`).
        let pending = PendingRecoveryLadder {
            instance_id,
            instance_alias: resolved.instance_alias,
            trigger: RecoveryLadderTrigger {
                stage,
                run_id: None,
                task_id: None,
                preparation: Some(event),
                failure_code: preparation_failure.code().clone(),
                rule: Some(item.id.clone()),
                matched: Some(matched),
                start: item.start,
            },
            recovery: None,
            recovery_configured: None,
            links: links
                .with_request_id(request_id)
                .with_causation_id(causation_id),
            request_id: *request_id.transport(),
            correlation_id,
            causation_id,
            cooldown_ms: u64::from(settings.cooldown_secs) * 1_000,
            claim,
            holder_id,
            start_rung: item.start_rung,
            respect_cooldown: item.respect_cooldown,
            behind_ladder: false,
            config: Arc::clone(&config),
            profile,
            drill: None,
            scheduled_run: false,
            skip_emulator: false,
        };
        Ok((event, self.admit_recovery_ladder(pending)?))
    }

    /// Workflow #513 hot slice 4 fix round 1 (`contracts/runtime-interface.md`, "A change of an entry"):
    /// `instance_id` took other backends from a changed file. Until they opened once, none of the three
    /// ways a failure of it starts a ladder does: a preparation that fails
    /// ([`Self::record_preparation_finished`]), a fence of it (`hand_resource_fences_to_ladders`) and,
    /// fix round 2, its failures within a window ([`StabilityCounter::count`]), those of the backends
    /// before dropped here. They opened when one of its preparations passes or, fix round 2, when they
    /// opened for a use of it (`note_backends_opened_in_use`). Memory only: a start prepares every
    /// instance as ever.
    pub(super) fn await_first_backend_open(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        lock(&self.stability_counter, HostLocation::ApplyInstanceChange)?
            .await_backends(instance_id);
        Ok(())
    }

    /// Whether `instance_id` awaits the first open of backends a changed file gave it
    /// ([`Self::await_first_backend_open`]).
    pub(super) fn awaits_first_backend_open(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        Ok(lock(
            &self.stability_counter,
            HostLocation::HandResourceFencesToLadders,
        )?
        .awaits_backends(instance_id))
    }

    /// Workflow #403: the ladder of a fenced instance (trigger stage `resource_fence`, naming
    /// the unconfirmed failure's code; it matches no trigger item, so it starts at
    /// `trigger_defaults.start_rung` and the cool-down holds it as `trigger_defaults` says),
    /// admitted as every ladder is: `None` when stuck recovery is off for the instance, it is
    /// not a physical one, or its admission is refused or suppressed (recorded as for every
    /// ladder). Its claim waits for the instance's key.
    pub(super) fn resource_fence_ladder(
        &self,
        instance_id: InstanceId,
        cause: CodeStr,
    ) -> RuntimeHostResult<Option<PendingRecoveryLadder>> {
        let config = self.ladder_config()?;
        let settings = self.instance_stuck_recovery(instance_id, &config)?;
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadRecoveryLadderInstance,
        )?
        .get(&instance_id)
        .cloned()
        .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderInstanceMissing))?;
        let physical = resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice;
        if !settings.enabled
            || ladder_invariants(&LadderFacts {
                physical,
                ..LadderFacts::PASSING
            })
            .is_some()
        {
            return Ok(None);
        }
        let profile = ladder_profile(&resolved, &config)?;
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let correlation_id = issuer
            .mint_correlation_id()
            .map_err(|_| runtime_identifier_error())?;
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let claim = self.ladder_claim_request(
            &resolved,
            request_id,
            correlation_id,
            causation_id,
            holder_id,
        )?;
        let pending = PendingRecoveryLadder {
            instance_id,
            instance_alias: resolved.instance_alias,
            trigger: RecoveryLadderTrigger {
                stage: RecoveryTriggerStage::ResourceFence,
                run_id: None,
                task_id: None,
                preparation: None,
                failure_code: cause,
                rule: None,
                matched: None,
                start: RecoveryTriggerStart::Immediately,
            },
            recovery: None,
            recovery_configured: None,
            links: EventLinksDraft::default()
                .with_instance_id(issuer.issue_registered_instance(instance_id))
                .with_request_id(request_id)
                .with_correlation_id(correlation_id)
                .with_causation_id(causation_id),
            request_id: *request_id.transport(),
            correlation_id,
            causation_id,
            cooldown_ms: u64::from(settings.cooldown_secs) * 1_000,
            claim,
            holder_id,
            start_rung: config.default_start_rung,
            respect_cooldown: config.default_respect_cooldown,
            behind_ladder: false,
            config: Arc::clone(&config),
            profile,
            drill: None,
            scheduled_run: false,
            skip_emulator: false,
        };
        self.admit_recovery_ladder(pending)
    }

    /// Workflow #387 D1c (§3.4): the lease sweep's admission of the bursts direction ① registered
    /// since its last tick, outside every write lock. Each starts a `stability_warnings` ladder,
    /// admitted as every ladder is, whose claim is queued; its recovery package comes from the
    /// instance's startup package when it climbs. Codes the counter met that the catalog does
    /// not list are recorded here.
    pub(super) fn admit_stability_bursts(&self) -> RuntimeHostResult<()> {
        let (bursts, unclassified) = lock(
            &self.stability_counter,
            HostLocation::RecoveryStabilityAdmission,
        )?
        .take();
        for spelling in unclassified {
            self.note_unclassified_code(&spelling)?;
        }
        for burst in bursts {
            if self.fatal.is_shutdown_requested() {
                return Ok(());
            }
            let Some(item) = burst.config.triggers.get(burst.item) else {
                continue;
            };
            let Some(resolved) = lock(
                &self.registered_instances,
                HostLocation::RecoveryStabilityAdmission,
            )?
            .get(&burst.instance_id)
            .cloned() else {
                continue;
            };
            let settings = self.instance_stuck_recovery(burst.instance_id, &burst.config)?;
            let physical = resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice;
            if !settings.enabled
                || ladder_invariants(&LadderFacts {
                    physical,
                    ..LadderFacts::PASSING
                })
                .is_some()
            {
                continue;
            }
            let profile = ladder_profile(&resolved, &burst.config)?;
            let issuer = self.events.issuer();
            let request_id = issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?;
            let correlation_id = issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?;
            let causation_id = issuer
                .mint_causation_id()
                .map_err(|_| runtime_identifier_error())?;
            let holder_id = *issuer
                .mint_holder_id()
                .map_err(|_| runtime_identifier_error())?
                .transport();
            let claim = self.ladder_claim_request(
                &resolved,
                request_id,
                correlation_id,
                causation_id,
                holder_id,
            )?;
            let pending = PendingRecoveryLadder {
                instance_id: burst.instance_id,
                instance_alias: resolved.instance_alias,
                trigger: RecoveryLadderTrigger {
                    stage: RecoveryTriggerStage::StabilityWarnings,
                    run_id: None,
                    task_id: None,
                    preparation: None,
                    failure_code: burst.failure_code,
                    rule: Some(item.id.clone()),
                    matched: Some(RecoveryTriggerMatch::WarningBurst {
                        count: burst.count,
                        window_ms: burst.window_ms,
                        first_unix_ms: burst.first_unix_ms,
                        last_unix_ms: burst.last_unix_ms,
                    }),
                    start: item.start,
                },
                recovery: None,
                recovery_configured: None,
                links: EventLinksDraft::default()
                    .with_instance_id(issuer.issue_registered_instance(burst.instance_id))
                    .with_request_id(request_id)
                    .with_correlation_id(correlation_id)
                    .with_causation_id(causation_id),
                request_id: *request_id.transport(),
                correlation_id,
                causation_id,
                cooldown_ms: u64::from(settings.cooldown_secs) * 1_000,
                claim,
                holder_id,
                start_rung: item.start_rung,
                respect_cooldown: item.respect_cooldown,
                behind_ladder: false,
                config: Arc::clone(&burst.config),
                profile,
                drill: None,
                scheduled_run: false,
                skip_emulator: false,
            };
            if let Some(ladder) = self.admit_recovery_ladder(pending)? {
                self.enqueue_ladder_claim(ladder)?;
            }
        }
        Ok(())
    }

    /// Workflow #387 D1c-H (B1): reports to direction ① which kind of claim holds `instance_id`'s
    /// key as `scheduler` now has it. Called under the scheduler's lock wherever the key's holder
    /// changes (a grant, a transfer, a release, an expiry, a rollback); it takes only the
    /// counter's leaf lock.
    pub(super) fn note_key_holder(
        &self,
        scheduler: &SeedScheduler,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let holder = scheduler
            .active_lease(instance_id)
            .map(|lease| lease.kind());
        lock(
            &self.stability_counter,
            HostLocation::RecoveryStabilityCount,
        )?
        .set_key_holder(instance_id, holder);
        Ok(())
    }

    /// Workflow #387 D1c (§3.4): direction ①'s count of one committed record, under the append
    /// path's `fact_write_gate`: memory only, nothing recorded and no admission. A record counts
    /// by its outcome's code; a record without an outcome counts for nothing (Workflow #387
    /// D1c-H: a backend open observation carries none; an open failure counts through the
    /// preparation, capture, input or task record that carries it). Its run and request links
    /// and the record its failure entered from name the failure it belongs to; the holder kind
    /// the scheduler last reported for its instance's key says whether manual work committed it
    /// (B1). It takes no lock but the counter's own.
    pub(super) fn count_stability_record(&self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        let Some(instance_id) = event.links().instance_id().copied() else {
            return Ok(());
        };
        let Some(outcome) = event.payload().outcome() else {
            return Ok(());
        };
        let entered_event_id = match event.payload() {
            EventPayload::Runtime(RuntimePayload::Failed(value)) => value
                .lifecycle_failure()
                .and_then(|failure| failure.entered_event_id()),
            _ => None,
        };
        lock(
            &self.stability_counter,
            HostLocation::RecoveryStabilityCount,
        )?
        .count(&CountedRecord {
            instance_id,
            event_id: *event.event_id(),
            run_id: event.links().run_id().copied(),
            request_id: event.links().request_id().copied(),
            entered_event_id,
            at_unix_ms: event.timestamp_unix_ms(),
            severity: event.severity(),
            spelling: outcome.code().as_str(),
        });
        Ok(())
    }

    /// Workflow #369 H-1: the ladder claim's own synthetic request.
    fn ladder_claim_request(
        &self,
        resolved: &RegisteredInstance,
        request_id: IssuedRequestId,
        correlation_id: IssuedCorrelationId,
        causation_id: IssuedCausationId,
        holder_id: HolderId,
    ) -> RuntimeHostResult<RuntimeRequest> {
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        RuntimeRequest::new(
            request_id,
            correlation_id,
            Some(causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::AcquireLease {
                instance_alias: resolved.instance_alias.clone(),
                holder_id,
            },
        )
        .map_err(|_| ladder_invariant(HostCode::RecoveryLadderClaimRequestInvalid))
    }

    /// The two parts of a ladder's admission that can change while it holds (A6 the
    /// scheduling pause, A5 business capacity), read into `facts`. Nothing is recorded. #479
    /// PERSON fix round 1: A6 also holds while a person's wait holds the instance, its own or
    /// another member's of its device ([`Self::ladder_paused`]).
    fn recovery_gate_open(
        &self,
        pending: &PendingRecoveryLadder,
        facts: &mut LadderFacts,
    ) -> RuntimeHostResult<()> {
        facts.paused = self.ladder_paused(pending)?;
        if ladder_invariants(facts).is_some() {
            return Ok(());
        }
        facts.capacity = match self.admit_capacity() {
            Ok(_) => true,
            Err(error) if error.is_fatal() => return Err(error),
            Err(_) => false,
        };
        Ok(())
    }

    /// A6 of `pending`'s ladder: a scheduling pause holds its instance or, #479 PERSON fix round 1
    /// (`contracts/emulator-control.md`, "A page for a person"), a person's wait holds it (its own
    /// `health.application.person_required` names a page, or another member's of its device does):
    /// a waiting instance is left to the person as a paused one is, so no ladder is admitted, none
    /// climbs on, and nothing restarts the application or the emulator, whatever started it. Since
    /// 0.12.200 (`emulator_name.rs`) so is one under whose number another emulator is: what failed was
    /// no failure of its own, and a rung would restart somebody else's emulator.
    fn ladder_paused(&self, pending: &PendingRecoveryLadder) -> RuntimeHostResult<bool> {
        let paused = lock(&self.scheduling_pause, HostLocation::GateRecoveryPause)?
            .pauses(&pending.instance_alias);
        Ok(paused
            || self.person_wait_holds(pending.instance_id)?
            || self.other_emulator_holds(pending.instance_id)?)
    }

    /// A ladder's admission (A3 shutdown, A6 the scheduling pause, A5 business capacity, A7 a
    /// blackout); a refusal records `recovery_ladder_suppressed` and is returned with its
    /// `until_unix_ms`: `admission_denied` (Warning), or for A7 `blackout` (Info) until the end of
    /// the blackout that covers the instance (Workflow #386 SR-4a3: complete silence, a ladder is
    /// dropped and never queued; it is not raised again after the blackout).
    fn recovery_admitted(
        &self,
        pending: &PendingRecoveryLadder,
    ) -> RuntimeHostResult<Option<(RecoveryLadderSuppression, u64)>> {
        let mut facts = LadderFacts {
            shutdown: self.fatal.is_shutdown_requested(),
            paused: self.ladder_paused(pending)?,
            ..LadderFacts::PASSING
        };
        if ladder_invariants(&facts).is_none() {
            facts.capacity = match self.require_business_capacity(pending.links.clone()) {
                Ok(()) => true,
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    return Err(*failure.error);
                }
                Err(_) => false,
            };
        }
        let mut blackout = None;
        if ladder_invariants(&facts).is_none() {
            blackout = self.blackout_covering(pending.instance_id, &pending.instance_alias)?;
            facts.blackout = blackout.is_some();
        }
        match (ladder_invariants(&facts), blackout) {
            (None, _) => Ok(None),
            (Some(LadderInvariant::Blackout), Some(blackout)) => self
                .suppress_ladder_for_blackout(pending, &blackout)
                .map(|()| Some((RecoveryLadderSuppression::Blackout, blackout.end_unix_ms))),
            _ => {
                self.record_ladder_admission_denied(pending)?;
                Ok(Some((RecoveryLadderSuppression::AdmissionDenied, 0)))
            }
        }
    }

    /// `recovery_ladder_suppressed` `admission_denied` (Warning, `until_unix_ms` 0) of `pending`.
    fn record_ladder_admission_denied(
        &self,
        pending: &PendingRecoveryLadder,
    ) -> RuntimeHostResult<()> {
        self.append_recovery_ladder_fact(
            pending,
            EventSeverity::Warning,
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason: RecoveryLadderSuppression::AdmissionDenied,
                until_unix_ms: 0,
                rule: pending.trigger.rule.clone(),
            },
        )
    }

    /// Workflow #386 SR-4a3 (A7): `recovery_ladder_suppressed` `blackout` (Info) of `pending`,
    /// until the end of `blackout`: the ladder is dropped, or ends before a rung its time limit
    /// would carry into `blackout`, and releases its key.
    fn suppress_ladder_for_blackout(
        &self,
        pending: &PendingRecoveryLadder,
        blackout: &actingcommand_policy::Blackout,
    ) -> RuntimeHostResult<()> {
        self.append_recovery_ladder_fact(
            pending,
            EventSeverity::Info,
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason: RecoveryLadderSuppression::Blackout,
                until_unix_ms: blackout.end_unix_ms,
                rule: pending.trigger.rule.clone(),
            },
        )
    }

    /// Workflow #386 SR-4a3 (`scheduling-blackout.md`, "Complete silence": a ladder claim that
    /// waits for the key when a blackout starts): the lease sweep drops every ladder claim still
    /// queued on `instance_id` while `blackout` covers it, one that waits for performance release
    /// included, each with its `recovery_ladder_suppressed` `blackout`. A claim granted meanwhile
    /// is its climb's to drop. The run it followed keeps what it is owed: its settlement is not
    /// the ladder's.
    pub(super) fn drop_waiting_ladder_claims(
        &self,
        instance_id: InstanceId,
        blackout: &actingcommand_policy::Blackout,
    ) -> RuntimeHostResult<()> {
        self.drop_queued_ladders(instance_id, |pending| {
            self.suppress_ladder_for_blackout(pending, blackout)
        })
    }

    /// Workflow #513 B1-4 fix round 2 (`contracts/runtime-interface.md`, "A change of an entry"):
    /// `instance_id`'s application was replaced while the instance is paused and quiet, so every
    /// recovery still to come of it is dropped, as a restart keeps none: a ladder a run's failure
    /// raised runs that run's own return-home package, which is of the application before and which
    /// nothing before its rung compares with the instance's application. The entry block ends first,
    /// with the recoveries held with it (`end_entry_block`), then a recovery held with the
    /// unavailable instance goes (`drop_unavailable_recovery`), then each ladder claim still queued,
    /// with its `recovery_ladder_suppressed` `admission_denied`, which no block is left to hold
    /// again. A resource fence whose ladder went so waits for a person, as after a ladder that ends
    /// with its instance still fenced (`resource_fence_awaits_person`), its rechecks with it. The
    /// caller holds the instance's admission guard, so no claim is granted meanwhile. Since 0.12.200 the
    /// same where a changed file put the instance on another emulator: what raised a recovery still to
    /// come failed on the one before, and climbing it would restart the new one for nothing. Hot slice 6:
    /// of a handset bound anew alike (`instance_rebind.rs`), whose recoveries were the phone before's.
    pub(super) fn drop_ladders_of_changed_entry(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        self.end_entry_block(instance_id)?;
        self.drop_unavailable_recovery(instance_id)?;
        self.drop_queued_ladders(instance_id, |pending| {
            self.record_ladder_admission_denied(pending)
        })?;
        self.resource_fence_awaits_person(instance_id)
    }

    /// Cancels every ladder claim still queued on `instance_id`, one that waits for performance
    /// release included, and records each cancelled one with `record`.
    fn drop_queued_ladders(
        &self,
        instance_id: InstanceId,
        record: impl Fn(&PendingRecoveryLadder) -> RuntimeHostResult<()>,
    ) -> RuntimeHostResult<()> {
        // RESUME-DEFER fix round 1 (the review's S4): the ladder claims of the instance itself (the
        // one the blackout covers), not those of another member of its device, whose own blackout
        // decides.
        let queued = lock(&self.scheduler, HostLocation::ReadRecoveryLadderHold)?
            .member_queued_of_kind(instance_id, ClaimKind::Ladder);
        if queued.is_empty() {
            return Ok(());
        }
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::BuildLadderConnection, &error)
            })?;
        for request_id in queued {
            let pending = match lock(&self.host_claim_work, HostLocation::ForgetHostClaimWork)?
                .get(&request_id)
            {
                Some(HostClaimWork::RecoveryLadder(pending)) => Some(pending.as_ref().clone()),
                _ => None,
            };
            if !self.cancel_host_claim(instance_id, request_id, connection_id)? {
                continue;
            }
            if let Some(pending) = pending {
                record(&pending)?;
            }
        }
        Ok(())
    }

    /// Workflow #386 SR-4a3 (T17b; `scheduling-blackout.md`, "Gradual quiet" rule 3): the
    /// blackout that the rung `rung` of a climbing ladder would reach: one that covers the
    /// instance now, or the next one that starts within the rung's own time limit plus
    /// `quiet_margin_ms`. The limit is what the rung's configuration bounds: the return-home
    /// package's deadline (`configured_package_deadline_ms` for the configured one, the default
    /// response deadline for a bound one); the entry hold and the startup package's deadline for
    /// the application restart; the stop, start and readiness bounds and the startup package's
    /// deadline for the emulator restart.
    fn ladder_rung_quiet(
        &self,
        pending: &PendingRecoveryLadder,
        rung: &RungConfig,
    ) -> RuntimeHostResult<Option<actingcommand_policy::Blackout>> {
        let startup_ms = self
            .startup_package(pending.instance_id)?
            .as_ref()
            .map_or(0, ContainedTaskRequest::response_deadline_ms);
        let limit_ms = match rung {
            RungConfig::ReturnHome {
                configured_package_deadline_ms,
            } => return_home_limit_ms(pending, *configured_package_deadline_ms),
            RungConfig::ApplicationRestart { entry_hold_ms, .. } => {
                entry_hold_ms.saturating_add(startup_ms)
            }
            RungConfig::EmulatorRestart {
                stop_bound_ms,
                start_bound_ms,
                readiness_window_ms,
                ..
            } => stop_bound_ms
                .saturating_add(*start_bound_ms)
                .saturating_add(*readiness_window_ms)
                .saturating_add(startup_ms),
        };
        self.blackout_within(pending.instance_id, &pending.instance_alias, limit_ms)
    }

    /// Workflow #386 SR-4a3 (T17b): the same check before a busy or screen hold runs the
    /// return-home rung again with `deadline_ms` (#411 B37, A35): a rerun that would reach a
    /// blackout ends the ladder with `recovery_ladder_suppressed` `blackout` instead. `true` when
    /// it ended.
    fn ladder_rerun_suppressed(
        &self,
        pending: &PendingRecoveryLadder,
        deadline_ms: u64,
    ) -> RuntimeHostResult<bool> {
        let Some(blackout) = self.blackout_within(
            pending.instance_id,
            &pending.instance_alias,
            return_home_limit_ms(pending, deadline_ms),
        )?
        else {
            return Ok(false);
        };
        self.suppress_ladder_for_blackout(pending, &blackout)?;
        Ok(true)
    }

    /// Workflow #369 H-1: the trigger of the run whose task request is `request_id`, when that
    /// run noted a ladder source (a policy run, or a direct run) and committed `task.failed`.
    pub(super) fn ladder_trigger_for(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<Option<LadderTrigger>> {
        let control = lock(
            &self.contained_runs,
            HostLocation::ReadRecoveryLadderTrigger,
        )?
        .get(&request_id)
        .cloned();
        match control {
            Some(control) => control.ladder_trigger(),
            None => Ok(None),
        }
    }

    /// Workflow #369 H-1: the instance's `stuck_recovery` settings when a run's failure on
    /// `resolved` may start a ladder at the task stage at all: not a direct run under
    /// `rules.direct_runs = exempt` (B1), a physical instance (A1), `stuck_recovery` on.
    fn task_trigger_settings(
        &self,
        config: &LadderConfig,
        resolved: &RegisteredInstance,
        direct: bool,
    ) -> RuntimeHostResult<Option<InstanceStuckRecovery>> {
        if direct_run_exempt(&config.rules, direct) {
            return Ok(None);
        }
        let settings = self.instance_stuck_recovery(resolved.instance_id(), config)?;
        let physical = resolved.provenance() == ExecutionBackendProvenance::PhysicalDevice;
        if !settings.enabled
            || ladder_invariants(&LadderFacts {
                physical,
                ..LadderFacts::PASSING
            })
            .is_some()
        {
            return Ok(None);
        }
        Ok(Some(settings))
    }

    /// Workflow #369 H-1 (Workflow #490 ENTRY-A: one rule for the lease end and the settlement):
    /// whether a run's failure `failure_code` on `resolved` starts a ladder at the run's lease end,
    /// before its admission: [`Self::task_trigger_settings`], then a trigger item of `config` that
    /// matches the code at the task stage, the exclusion list read first. Returns the instance's
    /// settings and the item with how it matched.
    fn task_trigger_item<'a>(
        &self,
        config: &'a LadderConfig,
        resolved: &RegisteredInstance,
        direct: bool,
        failure_code: &CodeStr,
    ) -> RuntimeHostResult<Option<TaskTriggerMatch<'a>>> {
        let Some(settings) = self.task_trigger_settings(config, resolved, direct)? else {
            return Ok(None);
        };
        Ok(self
            .match_trigger(config, RecoveryTriggerStage::Task, failure_code)?
            .map(|(item, matched)| (settings, item, matched)))
    }

    /// Workflow #490 ENTRY-A fix round 1 (`contracts/policy-suspension.md`, "A failure at the
    /// entry"): the trigger item a scheduled run's failure `failure_code` at its entry is recovered
    /// under on `resolved` once it blocks the instance. A failure of class `pack_logic_mismatch`
    /// (the entry's own layers found the screen not what their packages expect) is matched with the
    /// exclusion list not read (`classify_unexcluded`): the block's recovery is the block's own
    /// trigger, whatever `exclude_codes` says of the code, which only keeps it from starting a
    /// ladder by itself at the run's lease end; with the shipped triggers that is `pack_logic`,
    /// the item that takes a page-unknown failure of a task. Fix round 2 (ruling 1): a failure of
    /// any other class (the capture backend's, the device link's, a fence's, a configuration's)
    /// is no failure at the entry, whatever the triggers say of it: `None`, so it blocks nothing
    /// and is settled as before ENTRY-A. The class is the code's own (`ladder_class_of`); no code
    /// is named.
    fn entry_trigger_item<'a>(
        &self,
        config: &'a LadderConfig,
        resolved: &RegisteredInstance,
        failure_code: &CodeStr,
    ) -> RuntimeHostResult<Option<TaskTriggerMatch<'a>>> {
        if !entry_class(failure_code) {
            return Ok(None);
        }
        let Some(settings) = self.task_trigger_settings(config, resolved, false)? else {
            return Ok(None);
        };
        Ok(
            match config.classify_unexcluded(RecoveryTriggerStage::Task, failure_code.as_str()) {
                TriggerVerdict::Matched { item, by } => Some((settings, item, trigger_match(by))),
                TriggerVerdict::Excluded | TriggerVerdict::Unmatched => None,
            },
        )
    }

    /// Workflow #490 ENTRY-A (`contracts/policy-suspension.md`, "A failure at the entry"): whether
    /// a scheduled run's failure `failure_code` at its entry on `instance_id` has a recovery its
    /// instance's block is recovered by ([`Self::entry_trigger_item`] under the `recovery_ladder`
    /// section in effect). Only such a failure at the entry blocks its instance, so a blocked
    /// instance always has a recovery coming, held or ended.
    pub(super) fn entry_failure_recovered(
        &self,
        instance_id: InstanceId,
        failure_code: &CodeStr,
    ) -> RuntimeHostResult<bool> {
        let Some(resolved) = lock(
            &self.registered_instances,
            HostLocation::ReadRecoveryLadderInstance,
        )?
        .get(&instance_id)
        .cloned() else {
            return Ok(false);
        };
        let config = self.ladder_config()?;
        Ok(self
            .entry_trigger_item(&config, &resolved, failure_code)?
            .is_some())
    }

    /// Workflow #369 H-1: decides, inside a run's failed lease end, whether its trigger starts
    /// a ladder: not a direct run under `rules.direct_runs = exempt` (B1), a physical instance
    /// (A1), `stuck_recovery` on, a trigger item that matches the code at the task stage, then
    /// the admission. Returns the admitted ladder. Workflow #490 ENTRY-A fix round 1: a scheduled
    /// run's failure the exclusion list keeps from starting a ladder, whose class the block's own
    /// trigger takes ([`Self::entry_trigger_item`]), starts none here; its ladder is prepared and
    /// kept for the run's settlement, which takes it as the recovery of the block it sets (taken
    /// up at the lease sweep's next tick, `take_up_entry_recoveries`) or lets it go when the run did
    /// not fail at its entry. A scheduled run's failure that will block its instance
    /// ([`Self::lease_end_entry_climb`]) climbs from the first rung that restarts the application
    /// (`start_at_application_restart`) when nothing was let in on the instance since its
    /// previous block ended (fix round 2, ruling 2, kept by fix round 3's ruling 5), and (fix round
    /// 3, ruling 3) is held, never admitted here, when it would be a later climb of the
    /// instance's stretch: the lease sweep takes it up once the stretch's interval from the
    /// previous climb's end and the cool-down window allow. #503 LADDER-HOLD: a scheduled run's
    /// failure whose ladder is admitted here, or suppressed by the cool-down window, notes for the
    /// run's settlement the end of that window (for an admitted ladder, the window it opens at the
    /// earliest: now and the instance's cool-down), which the run's pair waits for
    /// (`note_laddered_run`).
    pub(super) fn ladder_at_lease_end(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        trigger: LadderTrigger,
    ) -> RuntimeHostResult<Option<PendingRecoveryLadder>> {
        let config = self.ladder_config()?;
        let scheduled_run = if trigger.direct {
            None
        } else {
            Some(*trigger.terminal.run_id.transport())
        };
        let climb = self.lease_end_entry_climb(resolved.instance_id(), &trigger)?;
        let Some(matched) = self.task_trigger_item(
            &config,
            resolved,
            trigger.direct,
            &trigger.terminal.failure_code,
        )?
        else {
            // Fix round 5 (CI on fix round 4's head): staged only for a run that checked its entry
            // and never started its main package; one that started it blocks nothing, so nothing
            // is staged and nothing let go (recorded) at its settlement.
            if !trigger.direct
                && self
                    .scheduled_run_entry_checked(
                        *trigger.terminal.run_id.transport(),
                        trigger.entry,
                    )?
                    .is_some()
                && let Some(matched) =
                    self.entry_trigger_item(&config, resolved, &trigger.terminal.failure_code)?
            {
                let mut pending = self.task_ladder(request, resolved, trigger, &config, matched)?;
                if climb.restarts {
                    pending.start_at_application_restart();
                }
                if climb.skip_emulator {
                    pending.skip_emulator_restart();
                }
                self.hold_entry_recovery(
                    resolved.instance_id(),
                    pending,
                    climb.paced.unwrap_or(0),
                )?;
            }
            return Ok(None);
        };
        let mut pending = self.task_ladder(request, resolved, trigger, &config, matched)?;
        if climb.restarts {
            pending.start_at_application_restart();
        }
        if climb.skip_emulator {
            pending.skip_emulator_restart();
        }
        if let Some(until_unix_ms) = climb.paced {
            self.hold_entry_recovery(resolved.instance_id(), pending, until_unix_ms)?;
            return Ok(None);
        }
        let cooldown_ms = pending.cooldown_ms;
        let admitted = self.admit_or_suppress_ladder(pending)?;
        if let Some(run_id) = scheduled_run {
            let window_end = match &admitted {
                Ok(_) => Some(self.clock.sample()?.unix_ms.saturating_add(cooldown_ms)),
                Err((RecoveryLadderSuppression::Cooldown, until_unix_ms)) => Some(*until_unix_ms),
                Err(_) => None,
            };
            if let Some(until_unix_ms) = window_end {
                self.note_laddered_run(run_id, until_unix_ms)?;
            }
        }
        Ok(admitted.ok())
    }

    /// Workflow #490 ENTRY-A fix rounds 2 and 3 (rulings 3, 5 and 6; `contracts/policy-suspension.md`,
    /// "A failure at the entry", "Where a block's recovery starts and when"): how the ladder of the
    /// failure `trigger` names, at a scheduled run's failed lease end on `instance_id`, climbs
    /// ([`HostShared::entry_climb`]) when its settlement will judge it a failure at the entry: its
    /// code's class `pack_logic_mismatch`, and from what the host holds of the run in memory
    /// (`scheduled_run_at_entry`: its chain, its entry facts as its control noted them) its main
    /// package never started after an entry it checked and the code does not accumulate there. No
    /// ledger is read here, under the instance's admission lock. Any other failure climbs as
    /// configured.
    fn lease_end_entry_climb(
        &self,
        instance_id: InstanceId,
        trigger: &LadderTrigger,
    ) -> RuntimeHostResult<EntryClimb> {
        if trigger.direct || !entry_class(&trigger.terminal.failure_code) {
            return Ok(EntryClimb::default());
        }
        let climb = self.entry_climb(instance_id)?;
        if climb == EntryClimb::default()
            || !self.scheduled_run_at_entry(
                *trigger.terminal.run_id.transport(),
                &trigger.terminal.failure_code,
                trigger.entry,
            )?
        {
            return Ok(EntryClimb::default());
        }
        Ok(climb)
    }

    /// Workflow #369 H-1: the ladder a run's failed lease end `trigger` starts on `resolved` under
    /// the item `matched` names, not yet admitted. Workflow #490 ENTRY-A fix round 1: a scheduled
    /// run's (not a direct run's) is marked so, whose settlement may take it when it is held.
    fn task_ladder(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        trigger: LadderTrigger,
        config: &Arc<LadderConfig>,
        matched: TaskTriggerMatch<'_>,
    ) -> RuntimeHostResult<PendingRecoveryLadder> {
        let (settings, item, matched) = matched;
        let instance_id = resolved.instance_id();
        // Workflow #336 L2d (R23): a run that binds no recovery package takes the return-home
        // package of its package's game and server: Workflow #373 NAV-3a, the one the
        // standard-pack registry of its game names.
        let (recovery, recovery_configured) = match trigger.recovery {
            Some(binding) => (Some(binding), None),
            None => {
                let failed = trigger
                    .package
                    .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderPackageMissing))?;
                match self.ladder_return_home(&failed.game, &failed.server)? {
                    Some(found) => (
                        Some(found.binding),
                        Some(ConfiguredReturnHome {
                            failed,
                            package_id: found.package_id,
                        }),
                    ),
                    None => (None, None),
                }
            }
        };
        let profile = ladder_profile(resolved, config)?;
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let claim = self.ladder_claim_request(
            resolved,
            request_id,
            trigger.correlation_id,
            causation_id,
            holder_id,
        )?;
        Ok(PendingRecoveryLadder {
            instance_id,
            instance_alias: resolved.instance_alias.clone(),
            trigger: RecoveryLadderTrigger {
                stage: RecoveryTriggerStage::Task,
                run_id: Some(*trigger.terminal.run_id.transport()),
                task_id: Some(*trigger.terminal.task_id.transport()),
                preparation: None,
                failure_code: trigger.terminal.failure_code.clone(),
                rule: Some(item.id.clone()),
                matched: Some(matched),
                start: item.start,
            },
            recovery,
            recovery_configured,
            links: request
                .event_links(Some(instance_id), None, None)
                .with_request_id(request_id)
                .with_causation_id(causation_id),
            request_id: *request_id.transport(),
            correlation_id: trigger.correlation_id,
            causation_id,
            cooldown_ms: u64::from(settings.cooldown_secs) * 1_000,
            claim,
            holder_id,
            start_rung: item.start_rung,
            respect_cooldown: item.respect_cooldown,
            behind_ladder: false,
            config: Arc::clone(config),
            profile,
            drill: None,
            scheduled_run: !trigger.direct,
            skip_emulator: false,
        })
    }

    /// Workflow #387 D1c (B1 `trigger`): after a direct run's failed end released its key, the
    /// ladder its trigger admits is queued as a claim. Under `direct_runs = exempt` (the
    /// default) nothing happens.
    pub(super) fn ladder_after_direct_run(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
    ) -> RuntimeHostResult<()> {
        let Some(trigger) = self.ladder_trigger_for(request.request_id())? else {
            return Ok(());
        };
        let Some(resolved) = lock(
            &self.registered_instances,
            HostLocation::ReadRecoveryLadderInstance,
        )?
        .get(&token.instance_id())
        .cloned() else {
            return Ok(());
        };
        match self.ladder_at_lease_end(request, &resolved, trigger)? {
            Some(ladder) => self.enqueue_ladder_claim(ladder),
            None => Ok(()),
        }
    }

    /// Workflow #390 DRILL-1 (forced compromise T-08; coordinator ruling 9 of wave 13):
    /// `DrillRecoveryLadder`, a person's drill of one physical instance's ladder. The request is
    /// recorded as a command. The drill matches no trigger item (stage `drill`): it starts at
    /// `trigger_defaults.start_rung` and the cool-down holds it as
    /// `trigger_defaults.respect_cooldown` says, as a resource fence's ladder does, and it is
    /// admitted as every ladder is (shutdown, the scheduling pause, business capacity, a ladder
    /// that holds or waits for the instance, the cool-down). Its claim is queued (routine, high,
    /// no deadline) and it climbs on the instance's worker like any ladder, every record of its
    /// own tagged `drill`. A plan drill acts on nothing and changes nothing the ladder keeps; a
    /// device drill climbs its rungs on the instance under the same key, admission and fences.
    /// Stuck recovery off for the instance, a suppressed admission or a refused claim refuses
    /// the request after its `command.rejected`; since 0.12.205 the claim of an instance that got
    /// another registration since the request named it is refused so
    /// (`HostShared::check_registration`). A direct task run still starts no ladder.
    pub(super) fn drill_recovery_ladder(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        mode: RecoveryDrillMode,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        let instance_id = resolved.instance_id();
        let links = self.append_client_command_intent(
            original,
            request,
            instance_id,
            EventAction::RuntimeAction,
            None,
        )?;
        // Workflow #479 F-2 fix round 2 (`contracts/device-binding.md`, "An iOS handset"): a drill
        // of an instance whose device system has no backend in this build is refused here, after
        // its command and before any ladder is admitted, so neither a plan nor a rung, nor the
        // readiness's baseline probe and foreground query, meets its stand-in registration:
        // `recovery_ladder_drill_unsupported` caused by `device_system_backend_missing`.
        if let Some(refused) = super::lease::device_system_refusal(
            &resolved,
            super::lease::DeviceOperation::Drill,
            HostLocation::RecoveryLadderDrill,
        ) {
            return Err(self.refuse_drill(links, refused));
        }
        let config = self.ladder_config()?;
        let settings = self.instance_stuck_recovery(instance_id, &config)?;
        if !settings.enabled {
            return Err(self.refuse_drill(
                links,
                RuntimeHostError::request(
                    HostCode::RecoveryLadderDrillDisabled,
                    HostLocation::RecoveryLadderDrill,
                    RuntimeErrorCode::InvalidRequest,
                ),
            ));
        }
        let profile = ladder_profile(&resolved, &config)?;
        let issuer = self.events.issuer();
        let ladder_request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let correlation_id = issuer
            .mint_correlation_id()
            .map_err(|_| runtime_identifier_error())?;
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let claim = self.ladder_claim_request(
            &resolved,
            ladder_request_id,
            correlation_id,
            causation_id,
            holder_id,
        )?;
        let pending = PendingRecoveryLadder {
            instance_id,
            instance_alias: resolved.instance_alias.clone(),
            trigger: RecoveryLadderTrigger {
                stage: RecoveryTriggerStage::Drill,
                run_id: None,
                task_id: None,
                preparation: None,
                failure_code: CodeStr::from(HostCode::RecoveryLadderDrillRequested.code()),
                rule: None,
                matched: None,
                start: RecoveryTriggerStart::Immediately,
            },
            recovery: None,
            recovery_configured: None,
            links: request
                .event_links(Some(instance_id), None, None)
                .with_request_id(ladder_request_id)
                .with_causation_id(causation_id),
            request_id: *ladder_request_id.transport(),
            correlation_id,
            causation_id,
            cooldown_ms: u64::from(settings.cooldown_secs) * 1_000,
            claim,
            holder_id,
            start_rung: config.default_start_rung,
            respect_cooldown: config.default_respect_cooldown,
            behind_ladder: false,
            config: Arc::clone(&config),
            profile,
            drill: Some(mode),
            scheduled_run: false,
            skip_emulator: false,
        };
        let pending = match self.admit_or_suppress_ladder(pending)? {
            Ok(pending) => pending,
            Err((reason, until_unix_ms)) => {
                return Err(self.refuse_drill(links, drill_suppressed(reason, until_unix_ms)));
            }
        };
        let drill = RecoveryLadderDrill {
            instance_alias: pending.instance_alias.clone(),
            mode,
            ladder_request_id: pending.request_id,
        };
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::BuildLadderConnection,
                    &error,
                ))
            })?;
        let claim = pending.claim.clone();
        let claim_alias = pending.instance_alias.clone();
        let lease_ttl_ms = pending.claim_ttl_ms();
        if let Err(failure) = self.request_named_host_claim_work(
            HostClaim {
                request: &claim,
                instance_alias: &claim_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::Ladder,
                priority: LeasePriority::High,
                lease_ttl_ms,
            },
            Some(&resolved),
            HostClaimWork::RecoveryLadder(Box::new(pending)),
        ) {
            if failure.poison_runtime || failure.error.is_fatal() {
                return Err(failure);
            }
            return Err(self.refuse_drill(links, *failure.error));
        }
        let validated = self.append_event(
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
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&validated)),
            result: RuntimeResult::RecoveryLadderDrillQueued { drill },
            failure_outcome: None,
        })
    }

    /// Workflow #390 DRILL-1: a refused drill's `command.rejected` with `error`'s outcome, and
    /// the denial that names it.
    fn refuse_drill(&self, links: EventLinksDraft, error: RuntimeHostError) -> RequestFailure {
        match self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::rejected_with_outcome(
                EventAction::RuntimeAction,
                DiagnosticCode::CommandRejected,
                EffectDisposition::NotPerformed,
                error.outcome(),
                AuditInput::new(),
            ),
        ) {
            Ok(rejected) => RequestFailure::request(
                error,
                RuntimeReceiptState::Denied,
                Some(terminal(&rejected)),
            ),
            Err(failure) => failure,
        }
    }

    /// Admits a ladder, or records why it is suppressed, naming the trigger item that matched:
    /// a ladder already holds or waits for the instance and `rules.already_running` is
    /// `suppress` (B3; Workflow #369 §5.3, read from the scheduler), or the cool-down window is
    /// open and the ladder respects it. Under `already_running = queue` it is admitted behind
    /// the other ladder. Under `cooldown_opens_on = triggered` every admission opens the window
    /// from now (B4). Returns the admitted ladder.
    fn admit_recovery_ladder(
        &self,
        pending: PendingRecoveryLadder,
    ) -> RuntimeHostResult<Option<PendingRecoveryLadder>> {
        Ok(self.admit_or_suppress_ladder(pending)?.ok())
    }

    /// `admit_recovery_ladder`, answering a suppressed ladder with its recorded reason and the
    /// `until_unix_ms` its `recovery_ladder_suppressed` names (Workflow #390 DRILL-1: a drill's
    /// request is refused by it). A plan drill reads the cool-down window and never opens it.
    fn admit_or_suppress_ladder(
        &self,
        mut pending: PendingRecoveryLadder,
    ) -> RuntimeHostResult<LadderAdmission> {
        if let Some(suppressed) = self.recovery_admitted(&pending)? {
            return Ok(Err(suppressed));
        }
        let now_unix_ms = self.clock.sample()?.unix_ms;
        let ladder_active = lock(&self.scheduler, HostLocation::ReadRecoveryLadderHold)?
            .ladder_active(pending.instance_id);
        let until_unix_ms = {
            let mut windows = lock(&self.recovery_ladders, HostLocation::AdmitRecoveryLadder)?;
            let until_unix_ms = windows
                .get(&pending.instance_id)
                .map_or(0, |window| window.until_unix_ms);
            if opens_cooldown_window(&pending.config.rules, true) && !pending.plan_drill() {
                windows
                    .entry(pending.instance_id)
                    .or_default()
                    .until_unix_ms = now_unix_ms.saturating_add(pending.cooldown_ms);
            }
            until_unix_ms
        };
        let reason = match admission(
            &pending.config.rules,
            ladder_active,
            pending.respect_cooldown && now_unix_ms < until_unix_ms,
        ) {
            Admission::Admitted { behind_ladder } => {
                pending.behind_ladder = behind_ladder;
                return Ok(Ok(pending));
            }
            Admission::Suppressed(reason) => reason,
        };
        self.append_recovery_ladder_fact(
            &pending,
            EventSeverity::Info,
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason,
                until_unix_ms,
                rule: pending.trigger.rule.clone(),
            },
        )?;
        // Workflow #489 AVAIL-1 (item 1): a recovery the cool-down holds back while its instance
        // is unavailable by its device self-check is taken up when the cool-down ends. A drill is
        // a person's and is refused to them instead.
        if reason == RecoveryLadderSuppression::Cooldown && pending.drill.is_none() {
            self.hold_cooled_down_recovery(pending.instance_id, pending, until_unix_ms)?;
        }
        Ok(Err((reason, until_unix_ms)))
    }

    /// Workflow #489 AVAIL-1 (item 1): a recovery its cool-down held back while the instance was
    /// unavailable, whose cool-down has ended and whose instance a probe found still unavailable:
    /// admitted as it would have been without the cool-down (every other admission rule as for
    /// every ladder: a scheduling pause, business capacity, a blackout, a ladder that holds or
    /// waits for the instance), its claim queued; a refused admission is recorded as for every
    /// ladder. A preparation's ladder names the probe's preparation, the instance's latest, as the
    /// one it recovers from: B2 would otherwise read the probe's failed preparation as a later one
    /// that superseded the ladder's own and suppress it at its climb. Fix round 1 (item 7a): it is
    /// admitted as a new ladder of the same trigger, with a request id, a causation id and a
    /// holder of its own and its claim's request for them; a ladder suppressed on its key (B3
    /// `queue`) had its claim granted and released under the ids it was admitted with, which
    /// therefore name no second claim.
    pub(super) fn admit_held_recovery(
        &self,
        mut pending: PendingRecoveryLadder,
    ) -> RuntimeHostResult<()> {
        pending.respect_cooldown = false;
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadRecoveryLadderInstance,
        )?
        .get(&pending.instance_id)
        .cloned()
        .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderInstanceMissing))?;
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let causation_id = issuer
            .mint_causation_id()
            .map_err(|_| runtime_identifier_error())?;
        let holder_id = *issuer
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        pending.claim = self.ladder_claim_request(
            &resolved,
            request_id,
            pending.correlation_id,
            causation_id,
            holder_id,
        )?;
        pending.links = pending
            .links
            .with_request_id(request_id)
            .with_causation_id(causation_id);
        pending.request_id = *request_id.transport();
        pending.causation_id = causation_id;
        pending.holder_id = holder_id;
        if pending.trigger.preparation.is_some() {
            let latest = lock(
                &self.recovery_ladders,
                HostLocation::GateRecoveryPreparation,
            )?
            .get(&pending.instance_id)
            .and_then(|window| window.preparation);
            if latest.is_some() {
                pending.trigger.preparation = latest;
            }
        }
        match self.admit_recovery_ladder(pending)? {
            Some(admitted) => self.enqueue_ladder_claim(admitted),
            None => Ok(()),
        }
    }

    /// Workflow #489 AVAIL-1 fix round 2 (item 4): a recovery its cool-down held back with an
    /// unavailable instance is dropped without being taken up (a later suppression replaced it,
    /// the instance left the unavailable instances, or a pause, a fence or an idle stop took the
    /// instance). Its trigger ends in a record: its own `recovery_ladder_suppressed` `cooldown`
    /// once more (info, under the ladder's links, `until_unix_ms` the end it was held to, the
    /// trigger item that matched): the cool-down suppressed it and nothing starts from it. No code,
    /// word or member is added; a held recovery taken up writes `recovery_ladder_started`, and one
    /// whose admission is refused when it is released writes that refusal's own suppression.
    pub(super) fn record_dropped_held_recovery(
        &self,
        pending: &PendingRecoveryLadder,
        until_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        self.append_recovery_ladder_fact(
            pending,
            EventSeverity::Info,
            RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                reason: RecoveryLadderSuppression::Cooldown,
                until_unix_ms,
                rule: pending.trigger.rule.clone(),
            },
        )
    }

    /// Workflow #489 AVAIL-1 fix round 1 (item 3): the end of `instance_id`'s cool-down window in
    /// force now, as an admission reads it (`0` while none was opened).
    pub(super) fn cooldown_window_until(&self, instance_id: InstanceId) -> RuntimeHostResult<u64> {
        Ok(
            lock(&self.recovery_ladders, HostLocation::AdmitRecoveryLadder)?
                .get(&instance_id)
                .map_or(0, |window| window.until_unix_ms),
        )
    }

    /// Workflow #489 AVAIL-1, test builds: opens `instance_id`'s cool-down window until
    /// `until_unix_ms`, as a ladder that got the key would.
    #[cfg(test)]
    pub(super) fn open_cooldown_window_for_test(
        &self,
        instance_id: InstanceId,
        until_unix_ms: u64,
    ) -> RuntimeHostResult<()> {
        lock(
            &self.recovery_ladders,
            HostLocation::OpenRecoveryLadderWindow,
        )?
        .entry(instance_id)
        .or_default()
        .until_unix_ms = until_unix_ms;
        Ok(())
    }

    /// Workflow #369 H-1, P1 (review #716 follow-up): the explicit release `request_id` of the
    /// held key (`token` on `connection_id`) on which a preparation ran that admitted `ladder`.
    /// The release hands the key straight to the ladder's claim (`release_lease_to_claim`: the
    /// claim's own `lease.requested` + `scheduler.queued`, then `lease.transferred`, no grant
    /// of its own), so no claim queued earlier can take the instance first. With no hand-off (a
    /// pause closed the gate since the admission, or a destructive step is open), or for a
    /// ladder that waits in the queue (§3.7, B3), the ladder waits as a claim and the key is
    /// released; a refused hand-off is recorded as a refused queueing is, and the key is
    /// released.
    pub(super) fn release_to_preparation_ladder(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        request_id: RequestId,
        token: &LeaseToken,
        connection_id: ConnectionId,
        ladder: PendingRecoveryLadder,
    ) -> Result<(), RequestFailure> {
        if !ladder.hands_off() {
            self.enqueue_ladder_claim(ladder)
                .map_err(RequestFailure::poison_without_terminal)?;
            return self
                .release_lease(request, request_id, token, connection_id, None)
                .map(|_| ());
        }
        let claim_connection =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::BuildLadderConnection,
                    &error,
                ))
            })?;
        let claim = ladder.claim.clone();
        let instance_alias = ladder.instance_alias.clone();
        let handed = self.release_lease_to_claim(
            request,
            request_id,
            token,
            connection_id,
            HostClaim {
                request: &claim,
                instance_alias: &instance_alias,
                holder_id: ladder.holder_id,
                connection_id: claim_connection,
                kind: ClaimKind::Ladder,
                priority: LeasePriority::High,
                lease_ttl_ms: ladder.claim_ttl_ms(),
            },
            HostClaimWork::RecoveryLadder(Box::new(ladder.clone())),
        );
        match handed {
            Ok(true) => return Ok(()),
            Ok(false) => self
                .enqueue_ladder_claim(ladder)
                .map_err(RequestFailure::poison_without_terminal)?,
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(failure);
            }
            Err(failure) => self
                .append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    ladder.links,
                    None,
                )
                .map_err(RequestFailure::poison_without_terminal)?,
        }
        self.release_lease(request, request_id, token, connection_id, None)
            .map(|_| ())
    }

    /// Workflow #369 H-1: queues an admitted ladder's claim (routine, high, no deadline); the
    /// pump grants it, and its instance's worker climbs it. A refusal to queue is recorded.
    pub(super) fn enqueue_ladder_claim(
        &self,
        pending: PendingRecoveryLadder,
    ) -> RuntimeHostResult<()> {
        let connection_id =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::BuildLadderConnection, &error)
            })?;
        let claim = pending.claim.clone();
        let links = pending.links.clone();
        let instance_alias = pending.instance_alias.clone();
        let holder_id = pending.holder_id;
        let lease_ttl_ms = pending.claim_ttl_ms();
        // Workflow #490 ENTRY-A fix round 1: a claim the queue refuses is a transient obstacle to an
        // entry block's recovery, which keeps it held and tries its admission again. Fix round 2
        // (ruling 7): on a growing interval, its refusal recorded when it first occurs in the
        // block and when its cause changes, none per retry (`hold_refused_entry_recovery`).
        let retry = pending.clone();
        match self.request_ladder_claim(
            HostClaim {
                request: &claim,
                instance_alias: &instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::Ladder,
                priority: LeasePriority::High,
                lease_ttl_ms,
            },
            HostClaimWork::RecoveryLadder(Box::new(pending)),
        ) {
            Ok(()) => Ok(()),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            Err(failure) => {
                if self.hold_refused_entry_recovery(retry, failure.error.code())? {
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::OperationCleanup,
                        RuntimeLifecycleFailure::Host(&failure.error),
                        links,
                        None,
                    )?;
                }
                Ok(())
            }
        }
    }

    /// A ladder's claim requested of its instance's queue (`request_host_claim_work`). Workflow
    /// #490 ENTRY-A fix round 2, test builds: while a test refuses ladder claims, the queue's
    /// refusal of a full queue (`lease_queue_full`) is answered instead, recording nothing, and
    /// counted.
    fn request_ladder_claim(
        &self,
        claim: HostClaim<'_>,
        work: HostClaimWork,
    ) -> Result<(), RequestFailure> {
        #[cfg(test)]
        if self.refuse_ladder_claims_for_test.load(Ordering::Acquire) {
            self.ladder_claims_refused_for_test
                .fetch_add(1, Ordering::AcqRel);
            return Err(RequestFailure::request(
                RuntimeHostError::scheduler(
                    HostLocation::SchedulerAdmission,
                    &actingcommand_scheduler::SchedulerError::QueueFull,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        self.request_host_claim_work(claim, work)
    }

    /// Climbs one ladder on its instance's worker, holding `key`, and releases the key once
    /// whatever the outcome. Only a fatal failure is returned. While it climbs, direction ①
    /// counts none of its instance's records: they are the ladder's own work (§3.4).
    pub(super) fn run_recovery_ladder(
        &self,
        pending: &PendingRecoveryLadder,
        mut key: HostKey,
    ) -> RuntimeHostResult<()> {
        // Workflow #429 R-0b (register §1.238): the ladder shows while it holds the key, over
        // its rungs' runs and restarts, which run on that key; it ends before the key's release.
        let activity = match self.begin_instance_activity(
            pending.instance_id,
            super::instance_activity::ActivityStart::Ladder {
                request_id: key.request.request_id(),
            },
        ) {
            Ok(activity) => activity,
            // A failed begin (fatal) still releases the key once, as every end of the ladder.
            Err(error) => {
                let released = self.release_host_key(&key);
                return Err::<(), _>(error).and(released);
            }
        };
        let marked = lock(
            &self.stability_counter,
            HostLocation::RecoveryStabilityCount,
        )
        .map(|mut counter| counter.set_climbing(pending.instance_id, true));
        let climbed = marked.and_then(|()| self.climb_recovery_ladder(pending, &mut key));
        // Workflow #403: a ladder that ends with its instance still fenced did not prove the
        // close; the instance waits for a person (set before the key is released). Workflow #390
        // DRILL-1: a plan drill tried nothing, so a fence's stage stays as it was.
        let awaited = if pending.plan_drill() {
            Ok(())
        } else {
            self.resource_fence_awaits_person(pending.instance_id)
        };
        let unmarked = lock(
            &self.stability_counter,
            HostLocation::RecoveryStabilityCount,
        )
        .map(|mut counter| counter.set_climbing(pending.instance_id, false));
        drop(activity);
        let released = self.release_host_key(&key);
        climbed.and(awaited).and(unmarked).and(released)
    }

    fn climb_recovery_ladder(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
    ) -> RuntimeHostResult<()> {
        let fence_ladder = pending.trigger.stage == RecoveryTriggerStage::ResourceFence;
        // Workflow #403: a person's passing preparation lifted the fence while its ladder
        // waited: nothing is left to prove.
        if fence_ladder && !self.resource_fenced(pending.instance_id)? {
            return Ok(());
        }
        // Workflow #386 SR-4a3: a claim granted inside a blackout (one that waited for the key
        // when it started) is dropped here, as at its admission.
        if self.recovery_admitted(pending)?.is_some() {
            return Ok(());
        }
        // B2 (§2.2a): a preparation ladder whose preparation a later one superseded.
        if let Some(trigger) = pending.trigger.preparation {
            let current = lock(
                &self.recovery_ladders,
                HostLocation::GateRecoveryPreparation,
            )?
            .get(&pending.instance_id)
            .and_then(|window| window.preparation);
            if preparation_superseded_suppresses(&pending.config.rules, current != Some(trigger)) {
                return self.append_recovery_ladder_fact(
                    pending,
                    EventSeverity::Info,
                    RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                        reason: RecoveryLadderSuppression::PreparationSuperseded,
                        until_unix_ms: 0,
                        rule: pending.trigger.rule.clone(),
                    },
                );
            }
        }
        let now_unix_ms = self.clock.sample()?.unix_ms;
        // B3 `queue`: a ladder admitted behind another is judged against the cool-down again
        // when it gets the key.
        if pending.behind_ladder && pending.respect_cooldown {
            let until_unix_ms = lock(&self.recovery_ladders, HostLocation::AdmitRecoveryLadder)?
                .get(&pending.instance_id)
                .map_or(0, |window| window.until_unix_ms);
            if now_unix_ms < until_unix_ms {
                self.append_recovery_ladder_fact(
                    pending,
                    EventSeverity::Info,
                    RuntimeLifecyclePhase::RecoveryLadderSuppressed {
                        reason: RecoveryLadderSuppression::Cooldown,
                        until_unix_ms,
                        rule: pending.trigger.rule.clone(),
                    },
                )?;
                // Workflow #489 AVAIL-1 (item 1): taken up when the cool-down ends while the
                // instance is unavailable by its device self-check.
                return if pending.drill.is_none() {
                    self.hold_cooled_down_recovery(
                        pending.instance_id,
                        pending.clone(),
                        until_unix_ms,
                    )
                } else {
                    Ok(())
                };
            }
        }
        // B4 `admitted` (Workflow #369 §5.3): only a ladder that got the key opens its window;
        // a plan drill, which acts on nothing, opens none (Workflow #390 DRILL-1).
        if opens_cooldown_window(&pending.config.rules, false) && !pending.plan_drill() {
            lock(
                &self.recovery_ladders,
                HostLocation::OpenRecoveryLadderWindow,
            )?
            .entry(pending.instance_id)
            .or_default()
            .until_unix_ms = now_unix_ms.saturating_add(pending.cooldown_ms);
        }
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadRecoveryLadderInstance,
        )?
        .get(&pending.instance_id)
        .cloned()
        .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderInstanceMissing))?;
        // A ladder without a failed run (a preparation's, a burst's; M387 §3.4) has no failed
        // task identity. Resolve its recovery binding from the configured startup resource
        // through the same hash/containment admission owner. Each eventual run still admits its
        // own material, so a mutable locator cannot carry this identity read across a changed
        // package. A fence's ladder never runs its return-home rung (Workflow #403).
        let mut effective = pending.clone();
        let mut recovery_resolution_error = None;
        if pending.trigger.run_id.is_none()
            && !fence_ladder
            && let Some(startup) = self.startup_package(pending.instance_id)?
        {
            let templates = self.instance_templates(&pending.instance_alias)?;
            match super::contained_task::prepare_contained_task(
                &pending.instance_alias,
                &startup,
                self.execution()?.vision_provider(),
                Instant::now() + Duration::from_millis(startup.response_deadline_ms()),
                &templates,
            ) {
                Ok(prepared) => {
                    if let Some(binding) = startup.recovery() {
                        effective.recovery = Some(binding.clone());
                    } else if let Some(found) =
                        self.ladder_return_home(prepared.game(), prepared.server())?
                    {
                        effective.recovery = Some(found.binding);
                        effective.recovery_configured = Some(ConfiguredReturnHome {
                            failed: PackageIdentity::of(&prepared),
                            package_id: found.package_id,
                        });
                    }
                }
                Err(failure) => {
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::OperationCleanup,
                        RuntimeLifecycleFailure::Host(&failure.error),
                        pending.links.clone(),
                        None,
                    )?;
                    if failure.poison_runtime || failure.error.is_fatal() {
                        return Err(*failure.error);
                    }
                    recovery_resolution_error = Some(failure.error.code());
                }
            }
        }
        let pending = &effective;
        let startup_package = self.has_startup_package(pending.instance_id)?;
        let emulator_control = resolved
            .adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
            .is_some();
        // §4.1: the plan follows the configured rungs; the rungs before the start rung are
        // skipped, every other rung whose prerequisite is missing is skipped for that reason.
        // Workflow #398 RD-4 (model-398 §6.2, §6.6): the rungs are the instance's profile's when
        // it has one, and a start beyond them is as `rules.start_beyond_profile` says: under
        // `exhaust` every rung is before it, under `last_rung` the climb starts at the last one.
        let configured = pending
            .profile
            .as_ref()
            .map_or(&pending.config.rungs, |profile| &profile.rungs);
        let start_rung = pending
            .config
            .start_beyond_profile
            .start_rung(pending.start_rung, configured.len());
        let plan = configured
            .iter()
            .enumerate()
            .map(|(index, rung)| {
                let reason =
                    if index + 1 < start_rung {
                        Some(RecoveryRungSkipReason::BeforeStartRung)
                    } else {
                        match rung.action() {
                            // Workflow #403: the return-home rung never prepares the instance
                            // again, so it cannot prove a fenced instance's close.
                            RecoveryRung::ReturnHome if fence_ladder => {
                                Some(RecoveryRungSkipReason::ResourceFence)
                            }
                            RecoveryRung::ReturnHome => (pending.recovery.is_none()
                                && recovery_resolution_error.is_none())
                            .then_some(RecoveryRungSkipReason::NoRecoveryPackage),
                            RecoveryRung::ApplicationRestart => (!startup_package)
                                .then_some(RecoveryRungSkipReason::NoStartupPackage),
                            RecoveryRung::EmulatorRestart => (!emulator_control)
                                .then_some(RecoveryRungSkipReason::NoEmulatorControl),
                        }
                    };
                (rung, reason)
            })
            .collect::<Vec<_>>();
        let rungs = plan
            .iter()
            .map(|(rung, reason)| RecoveryRungPlan {
                rung: rung.action(),
                state: if reason.is_some() {
                    RecoveryRungState::Skipped
                } else {
                    RecoveryRungState::Pending
                },
                reason: *reason,
            })
            .collect();
        self.append_recovery_ladder_fact(
            pending,
            EventSeverity::Info,
            RuntimeLifecyclePhase::RecoveryLadderStarted {
                trigger: pending.trigger.clone(),
                rungs,
                config_digest: pending.config.digest().to_owned(),
                profile: pending.profile.as_ref().map(|profile| profile.name.clone()),
            },
        )?;
        // #411 B37 (A35-S1; coordinator decision Q2): the distinct rungs executed.
        let mut tried = RungsTried::default();
        // Review L6 (#666): the holding interruption that ended the last rung that ran, if one
        // did; a rung that ran and failed on its own clears it.
        let mut last_interruption = None;
        // The outcome of the last rung that ran and failed, or whose application was not in front
        // (Workflow #437 LADDER-FRONT): what an exhausted climb ends on.
        let mut last_failure = None;
        // #411 B37 (A35-S1, design §2.2, §4.3): the climb's busy hold. A hold runs the climb's
        // own return-home rung again, while the climb has a return-home package it can run.
        let mut busy_hold = BusyHold {
            return_home_deadline_ms: configured
                .iter()
                .find_map(|rung| match rung {
                    RungConfig::ReturnHome {
                        configured_package_deadline_ms,
                    } => Some(*configured_package_deadline_ms),
                    _ => None,
                })
                .filter(|_| {
                    !fence_ladder
                        && pending.recovery.is_some()
                        && recovery_resolution_error.is_none()
                }),
            since_ms: None,
        };
        // #411 A35 (A35-S2, design §4.3): the climb's screen hold, its budget counted from the
        // first "changing" verdict.
        let mut screen_hold = ScreenHold { since_ms: None };
        for (rung_config, skipped) in plan {
            let mut rung = rung_config.action();
            // Workflow #369 H-3: the holding check before every rung (so after every rung run
            // but the last one, whose own failure decides the outcome; review L6).
            if let Some(reason) = self.ladder_hold_interrupted(pending, key)? {
                return self.finish_interrupted_ladder(
                    pending,
                    key,
                    Some(rung),
                    reason,
                    tried.count(),
                );
            }
            // Workflow #490 ENTRY-A fix round 4 (ruling 4): the emulator is restarted at most once
            // in a stretch of entry blocks. A climb a ladder of the stretch already restarted the
            // emulator in does not run that rung: it is recorded skipped (its plan, as a plan
            // drill's, lists it pending), and the climb ends after the application's restart.
            if skipped.is_none() && rung == RecoveryRung::EmulatorRestart && pending.skip_emulator {
                self.append_recovery_rung_finished(
                    pending,
                    rung,
                    RecoveryRungOutcome::Skipped,
                    None,
                    Some(Outcome::new(
                        HostCode::RecoveryRungSkippedEmulatorRestartedInStretch,
                    )),
                    None,
                )?;
                continue;
            }
            // Workflow #386 SR-4a3 (T17b): a rung that would run into a blackout, or that a
            // blackout covers, does not start: the ladder ends with the suppression `blackout`
            // and releases its key (the caller), and is not continued after the blackout. A
            // skipped rung, or a plan drill's, acts on nothing.
            if skipped.is_none()
                && !pending.plan_drill()
                && let Some(blackout) = self.ladder_rung_quiet(pending, rung_config)?
            {
                return self.suppress_ladder_for_blackout(pending, &blackout);
            }
            if let Some(reason) = skipped {
                self.append_recovery_rung_finished(
                    pending,
                    rung,
                    RecoveryRungOutcome::Skipped,
                    None,
                    Some(rung_skip_outcome(reason)),
                    None,
                )?;
                continue;
            }
            // Workflow #390 DRILL-1: a plan drill never acts on the device; the rung it would
            // have run is recorded skipped.
            if pending.plan_drill() {
                self.append_recovery_rung_finished(
                    pending,
                    rung,
                    RecoveryRungOutcome::Skipped,
                    None,
                    Some(rung_skip_outcome(RecoveryRungSkipReason::DrillPlan)),
                    None,
                )?;
                continue;
            }
            let mut attempt = match rung_config {
                RungConfig::ReturnHome {
                    configured_package_deadline_ms,
                } => match recovery_resolution_error {
                    Some(reason) => RungAttempt::Failed {
                        run_id: None,
                        reason,
                    },
                    None => {
                        self.recovery_return_home(pending, *configured_package_deadline_ms, key)?
                    }
                },
                RungConfig::ApplicationRestart {
                    adb_probe_ms,
                    entry_hold_ms,
                } => self.recovery_application_restart(
                    pending,
                    &resolved,
                    (*adb_probe_ms, *entry_hold_ms),
                    key,
                )?,
                // #503 MEM-3 (register §1.573, ruling 6): the instance's stretch of entry blocks
                // notes that one of its ladders restarted the emulator once the rung's Stop is
                // dispatched (`recovery_emulator_restart`), not before.
                RungConfig::EmulatorRestart {
                    stop_bound_ms,
                    start_bound_ms,
                    readiness_window_ms,
                    readiness_backoff_ms,
                    readiness_poll_ms,
                } => self.recovery_emulator_restart(
                    pending,
                    &resolved,
                    &EmulatorRestartBounds {
                        stop_bound_ms: *stop_bound_ms,
                        start_bound_ms: *start_bound_ms,
                        readiness_window_ms: *readiness_window_ms,
                        readiness_backoff_ms,
                        readiness_poll_ms: *readiness_poll_ms,
                    },
                    key,
                )?,
            };
            // #411 B37 (A35-S1): a busy end may run the return-home rung again after a hold;
            // each run's attempt is handled here, until one that is not busy.
            loop {
                if !matches!(
                    attempt,
                    RungAttempt::Skipped { .. } | RungAttempt::SkippedBy { .. }
                ) {
                    tried.note(rung);
                }
                match attempt {
                    RungAttempt::Recovered { run_id } => {
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::Recovered,
                            Some(run_id),
                            None,
                            None,
                        )?;
                        // FG-LOST fix round 1 (the review's M1; `contracts/device-group.md`, "A
                        // switch that keeps failing"): the ladder brought the instance back, so
                        // its series of failed switches ends, before its end is recorded.
                        self.end_switch_failing(pending.instance_id)?;
                        return self.append_recovery_ladder_fact(
                            pending,
                            EventSeverity::Info,
                            RuntimeLifecyclePhase::RecoveryLadderFinished {
                                ladder_result: RecoveryLadderOutcome::Recovered,
                                rungs_tried: tried.count(),
                                outcome: None,
                            },
                        );
                    }
                    RungAttempt::EnvironmentReady { event } => {
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::EnvironmentReady,
                            None,
                            None,
                            Some(event),
                        )?;
                        return self.append_recovery_ladder_fact(
                            pending,
                            EventSeverity::Info,
                            RuntimeLifecyclePhase::RecoveryLadderFinished {
                                ladder_result: RecoveryLadderOutcome::EnvironmentReady,
                                rungs_tried: tried.count(),
                                outcome: None,
                            },
                        );
                    }
                    RungAttempt::Skipped { reason } => {
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::Skipped,
                            None,
                            Some(rung_skip_outcome(reason)),
                            None,
                        )?;
                        break;
                    }
                    // #503 MEM-3 (register §1.573, ruling 5): skipped before its Stop, as ENTRY-A's
                    // skip in a stretch is recorded (no skip reason word), and the climb goes on.
                    // Workflow #437 LADDER-FRONT: so is a return-home rung whose application is not
                    // in front, which a climb that runs no rung after it ends on.
                    RungAttempt::SkippedBy { outcome } => {
                        if outcome.is(HostCode::RecoveryRungSkippedNotInFront) {
                            last_failure = Some(outcome.clone());
                        }
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::Skipped,
                            None,
                            Some(outcome),
                            None,
                        )?;
                        break;
                    }
                    // #503 MEM-3 (rulings 3 and 4): the instance sleeps, handed to the idle
                    // planner; the rung is recorded failed with `recovery_ladder_interrupted`
                    // caused by what held its Start, and the climb ends there as an interrupted
                    // climb (`exhausted` at Warning, no failure of the game; an entry block holds
                    // its recovery again as after any interruption), climbing no further.
                    // FG-LOST fix round 1 (the review's M1; `contracts/device-group.md`, "A
                    // switch that keeps failing"): handed to the idle plan, whose wake runs its
                    // startup package before its next run, the instance's series of failed
                    // switches ends, before the rung's end is recorded.
                    RungAttempt::GateHeld { outcome } => {
                        self.end_switch_failing(pending.instance_id)?;
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::Failed,
                            None,
                            Some(interrupted(outcome.clone())),
                            None,
                        )?;
                        return self.finish_interrupted_ladder_as(
                            pending,
                            outcome,
                            tried.count(),
                            ClimbEnd::Interrupted,
                        );
                    }
                    // UPD-1 (design §5.2 item 2; contracts/emulator-control.md): a rung's package
                    // run that the game's update dialog ended stops the ladder there: an old
                    // client is cured by no restart. The rung is recorded failed with
                    // `recovery_ladder_interrupted` caused by the run's code, and the ladder ends
                    // `exhausted` at Warning without climbing on (no emulator restart). Workflow
                    // #490 ENTRY-A fix round 3 (ruling 4): an entry block's recovery that ended so
                    // is not climbed again in its stretch (`ClimbEnd::UpdateDialog`). #479 PERSON:
                    // so does a page only a person can deal with (`contained_task_person_required`):
                    // no restart cures it, and the screen is left to the person as it is
                    // (`ClimbEnd::PersonRequired`).
                    // MAINT-HOLD (H8): so does a page of a game closed for maintenance
                    // (`contained_task_maintenance`): no restart opens the game before the
                    // maintenance ends (`ClimbEnd::Maintenance`).
                    // A different emulator name not confirmed by a second read refuses this
                    // attempt, not the instance. Do not escalate from an unattempted
                    // application stop to a restart of the emulator.
                    RungAttempt::Failed { run_id, reason }
                        if reason == ApplicationUpdateCode::RunEnded.as_str()
                            || reason == PersonRequiredCode::RunEnded.as_str()
                            || reason == HostCode::EmulatorStateReadFailed.as_str()
                            || reason == MaintenanceCode::RunEnded.as_str() =>
                    {
                        let climb = if reason == HostCode::EmulatorStateReadFailed.as_str() {
                            ClimbEnd::Interrupted
                        } else if reason == PersonRequiredCode::RunEnded.as_str() {
                            ClimbEnd::PersonRequired
                        } else if reason == MaintenanceCode::RunEnded.as_str() {
                            ClimbEnd::Maintenance
                        } else {
                            ClimbEnd::UpdateDialog
                        };
                        self.append_recovery_rung_finished(
                            pending,
                            rung,
                            RecoveryRungOutcome::Failed,
                            run_id,
                            Some(interrupted(rung_reason_outcome(pending, key, reason))),
                            None,
                        )?;
                        return self.finish_interrupted_ladder_as(
                            pending,
                            rung_reason_outcome(pending, key, reason),
                            tried.count(),
                            climb,
                        );
                    }
                    RungAttempt::Failed { run_id, reason } => {
                        last_interruption = is_hold_interruption(reason).then_some(reason);
                        let failure = rung_failure_outcome(pending, key, reason);
                        // #411 A35 (A35-S2, design §2.1, §4.3): a return-home failure of a
                        // listed class is probed before the climb goes on; while the screen
                        // still changes, the ladder holds instead of climbing.
                        let gate = match busy_hold.return_home_deadline_ms {
                            Some(deadline_ms)
                                if rung == RecoveryRung::ReturnHome
                                    && last_interruption.is_none() =>
                            {
                                self.climb_screen_gate(
                                    pending,
                                    key,
                                    &resolved,
                                    (run_id, &failure, deadline_ms),
                                    &mut screen_hold,
                                    tried.count(),
                                )?
                            }
                            _ => ScreenStep::AsToday { interruption: None },
                        };
                        match gate {
                            ScreenStep::AsToday { interruption } => {
                                if interruption.is_some() {
                                    last_interruption = interruption;
                                }
                                last_failure = Some(failure.clone());
                                self.append_recovery_rung_finished(
                                    pending,
                                    rung,
                                    RecoveryRungOutcome::Failed,
                                    run_id,
                                    Some(failure),
                                    None,
                                )?;
                                break;
                            }
                            ScreenStep::Rerun {
                                failure,
                                attempt: rerun,
                            } => {
                                last_failure = Some(failure);
                                attempt = rerun;
                            }
                            ScreenStep::Escalate { failure } => {
                                last_failure = Some(failure);
                                break;
                            }
                            ScreenStep::Ended => return Ok(()),
                        }
                    }
                    // #411 B37 (A35-S1, design §4.3): a busy end is no recovery: the ladder
                    // holds and runs the return-home rung again, or `on_exhausted` decides.
                    RungAttempt::Busy { run_id, busy } => {
                        last_interruption = None;
                        match self.climb_busy_end(
                            pending,
                            key,
                            (rung, run_id, &busy),
                            &mut busy_hold,
                            tried.count(),
                        )? {
                            BusyStep::Rerun {
                                failure,
                                attempt: rerun,
                            } => {
                                last_failure = Some(failure);
                                rung = RecoveryRung::ReturnHome;
                                attempt = rerun;
                            }
                            BusyStep::Escalate { failure } => {
                                last_failure = Some(failure);
                                break;
                            }
                            BusyStep::Ended => return Ok(()),
                        }
                    }
                }
            }
        }
        // Review L6 (#666), §5.10: after the last rung the climb is exhausted at Error when the
        // rungs that ran failed on their own, whatever holds at this moment; it ends at Warning
        // only when the last rung that ran was itself ended by a holding interruption.
        if let Some(reason) = last_interruption {
            return self.finish_interrupted_ladder(pending, key, None, reason, tried.count());
        }
        // Workflow #390 DRILL-1: a plan drill's climb tried no rung; it ends `planned`, no
        // failure.
        if pending.plan_drill() {
            return self.append_recovery_ladder_fact(
                pending,
                EventSeverity::Info,
                RuntimeLifecyclePhase::RecoveryLadderFinished {
                    ladder_result: RecoveryLadderOutcome::Planned,
                    rungs_tried: tried.count(),
                    outcome: None,
                },
            );
        }
        // Ledger revision 3: the exhausted climb's outcome (category error) carries as its cause the
        // outcome of the last rung that failed or (Workflow #437 LADDER-FRONT) was skipped because
        // the application was not in front; none when every rung was skipped for another reason.
        let exhausted = Outcome::new(HostCode::RecoveryLadderExhausted);
        self.append_recovery_ladder_fact(
            pending,
            ladder_exhausted_severity(false),
            RuntimeLifecyclePhase::RecoveryLadderFinished {
                ladder_result: RecoveryLadderOutcome::Exhausted,
                rungs_tried: tried.count(),
                outcome: Some(match last_failure {
                    Some(failure) => exhausted.caused_by(failure),
                    None => exhausted,
                }),
            },
        )
    }

    /// Workflow #369 H-3 (ruling Q8): the holding check, by the rules that stay in code (§2.2b):
    /// with shutdown requested the reason is `recovery_ladder_shutdown_requested`; a ladder that
    /// no longer holds its key (in practice only shutdown) has lost it
    /// (`recovery_ladder_key_lost`; review L3); while holding, an admission that is stopping (a
    /// shutdown accepted after the first read; the install drain until Workflow #434 LAB-6S4a) is
    /// `recovery_ladder_drain_requested`, and a scheduling pause or a capacity refusal (the two
    /// parts of `recovery_gate_open`) is `recovery_admission_denied`.
    fn ladder_hold_interrupted(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
    ) -> RuntimeHostResult<Option<&'static str>> {
        Ok(self
            .ladder_hold_invariant(pending, key)?
            .map(LadderInvariant::interruption))
    }

    /// The holding check's rule (`ladder_hold_interrupted`): the first rule of §2.2b that stops
    /// the ladder now, before it is spelled as an interruption.
    fn ladder_hold_invariant(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
    ) -> RuntimeHostResult<Option<LadderInvariant>> {
        let mut facts = LadderFacts {
            shutdown: self.fatal.is_shutdown_requested(),
            ..LadderFacts::PASSING
        };
        if ladder_invariants(&facts).is_none() {
            facts.holds_key = self.holds_key(key)?;
        }
        if ladder_invariants(&facts).is_none() {
            facts.draining = self.lifecycle_draining()?;
        }
        if ladder_invariants(&facts).is_none() {
            self.recovery_gate_open(pending, &mut facts)?;
        }
        // Workflow #398 RD-2, A9: a handset that left `device` interrupts the climb.
        if ladder_invariants(&facts).is_none() {
            facts.device_linked = self.device_link_hold(pending.instance_id)?.is_none();
        }
        Ok(ladder_invariants(&facts))
    }

    /// #480 PG-2b (`contracts/scheduling-pause.md`, "The dispatch gate"; board #480: a pause a
    /// person asked for stands, and the Runtime starts nothing after it): the holding check a rung
    /// makes just before a step that would act on the game where no check came right before it:
    /// the application rung's first step that stops something (fix round 1, item 3: on a member of
    /// a device group of several the stop of the other members, else the stop of the assigned
    /// application), each rung's startup package run (before its `startup_package_scheduled`), and
    /// (Workflow #437 LADDER-FRONT, 0.12.205) the return-home package's run after the read of what
    /// is in front (`return_home_kept_back`).
    /// An interruption ends the rung as an interrupted Stop or Start of the emulator rung ends it:
    /// `RungAttempt::Failed` with the interruption's reason and no run, which the climb records as
    /// the rung failed with `recovery_ladder_interrupted` and then ends at its next holding check
    /// (`finish_interrupted_ladder`), no error point. With `owes_startup` (the rung took the
    /// application down or brought the emulator up and has not run its startup package), a pause
    /// that interrupts it hands that run off (`rung_hold_interrupted`). Otherwise nothing is
    /// recorded here, so a ladder that nothing interrupts records what it recorded before.
    fn rung_step_interrupted(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
        owes_startup: bool,
    ) -> RuntimeHostResult<Option<RungAttempt>> {
        #[cfg(test)]
        self.before_rung_step_check_for_test()?;
        Ok(self
            .rung_hold_interrupted(pending, key, owes_startup)?
            .map(|reason| RungAttempt::Failed {
                run_id: None,
                reason,
            }))
    }

    /// #480 PG-2b fix round 1 (the coordinator's ruling, item 4: an interrupted rung owes the
    /// startup run, by the existing way): the holding check (`ladder_hold_interrupted`) of a rung
    /// that, with `owes_startup`, has taken the application down (the application rung after its
    /// stop) or brought the emulator up (the emulator rung after its Start: every readiness
    /// attempt and poll, and the check before its startup run) and not yet run its startup package.
    /// A scheduling pause that interrupts it there (`LadderInvariant::Paused`) leaves the startup
    /// run owed, and the rung hands it off as an emulator start under a pause hands off its own
    /// (`hand_off_startup_package` behind a closed gate): its scheduling intent
    /// (`startup_package_scheduled` under the ladder's links), its claim queued as a routine entry
    /// the pause holds back (`schedule_startup_package`, which first cancels one still queued for
    /// the instance), and the claim kept in `host.idle_state` while the ladder still holds the key
    /// (`keep_startup_package`), so a restart before the resume queues it again. The ladder's one
    /// release hands nothing on to it while the pause holds; after the resume it is granted as
    /// queued. Any other interruption, a check without `owes_startup` (nothing stopped yet; the
    /// emulator rung between its Stop and its Start, which leaves the emulator stopped, where a
    /// startup run is meaningless, as an emulator stop cancels one: `end_emulator_control_hold`),
    /// and an instance without a startup package, hands nothing off.
    fn rung_hold_interrupted(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
        owes_startup: bool,
    ) -> RuntimeHostResult<Option<&'static str>> {
        let invariant = self.ladder_hold_invariant(pending, key)?;
        if owes_startup && invariant == Some(LadderInvariant::Paused) {
            self.hand_off_owed_startup_run(pending)?;
        }
        Ok(invariant.map(LadderInvariant::interruption))
    }

    /// #480 PG-2b fix round 1: the hand-off of `rung_hold_interrupted`, on the ladder's worker
    /// while the ladder holds its key. A failure that poisons the Runtime is fatal.
    fn hand_off_owed_startup_run(&self, pending: &PendingRecoveryLadder) -> RuntimeHostResult<()> {
        let resolved = self
            .resolve_instance(&pending.instance_alias)
            .map_err(owed_startup_failure)?;
        let Some(owed) = self
            .prepare_startup_package(&resolved, pending.links.clone(), pending.request_id)
            .map_err(owed_startup_failure)?
        else {
            return Ok(());
        };
        self.schedule_startup_package(Some(owed))
            .map_err(owed_startup_failure)?;
        self.keep_startup_package(pending.instance_id, &pending.instance_alias)
    }

    /// #480 PG-2b fix round 1 (the review's second must-fix): the holding check right before the
    /// settle gate runs the return-home rung again after its probe (`climb_screen_gate`: settled
    /// on a recheck, or an entry page shown), as the busy hold's rerun has its hold's last check
    /// right before it. An interruption ends the climb as one during the hold does: the
    /// return-home rung it was about to run recorded failed with it, the ladder `exhausted` at
    /// warning (`finish_interrupted_ladder`), no error point; `true` when it ended.
    fn settle_rerun_interrupted(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
        rungs_tried: u8,
    ) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        self.before_rung_step_check_for_test()?;
        let Some(interruption) = self.ladder_hold_interrupted(pending, key)? else {
            return Ok(false);
        };
        self.finish_interrupted_ladder(
            pending,
            key,
            Some(RecoveryRung::ReturnHome),
            interruption,
            rungs_tried,
        )?;
        Ok(true)
    }

    /// #480 PG-2b, test builds: runs, once, the hook a test set for the next holding check a rung
    /// makes before a step that acts on the game where no check came right before it
    /// (`rung_step_interrupted`; fix round 1: and the settle gate's rerun,
    /// `settle_rerun_interrupted`), on the ladder's worker, which holds the ladder's key.
    #[cfg(test)]
    fn before_rung_step_check_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.rung_step_check_hook_for_test,
            HostLocation::GateRecoveryPause,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// Workflow #369 H-3 (ruling Q8; review L-7): an interrupted climb records the current rung
    /// (if one was about to start) `failed` with the interruption, then
    /// `recovery_ladder_finished` `exhausted` at Warning: no error point (§2.2b A8). The key is
    /// released once by the caller.
    fn finish_interrupted_ladder(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
        rung: Option<RecoveryRung>,
        reason: &'static str,
        rungs_tried: u8,
    ) -> RuntimeHostResult<()> {
        if let Some(rung) = rung {
            self.append_recovery_rung_finished(
                pending,
                rung,
                RecoveryRungOutcome::Failed,
                None,
                Some(rung_failure_outcome(pending, key, reason)),
                None,
            )?;
        }
        // Workflow #490 ENTRY-A fix round 2: an interruption is no failure of an entry block's
        // recovery, which is held again (fix round 3: as a later climb of its stretch).
        self.finish_interrupted_ladder_as(
            pending,
            rung_reason_outcome(pending, key, reason),
            rungs_tried,
            ClimbEnd::Interrupted,
        )
    }

    /// The end of an interrupted climb (`finish_interrupted_ladder`), its rung recorded already:
    /// `recovery_ladder_finished` `exhausted` at Warning, whose outcome (ledger revision 3,
    /// category warning) carries the interruption's outcome `cause` (the rung's reason as
    /// `rung_reason_outcome` builds it) as its cause; `climb` says what ended it for an entry block
    /// (Workflow #490 ENTRY-A fix round 3: a holding interruption, or the game's update dialog,
    /// after which the block's ladder is not climbed again in its stretch). Fix round 4: it takes
    /// the outcome, not the reason's spelling (the outcome guard's G2).
    fn finish_interrupted_ladder_as(
        &self,
        pending: &PendingRecoveryLadder,
        cause: Outcome,
        rungs_tried: u8,
        climb: ClimbEnd,
    ) -> RuntimeHostResult<()> {
        self.append_ladder_fact_as(
            pending,
            ladder_exhausted_severity(true),
            RuntimeLifecyclePhase::RecoveryLadderFinished {
                ladder_result: RecoveryLadderOutcome::Exhausted,
                rungs_tried,
                outcome: Some(interrupted(cause)),
            },
            climb,
        )
    }

    /// Q-5: a renewal the ladder could not make fails the step with the renewal's own refusal
    /// (`lease_expired`, `lease_missing`); the next holding check ends the climb. LADDER-RENEW: so
    /// does any other refusal by the scheduler, whatever its severity (`ladder_renewal_refusal`):
    /// the step fails with its code and the Runtime does not latch. When the ladder still holds
    /// its key, a failed rung is climbed past, and a hold, a recheck's probe or a rerun ends the
    /// climb as its caller says. A length the scheduler would refuse as too short is never asked
    /// for: `renew_host_key` makes it the shortest one the scheduler takes.
    fn ladder_step_renewal(
        &self,
        key: &mut HostKey,
        lease_ttl_ms: u64,
    ) -> RuntimeHostResult<Option<RungAttempt>> {
        match self
            .renew_host_key(key, lease_ttl_ms)
            .map_err(ladder_renewal_refusal)
        {
            Ok(()) => Ok(None),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                Err(*failure.error)
            }
            Err(failure) => Ok(Some(RungAttempt::Failed {
                run_id: None,
                reason: failure.error.code(),
            })),
        }
    }

    /// #411 B37 (A35-S1, design §2.2, §4.3; coordinator decisions Q1 to Q3): a rung's package
    /// run that completed on a mapping its package marks `busy`. The rung is recorded `failed`
    /// with `recovery_rung_busy_outcome`: it did not recover the instance. While the climb has a
    /// return-home package (`hold`) and has held less than `busy.outcome.max_wait_ms` since its
    /// first busy end, the ladder holds `busy.outcome.recheck_ms`, no longer than what is left
    /// (`ladder_hold_until`), and runs the return-home rung again (`Rerun`). At the limit
    /// `busy.outcome.on_exhausted` decides: `stop` ends the ladder `exhausted` with
    /// `recovery_ladder_hold_exhausted` and no restart (`Ended`), `escalate` goes on to the next
    /// rung (`Escalate`); a climb without a return-home package goes on as under `escalate`. A
    /// holding interruption during the hold ends the climb as at every rung boundary, the
    /// return-home rung it was about to run recorded failed with it (`Ended`).
    fn climb_busy_end(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
        (rung, run_id, busy): (RecoveryRung, RunId, &BusyEnd),
        hold: &mut BusyHold,
        rungs_tried: u8,
    ) -> RuntimeHostResult<BusyStep> {
        let config = pending.config.busy.outcome;
        // Read before the busy record is written, so a hold's end counts from before it.
        let now_ms = self.monotonic_ms()?;
        let held_ms = now_ms.saturating_sub(*hold.since_ms.get_or_insert(now_ms));
        let rerun = hold
            .return_home_deadline_ms
            .filter(|_| held_ms < config.max_wait_ms)
            .map(|deadline_ms| {
                (
                    deadline_ms,
                    config.recheck_ms.min(config.max_wait_ms - held_ms),
                )
            });
        let failure = busy_rung_outcome(
            busy,
            held_ms,
            config.max_wait_ms,
            rerun.map(|(_, wait_ms)| wait_ms),
        );
        self.append_recovery_rung_finished(
            pending,
            rung,
            RecoveryRungOutcome::Failed,
            Some(run_id),
            Some(failure.clone()),
            None,
        )?;
        let Some((deadline_ms, wait_ms)) = rerun else {
            if hold.return_home_deadline_ms.is_some() && config.on_exhausted == OnExhausted::Stop {
                self.append_recovery_ladder_fact(
                    pending,
                    EventSeverity::Warning,
                    RuntimeLifecyclePhase::RecoveryLadderFinished {
                        ladder_result: RecoveryLadderOutcome::Exhausted,
                        rungs_tried,
                        outcome: Some(
                            Outcome::new(HostCode::RecoveryLadderHoldExhausted)
                                .held_ms(held_ms)
                                .limit_ms(config.max_wait_ms)
                                .caused_by(failure),
                        ),
                    },
                )?;
                return Ok(BusyStep::Ended);
            }
            return Ok(BusyStep::Escalate { failure });
        };
        // #411 A35-S5: the status shows the hold while it waits (kind, time held, limit).
        let shown = super::ladder_busy_hold::LadderBusyHoldState::new(
            actingcommand_contract::LadderBusyHoldKind::BusyOutcome,
            now_ms.saturating_sub(held_ms),
            config.max_wait_ms,
        );
        if let Some(reason) = self.show_ladder_busy_hold(pending.instance_id, shown, || {
            self.ladder_hold_until(pending, key, now_ms.saturating_add(wait_ms))
        })? {
            self.finish_interrupted_ladder(
                pending,
                key,
                Some(RecoveryRung::ReturnHome),
                reason,
                rungs_tried,
            )?;
            return Ok(BusyStep::Ended);
        }
        if self.ladder_rerun_suppressed(pending, deadline_ms)? {
            return Ok(BusyStep::Ended);
        }
        let attempt = self.recovery_return_home(pending, deadline_ms, key)?;
        Ok(BusyStep::Rerun { failure, attempt })
    }

    /// #411 B37 (A35-S1, design §4.3): the ladder holds its key, doing nothing, until `until_ms`
    /// on the Runtime clock (HOST-I2), as `await_recovery_retry`'s wait does. The key is renewed
    /// first to what is left plus `hold.margin_ms` (`ladder_step_renewal`); then the ladder makes
    /// its holding check (`ladder_hold_interrupted`) every `busy.poll_ms` and reads the clock
    /// when it wakes. `Some(reason)` ends the hold: a holding interruption (shutdown, an install
    /// drain, a scheduling pause, a capacity refusal, a lost key or device link) or a renewal the
    /// scheduler refused. S2's screen hold shares it.
    fn ladder_hold_until(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
        until_ms: u64,
    ) -> RuntimeHostResult<Option<&'static str>> {
        let left_ms = until_ms.saturating_sub(self.monotonic_ms()?);
        if let Some(RungAttempt::Failed { reason, .. }) =
            self.ladder_step_renewal(key, left_ms.saturating_add(pending.config.hold.margin_ms))?
        {
            return Ok(Some(reason));
        }
        let poll = Duration::from_millis(pending.config.busy.poll_ms);
        loop {
            if let Some(reason) = self.ladder_hold_interrupted(pending, key)? {
                return Ok(Some(reason));
            }
            let now_ms = self.monotonic_ms()?;
            if now_ms >= until_ms {
                return Ok(None);
            }
            thread::sleep(poll.min(Duration::from_millis(until_ms - now_ms)));
        }
    }

    /// #411 A35 (A35-S2, design §2.1, §4.3; decision Q8 of 2026-10-21: the colour-digest
    /// distance): the settle gate after a return-home failure (`run_id`, and `failure`, the
    /// outcome of its code). A failure whose ladder class `busy.screen.classes` does not list
    /// goes on as before (`AsToday`); so does one whose first probe finds the screen settled or
    /// cannot be made (a refused capture is recorded by the capture path), and one that meets a
    /// holding interruption or a refused renewal before its first probe: the climb then ends at
    /// its next holding check, or, the refusal having left the ladder its key (LADDER-RENEW), goes
    /// on. On a changing screen the rung is recorded `failed` with
    /// `recovery_rung_screen_changing`, caused by `failure`. While the climb has held less than
    /// `busy.screen.max_wait_ms` since its first "changing" verdict, the ladder holds
    /// `busy.screen.recheck_ms`, no longer than what is left (S1's hold,
    /// `ladder_hold_until`), and probes again: settled, it runs the return-home rung again with
    /// `deadline_ms` (`Rerun`); changing, it first compares the probe's last frame with the pages
    /// the return-home package recognises at its entry (#411 A56, LADDER-ANY:
    /// `return_home_entry_shown`) and runs the rung again when the frame shows one (`Rerun`),
    /// else it holds again; a probe that cannot be made goes on to the next rung (`Escalate`).
    /// The first probe makes no comparison: the run that just failed saw that screen. At the
    /// limit `busy.screen.on_exhausted` decides: `stop` ends
    /// the ladder `exhausted` with `recovery_ladder_hold_exhausted` and no restart (`Ended`),
    /// `escalate` goes on to the next rung (`Escalate`). A holding interruption during a hold,
    /// or a renewal refused before a later probe or before an entry page's rerun (renewed to
    /// `hold.margin_ms` after the comparison), ends the climb as at every rung boundary, the
    /// return-home rung recorded failed with it (`Ended`). #480 PG-2b fix round 1: so does a
    /// holding interruption found by the check right before either rerun
    /// (`settle_rerun_interrupted`), after the probe and its comparison.
    fn climb_screen_gate(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
        resolved: &RegisteredInstance,
        (run_id, failure, deadline_ms): (Option<RunId>, &Outcome, u64),
        hold: &mut ScreenHold,
        rungs_tried: u8,
    ) -> RuntimeHostResult<ScreenStep> {
        let config = &pending.config.busy_screen;
        if !ladder_class_of(failure.code().as_str())
            .is_some_and(|class| config.classes.contains(&class))
        {
            return Ok(ScreenStep::AsToday { interruption: None });
        }
        // The probe runs between rung runs, on the ladder's key: the holding check first.
        if let Some(interruption) = self.ladder_hold_interrupted(pending, key)? {
            return Ok(ScreenStep::AsToday {
                interruption: Some(interruption),
            });
        }
        // The last `recovery_rung_screen_changing` recorded, once the ladder has held.
        let mut held: Option<Outcome> = None;
        loop {
            let probe = self.probe_screen(pending, resolved, key)?;
            let (count, score_milli) = match (probe, held.take()) {
                (
                    ScreenProbe::Changing {
                        count,
                        score_milli,
                        frame,
                    },
                    held_failure,
                ) => {
                    // #411 A56 (P10; Friday review item 8): on a recheck, a frame that shows a
                    // page of the return-home package's entry runs that package again, whether
                    // or not the screen still changes (an animated page it knows is no loading).
                    if let Some(failure) = held_failure
                        && self.return_home_entry_shown(pending, &frame)?
                    {
                        if self.ladder_rerun_suppressed(pending, deadline_ms)? {
                            return Ok(ScreenStep::Ended);
                        }
                        // The comparison spent part of what the probe's renewal left: the key is
                        // renewed to `hold.margin_ms` before the rerun prepares its package, and a
                        // refused renewal ends the climb as one refused before a probe does.
                        if let Some(RungAttempt::Failed { reason, .. }) =
                            self.ladder_step_renewal(key, pending.config.hold.margin_ms)?
                        {
                            self.finish_interrupted_ladder(
                                pending,
                                key,
                                Some(RecoveryRung::ReturnHome),
                                reason,
                                rungs_tried,
                            )?;
                            return Ok(ScreenStep::Ended);
                        }
                        // #480 PG-2b fix round 1: the holding check right before the rerun.
                        if self.settle_rerun_interrupted(pending, key, rungs_tried)? {
                            return Ok(ScreenStep::Ended);
                        }
                        let attempt = self.recovery_return_home(pending, deadline_ms, key)?;
                        return Ok(ScreenStep::Rerun { failure, attempt });
                    }
                    (count, score_milli)
                }
                (ScreenProbe::Refused { interruption }, None) => {
                    return Ok(ScreenStep::AsToday {
                        interruption: Some(interruption),
                    });
                }
                (ScreenProbe::Refused { interruption }, Some(_)) => {
                    self.finish_interrupted_ladder(
                        pending,
                        key,
                        Some(RecoveryRung::ReturnHome),
                        interruption,
                        rungs_tried,
                    )?;
                    return Ok(ScreenStep::Ended);
                }
                (ScreenProbe::Settled | ScreenProbe::Unavailable, None) => {
                    return Ok(ScreenStep::AsToday { interruption: None });
                }
                (ScreenProbe::Settled, Some(failure)) => {
                    if self.ladder_rerun_suppressed(pending, deadline_ms)? {
                        return Ok(ScreenStep::Ended);
                    }
                    // #480 PG-2b fix round 1: the holding check right before the rerun.
                    if self.settle_rerun_interrupted(pending, key, rungs_tried)? {
                        return Ok(ScreenStep::Ended);
                    }
                    let attempt = self.recovery_return_home(pending, deadline_ms, key)?;
                    return Ok(ScreenStep::Rerun { failure, attempt });
                }
                (ScreenProbe::Unavailable, Some(failure)) => {
                    return Ok(ScreenStep::Escalate { failure });
                }
            };
            // Read before the record is written, so a hold's end counts from before it.
            let now_ms = self.monotonic_ms()?;
            let held_ms = now_ms.saturating_sub(*hold.since_ms.get_or_insert(now_ms));
            let wait_ms = (held_ms < config.max_wait_ms)
                .then(|| config.recheck_ms.min(config.max_wait_ms - held_ms));
            let changing =
                screen_changing_outcome((count, score_milli), held_ms, config.max_wait_ms, wait_ms)
                    .caused_by(failure.clone());
            self.append_recovery_rung_finished(
                pending,
                RecoveryRung::ReturnHome,
                RecoveryRungOutcome::Failed,
                run_id,
                Some(changing.clone()),
                None,
            )?;
            let Some(wait_ms) = wait_ms else {
                if config.on_exhausted == OnExhausted::Stop {
                    self.append_recovery_ladder_fact(
                        pending,
                        EventSeverity::Warning,
                        RuntimeLifecyclePhase::RecoveryLadderFinished {
                            ladder_result: RecoveryLadderOutcome::Exhausted,
                            rungs_tried,
                            outcome: Some(
                                Outcome::new(HostCode::RecoveryLadderHoldExhausted)
                                    .held_ms(held_ms)
                                    .limit_ms(config.max_wait_ms)
                                    .caused_by(changing),
                            ),
                        },
                    )?;
                    return Ok(ScreenStep::Ended);
                }
                return Ok(ScreenStep::Escalate { failure: changing });
            };
            if let Some(interruption) =
                self.ladder_hold_until(pending, key, now_ms.saturating_add(wait_ms))?
            {
                self.finish_interrupted_ladder(
                    pending,
                    key,
                    Some(RecoveryRung::ReturnHome),
                    interruption,
                    rungs_tried,
                )?;
                return Ok(ScreenStep::Ended);
            }
            held = Some(changing);
        }
    }

    /// #411 A35 (A35-S2, design §4.3 "the probe"; decision Q8): `busy.screen.probe_frames`
    /// read-only frames of the ladder's instance, `probe_interval_ms` apart, as one keyless
    /// observation transaction (`capture_readonly_transaction`: an observer's frames, #411 A49,
    /// the admission lock taken per frame), under one host-minted `ObserveReadonly` request with
    /// the ladder's causation id (`command.received` / `command.validated`, the pattern of
    /// `stop_assigned_application`). Each frame is an ordinary read-only capture with its own
    /// records, and carries its frame-change digest in memory. The key is renewed first to the
    /// probe's span plus `hold.margin_ms`; a refused renewal is `Refused`, the probe not made. Two
    /// consecutive frames are unchanged when the Runtime's one frame-change measure between them
    /// (`frame_change_milli`, #411 B12) is at most `busy.screen.change_max_milli`, B12's own
    /// comparison. A capture that fails or is refused makes the probe `Unavailable` (the capture
    /// path recorded why; a refusal that left no record is recorded here), whatever the device
    /// severity of its error: only a failure that poisons the Runtime is returned. So does a pair
    /// of frames the measure cannot compare, recorded here as `capture_frame_invalid` caused by
    /// the measure's refusal.
    fn probe_screen(
        &self,
        pending: &PendingRecoveryLadder,
        resolved: &RegisteredInstance,
        key: &mut HostKey,
    ) -> RuntimeHostResult<ScreenProbe> {
        let config = &pending.config.busy_screen;
        let earlier = u64::try_from(config.probe.frames().saturating_sub(1)).unwrap_or(u64::MAX);
        let span_ms = config.probe.interval_ms().saturating_mul(earlier);
        if let Some(RungAttempt::Failed { reason, .. }) =
            self.ladder_step_renewal(key, span_ms.saturating_add(pending.config.hold.margin_ms))?
        {
            return Ok(ScreenProbe::Refused {
                interruption: reason,
            });
        }
        let instance_alias = resolved.instance_alias.as_str();
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let correlation_id = issuer
            .mint_correlation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let message = RuntimeRequest::new(
            request_id,
            correlation_id,
            Some(pending.causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::ObserveReadonly {
                instance_alias: instance_alias.to_owned(),
            },
        )
        .map_err(|_| ladder_invariant(HostCode::SyntheticRequestInvalid))?;
        let validated = message
            .validate()
            .map_err(|_| ladder_invariant(HostCode::SyntheticRequestInvalid))?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
        let action = EventAction::RuntimeReadonlyObserve;
        for payload in [
            CommandPayloadDraft::received(action, AuditInput::new()),
            CommandPayloadDraft::validated(
                action,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        ] {
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links.clone(),
                payload,
            )?;
        }
        let (digests, last) = match self.capture_readonly_transaction(
            &validated,
            instance_alias,
            pending.instance_id,
            config.probe,
        ) {
            // #411 A56: the last frame is kept for a recheck's comparison with the return-home
            // package's entry pages.
            Ok((samples, current)) => (
                samples
                    .into_iter()
                    .map(|frame| frame.change_digest)
                    .chain(std::iter::once(current.change_digest))
                    .collect::<Vec<ColorDigest>>(),
                ProbeFrame {
                    observation: current.observation,
                    links: current.links,
                    producer_geometry: current.producer_geometry,
                },
            ),
            // Only a failure that poisons the Runtime ends the climb, as it ends a read-only
            // observe request. A capture error of fatal device severity is fatal to its frame,
            // not to the Runtime (the observe request answers it `failed`, the Runtime healthy):
            // the probe could not be made, and the climb goes on (design §4.3, S2 T5).
            Err(failure) if failure.poison_runtime => return Err(*failure.error),
            Err(failure) => {
                // The capture path recorded why with its terminal record; a refusal that left
                // none is recorded here.
                if failure.terminal.is_none() {
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::OperationCleanup,
                        RuntimeLifecycleFailure::Host(&failure.error),
                        links,
                        None,
                    )?;
                }
                return Ok(ScreenProbe::Unavailable);
            }
        };
        let mut score_milli = 0;
        for (previous, current) in digests.iter().zip(digests.iter().skip(1)) {
            match frame_change_milli(previous, current) {
                Ok(milli) => score_milli = score_milli.max(milli),
                Err(refused) => {
                    let invalid = RuntimeHostError::request(
                        SharedCode::CaptureFrameInvalid,
                        LADDER_OPERATION,
                        RuntimeErrorCode::CaptureFailed,
                    )
                    .with_caused_by(Outcome::new(refused.code().code()));
                    self.append_lifecycle_failure(
                        RuntimeLifecycleFailureStage::OperationCleanup,
                        RuntimeLifecycleFailure::Host(&invalid),
                        links,
                        None,
                    )?;
                    return Ok(ScreenProbe::Unavailable);
                }
            }
        }
        Ok(if score_milli <= config.change_max_milli {
            ScreenProbe::Settled
        } else {
            ScreenProbe::Changing {
                count: digests.len(),
                score_milli,
                frame: Box::new(last),
            }
        })
    }

    /// #411 A56 (P10; Friday review item 8; #411 comment 6355995369, fix 1): whether `frame`, the
    /// last frame of a recheck's changing probe, shows a page the return-home package's run
    /// recognises at its entry: a page of its entry (its declared `entry_page`, one page or an
    /// entry page set; a `linear_steps` package's first step page), or, LADDER-ANY (the
    /// coordinator's ruling of 12-10), for a page-graph package whose `entry_page` is `any` and
    /// whose run looks before it acts, the one page of the package its first wait for any page
    /// would take, recognised as the package recognises its pages: the climb's return-home package
    /// (the one its rung runs) admitted again, the frame read back from its artifact, as a Lab
    /// operation reads its frames, and compared through the display adapter's frame gate under the
    /// game's declaration (`PreparedContainedTask::entry_pages_on_frame`). A package whose run
    /// recognises no page before it acts (a `linear_steps` package whose first step starts from
    /// `any`, a page-graph application entry) or has no entry to recognise (a page-graph package
    /// without `entry_page`) shows none, and no frame is read
    /// (`PreparedContainedTask::recognises_entry_on_frame`). A comparison that cannot be made (the
    /// package not admitted, the game's standard-pack root refused, the frame unreadable, refused
    /// by the gate or not evaluated) is recorded under the frame's links and shows none, so the
    /// hold goes on as before; only a failure that poisons the Runtime is returned.
    fn return_home_entry_shown(
        &self,
        pending: &PendingRecoveryLadder,
        frame: &ProbeFrame,
    ) -> RuntimeHostResult<bool> {
        let not_compared = |failure: RequestFailure| -> RuntimeHostResult<bool> {
            if failure.poison_runtime || failure.error.is_fatal() {
                return Err(*failure.error);
            }
            self.append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&failure.error),
                frame.links.clone(),
                None,
            )?;
            Ok(false)
        };
        let binding = pending
            .recovery
            .as_ref()
            .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderRecoveryPackageMissing))?;
        let request = match ContainedTaskRequest::new(binding.package_path()) {
            Ok(request) => request,
            Err(error) => {
                return not_compared(RequestFailure::request(
                    RuntimeHostError::relayed_request(
                        error.code().as_str(),
                        LADDER_OPERATION.as_str(),
                        RuntimeErrorCode::InvalidRequest,
                    ),
                    RuntimeReceiptState::Failed,
                    None,
                ));
            }
        };
        let templates = self.instance_templates(&pending.instance_alias)?;
        let prepared = match super::contained_task::prepare_contained_task(
            &pending.instance_alias,
            &request,
            self.execution()?.vision_provider(),
            Instant::now() + Duration::from_millis(request.response_deadline_ms()),
            &templates,
        ) {
            Ok(prepared) => prepared,
            Err(failure) => return not_compared(failure),
        };
        if !prepared.recognises_entry_on_frame() {
            return Ok(false);
        }
        // Workflow #392 DA-2b-B: the frame is compared under the declaration a run of the
        // instance maps under: the game's, else the instance's own rule (fix round 1: settled in
        // the one place every run's preparation settles it).
        let layout = match self.prepare_run_interrupts(&pending.instance_alias, &prepared) {
            Ok(standard_pack) => match standard_pack.display_calibration {
                None => standard_pack.display_layout,
                // Workflow #522 (section 15): under a rule by `calibrated`, the factor stored for
                // the frame's shape; the comparison measures none, and without one is not made.
                Some(calibration) => {
                    match self.probe_frame_layout(pending, &prepared, calibration.rule, frame) {
                        Ok(layout) => layout,
                        Err(error) => {
                            return not_compared(RequestFailure::request(
                                error,
                                RuntimeReceiptState::Failed,
                                None,
                            ));
                        }
                    }
                }
            },
            Err(failure) => return not_compared(failure),
        };
        let png = match read_projected_verified(self.artifacts.root(), frame.observation.artifact())
        {
            Ok(png) => png,
            Err(error) => {
                return not_compared(super::online_observation::observation_artifact_failure(
                    error,
                ));
            }
        };
        let backend =
            super::lab_operation::capture_backend_name(frame.observation.capture_backend());
        let Ok(decoded) = Frame::from_png(png, backend) else {
            return not_compared(RequestFailure::request(
                RuntimeHostError::request(
                    SharedCode::CaptureFrameInvalid,
                    LADDER_OPERATION,
                    RuntimeErrorCode::CaptureFailed,
                ),
                RuntimeReceiptState::Failed,
                None,
            ));
        };
        match prepared.entry_pages_on_frame(&decoded, layout.as_ref()) {
            Ok(pages) => Ok(!pages.is_empty()),
            Err(error) => not_compared(entry_comparison_failure(&error)),
        }
    }

    /// Workflow #522 (`contracts/display-adapter.md` section 15): the rule `frame` is compared
    /// with `prepared`'s entry pages under on an instance whose rule is `calibrated`: the factor
    /// stored for the frame's shape, as a rule that gives it. Nothing is measured, pressed or
    /// stored; without a stored factor, `calibration_missing`.
    fn probe_frame_layout(
        &self,
        pending: &PendingRecoveryLadder,
        prepared: &PreparedContainedTask,
        rule: actingcommand_runtime_config::InstanceCalibratedRule,
        frame: &ProbeFrame,
    ) -> RuntimeHostResult<Option<actingcommand_contract::StandardPackDisplayLayout>> {
        let size = (frame.observation.width(), frame.observation.height());
        let deadline = Instant::now()
            + Duration::from_millis(ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS);
        let stored = self
            .stored_calibration(
                &pending.instance_alias,
                (prepared.game(), Some(prepared.server())),
                prepared.resolution(),
                Some(size),
                rule,
                deadline,
            )?
            .map_err(|cause| {
                super::standard_pack::display_calibration_missing(Some(size), Some(cause))
            })?;
        self.stored_frame_rule(pending.instance_id, &stored, size, &frame.producer_geometry)?
            .map(|rule| rule.layout)
    }

    /// Workflow #437 LADDER-FRONT (0.12.205; `contracts/device-group.md`, "Where the switch runs"):
    /// why the return-home package is not run now on a member of a device group of several: no input
    /// is held to the application in front, so the package would press wherever it knows the page it
    /// sees, in another member's application too. What is in front is read once before every run of
    /// it, a rerun after a hold too (`own_application_in_front`): no other member gets the device
    /// before the ladder lets it go, but a person who paused another member meanwhile, handed back at
    /// once, may have opened it. Before the read the key is renewed to what the ladder's claim is
    /// granted (`hold.claim_ttl_ms`), since after a hold no more than the margin is left of it, less
    /// than one read may take.
    ///
    /// `None` with the member's own application in front, and, with nothing renewed or read, for an
    /// instance that is no such member. A device that does not say what is in front (`Untold`), or
    /// whose read failed short of a fence, counts as the application in front where the ladder knows
    /// it there under the lease it holds (`HostKey::own_front_known`): from an earlier read, or from
    /// the application restart rung, which stopped the others and started it. So one answer an iOS
    /// handset fails to give does not restart an application the ladder waits for. Before the package
    /// runs the holding check is made again (`rung_step_interrupted`): a read may take longer than any
    /// step before it, and a pause, a takeover or a shutdown that came meanwhile starts nothing.
    ///
    /// Another application or the home screen, and no answer where nothing is known, skips the rung
    /// (`recovery_rung_skipped_not_in_front`; no answer hangs under it as its cause, `front_untold`),
    /// and the climb goes on to the next rung: the application restart, which stops the member in
    /// front itself, or, with none left, its end. A read that fails where nothing is known fails the
    /// rung with its own code (`application_foreground_unknown`); a read that left the instance
    /// fenced, a key the scheduler no longer takes and a refused renewal fail it with theirs, whatever
    /// is known.
    fn return_home_kept_back(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
    ) -> RuntimeHostResult<Option<RungAttempt>> {
        if !self.switch_applies(pending.instance_id) {
            return Ok(None);
        }
        if let Some(failed) = self.ladder_step_renewal(key, pending.claim_ttl_ms())? {
            return Ok(Some(failed));
        }
        let front =
            self.own_application_in_front(pending.links.clone(), &key.token, key.connection_id)?;
        let known = key.own_front_known();
        match front {
            Ok(OwnFront::InFront) => key.set_own_front(true),
            Ok(OwnFront::Untold(_)) if known => {}
            Err(failure)
                if known && failure.code() == HostCode::ApplicationForegroundUnknown.as_str() => {}
            Ok(OwnFront::NotInFront) => {
                key.set_own_front(false);
                return Ok(Some(RungAttempt::SkippedBy {
                    outcome: Outcome::new(HostCode::RecoveryRungSkippedNotInFront),
                }));
            }
            Ok(OwnFront::Untold(why)) => {
                key.set_own_front(false);
                return Ok(Some(RungAttempt::SkippedBy {
                    outcome: Outcome::new(HostCode::RecoveryRungSkippedNotInFront)
                        .caused_by(front_untold(why)),
                }));
            }
            Err(failure) => {
                return Ok(Some(RungAttempt::Failed {
                    run_id: None,
                    reason: failure.code(),
                }));
            }
        }
        self.rung_step_interrupted(pending, key, false)
    }

    /// R1: the failed run's bound recovery package (or the configured return-home package,
    /// Workflow #336 L2d) as a standalone contained task under the ladder's causation id. Workflow
    /// #437 LADDER-FRONT: every run of it, a rerun after a hold too, asks
    /// [`Self::return_home_kept_back`] first.
    fn recovery_return_home(
        &self,
        pending: &PendingRecoveryLadder,
        configured_package_deadline_ms: u64,
        key: &mut HostKey,
    ) -> RuntimeHostResult<RungAttempt> {
        let binding = pending
            .recovery
            .as_ref()
            .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderRecoveryPackageMissing))?;
        if let Some(kept_back) = self.return_home_kept_back(pending, key)? {
            return Ok(kept_back);
        }
        // Workflow #336 L2d (R24): the configured package takes the configured deadline
        // (Workflow #387 D1c, `rungs[return_home].configured_package_deadline_ms`); a bound one
        // keeps the default.
        let request = ContainedTaskRequest::new(binding.package_path()).and_then(|request| {
            if pending.recovery_configured.is_some() {
                request.with_response_deadline_ms(configured_package_deadline_ms)
            } else {
                Ok(request)
            }
        });
        let request = match request {
            Ok(request) => request,
            Err(error) => {
                return Ok(RungAttempt::Failed {
                    run_id: None,
                    reason: error.code().as_str(),
                });
            }
        };
        self.run_recovery_rung_package(
            &PendingStartupPackage {
                instance_id: pending.instance_id,
                instance_alias: pending.instance_alias.clone(),
                request,
                causation_id: pending.causation_id,
                control_request_id: pending.request_id,
                run: HostPackageRun::ReturnHome,
                recovery_rung: true,
                configured_return_home: pending.recovery_configured.clone().map(Box::new),
                standby: None,
            },
            false,
            pending,
            key,
        )
    }

    /// R2: restarts the instance's assigned application. Workflow #369-2: the entry checks the
    /// startup package's run would make come first (review M2), and a known unavailable channel
    /// or an ADB baseline that does not answer within `adb_probe_ms` skips the rung (or fails
    /// it, B5) without touching the game. Then the assigned application is force-stopped on the
    /// ladder's key (`stop_assigned_application`), and the startup package is scheduled
    /// (`startup_package_scheduled` under the ladder's links) and run, which launches the game
    /// and confirms its page. A failed stop fails the rung with its code; after the stop the
    /// rung no longer skips. A startup package that cannot be admitted, or whose prerequisite
    /// chain or startup compatibility refuses it, is run without the stop, so its refusal is
    /// recorded as before and the game is left alone. `bounds` are the rung's ADB probe and
    /// entry hold (§4.2).
    fn recovery_application_restart(
        &self,
        pending: &PendingRecoveryLadder,
        resolved: &RegisteredInstance,
        bounds: (u64, u64),
        key: &mut HostKey,
    ) -> RuntimeHostResult<RungAttempt> {
        let (adb_probe_ms, entry_hold_ms) = bounds;
        let margin_ms = pending.config.hold.margin_ms;
        let request = self
            .startup_package(pending.instance_id)?
            .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderStartupPackageMissing))?;
        // Workflow #369 Q-5 (B1): the entry's ADB probe and the stop run on the key.
        if let Some(failed) = self.ladder_step_renewal(
            key,
            entry_hold_ms
                .saturating_add(margin_ms)
                .saturating_add(super::emulator_name::NAME_CHECK_MS),
        )? {
            return Ok(failed);
        }
        let stops = match self.recovery_restart_entry(pending, &request, adb_probe_ms)? {
            RestartEntry::Unavailable { skip, refused } => {
                return Ok(unavailable_entry(&pending.config.rules, skip, refused));
            }
            RestartEntry::Fenced { fence } | RestartEntry::NameRefused(fence) => {
                return Ok(RungAttempt::Failed {
                    run_id: None,
                    reason: fence,
                });
            }
            RestartEntry::Stop => true,
            RestartEntry::RunOnly => false,
        };
        // #480 PG-2b (fix round 1, item 3, ruled by the coordinator): the holding check comes just
        // before the rung's first step that stops something: on a member of a device group of
        // several the stop of the other members below, else the stop of the assigned application.
        // Interrupted here, the rung has stopped nothing: it owes nothing, and nothing is
        // forgotten.
        if stops && let Some(interrupted) = self.rung_step_interrupted(pending, key, false)? {
            return Ok(interrupted);
        }
        // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run", "Where the
        // switch runs"): on a member of a device group of several the rung first stops the member
        // in front (every other member with the front unknown) on the ladder's key, before it
        // stops and starts the member's own application; a failed stop fails the rung with
        // `application_switch_failed`, and the ladder keeps its key. An instance alone on its
        // device never comes here.
        let switches = stops && self.switch_applies(pending.instance_id);
        if switches
            && let Err(failure) =
                self.stop_others_before_start(pending.links.clone(), &key.token, key.connection_id)?
        {
            // Workflow #437 LADDER-FRONT: what the ladder knew in front does not stand any more.
            key.set_own_front(false);
            return Ok(RungAttempt::Failed {
                run_id: None,
                reason: failure.code(),
            });
        }
        let hold_ms = entry_hold_ms.saturating_add(margin_ms);
        // Workflow #437 LADDER-FRONT (0.12.205): one read and a stop per other member may have taken
        // most of the hold, so the key is renewed to it again before the member's own stop.
        let renewed = if switches {
            self.ladder_step_renewal(key, hold_ms)
        } else {
            Ok(None)
        };
        let attempt = match renewed {
            Ok(None) => self.restart_assigned_application(pending, resolved, stops, hold_ms, key),
            Ok(Some(failed)) => Ok(failed),
            Err(error) => Err(error),
        };
        // Workflow #437 LADDER-FRONT: a startup run that reached a page of its package with the
        // others stopped has the member's application in front, as after a switch before a run, which
        // stands for the return-home rerun after its busy end where the device then does not say.
        // After any other end it is not known there.
        if switches {
            key.set_own_front(matches!(attempt, Ok(RungAttempt::Busy { .. })));
        }
        // Workflow #437 ORD-1c fix round 1 (`contracts/device-group.md`, "The member in front"): a
        // rung that fails after it stopped the others leaves the device with none in front. Fix
        // round 2: so does one that ends with a Runtime-level failure after the stop, forgotten
        // before that error is returned as it is. Workflow #526 rest quiet: the front is down,
        // whoever the map names by now (as after a switch that failed): the startup package's own
        // start, when its command failed, has already made it not known.
        if stops && matches!(attempt, Err(_) | Ok(RungAttempt::Failed { .. })) {
            self.forget_front(pending.instance_id, super::switch::FrontLoss::SwitchFailed)?;
        }
        attempt
    }

    /// The application restart rung after its entry and, on a member of a device group of
    /// several, after the member in front was stopped ([`Self::recovery_application_restart`]):
    /// with `stops`, the assigned application stopped on the key and a fenced instance prepared
    /// again (each step renewed to `hold_ms`), then the startup package's run. #480 PG-2b: the
    /// holding check comes just before the startup package's run (`rung_step_interrupted`; the
    /// one before the stop is made by the caller, fix round 1); an interruption ends the rung
    /// there, before anything more is done to the game, and a pause that interrupts it after the
    /// stop hands the startup run off (fix round 1, item 4).
    fn restart_assigned_application(
        &self,
        pending: &PendingRecoveryLadder,
        resolved: &RegisteredInstance,
        stops: bool,
        hold_ms: u64,
        key: &mut HostKey,
    ) -> RuntimeHostResult<RungAttempt> {
        if stops && let Err(reason) = self.stop_assigned_application(pending, resolved, key)? {
            return Ok(RungAttempt::Failed {
                run_id: None,
                reason,
            });
        }
        // Workflow #403: after the stop, a fenced instance is prepared again on the key; only a
        // passing self-check proves the close (the preparation lifts the fence) and lets the rung
        // go on to its startup run.
        if stops && self.resource_fenced(pending.instance_id)? {
            if let Some(failed) = self.ladder_step_renewal(key, hold_ms)? {
                return Ok(failed);
            }
            let instance_guard = self
                .instance_guard(pending.instance_id)
                .map_err(|failure| *failure.error)?;
            let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
            let (check, _, _) =
                self.prepare_recovery_connection(resolved, pending.links.clone(), &admission, key)?;
            drop(admission);
            if !(check.capture.ok && check.touch.ok && check.failure_code.is_none()) {
                return Ok(RungAttempt::Failed {
                    run_id: None,
                    reason: HostCode::RecoveryEnvironmentNotReady.as_str(),
                });
            }
        }
        if let Some(interrupted) = self.rung_step_interrupted(pending, key, stops)? {
            return Ok(interrupted);
        }
        let mut startup = self
            .prepare_startup_package(resolved, pending.links.clone(), pending.request_id)
            .map_err(|failure| *failure.error)?
            .ok_or_else(|| ladder_invariant(HostCode::RecoveryLadderStartupPackageMissing))?;
        startup.recovery_rung = true;
        self.run_recovery_rung_package(&startup, stops, pending, key)
    }

    /// Workflow #369-2 (review M2): the checks the rung's startup package run makes before its
    /// run (`prepare_package_run`), made before the game is stopped: its admission, its
    /// prerequisite chain and its startup compatibility (no resource readings; review L-R5-1),
    /// a known unavailable capture or input channel its entry needs, and the ADB baseline the
    /// stop and the launch need (`adb_probe_ms`, the rung's configured probe). The run makes
    /// the admission refusals again and records them as before.
    fn recovery_restart_entry(
        &self,
        pending: &PendingRecoveryLadder,
        request: &ContainedTaskRequest,
        adb_probe_ms: u64,
    ) -> RuntimeHostResult<RestartEntry> {
        let material_deadline =
            Instant::now() + Duration::from_millis(request.response_deadline_ms());
        let templates = self.instance_templates(&pending.instance_alias)?;
        let prepared = match super::contained_task::prepare_contained_task(
            &pending.instance_alias,
            request,
            self.execution()?.vision_provider(),
            material_deadline,
            &templates,
        ) {
            Ok(prepared) => prepared,
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                return Err(*failure.error);
            }
            Err(_) => return Ok(RestartEntry::RunOnly),
        };
        if let Err(failure) =
            self.resolve_prerequisite_chain(&pending.instance_alias, &prepared, false, || {
                Ok(material_deadline)
            })
        {
            if failure.poison_runtime || failure.error.is_fatal() {
                return Err(*failure.error);
            }
            return Ok(RestartEntry::RunOnly);
        }
        if prepared.startup_incompatibility().is_some() {
            return Ok(RestartEntry::RunOnly);
        }
        let (capture, input) = prepared.recovery_entry_channels();
        if let Some(unavailable) =
            self.recovery_entry_unavailable(pending.instance_id, capture, input)?
        {
            let refused = unavailable.as_str();
            if let Some(skip) = recovery_entry_skip(refused) {
                return Ok(RestartEntry::Unavailable { skip, refused });
            }
        }
        // The baseline can connect to the reported endpoint. This is the rung's first
        // device access; its subsequent stop is made on the same key.
        if let Err(failure) = self.confirm_emulator_before_access(pending.instance_id) {
            if failure.poison_runtime || failure.error.is_fatal() {
                return Err(*failure.error);
            }
            return Ok(RestartEntry::NameRefused(failure.error.code()));
        }
        if let Err(error) = self.execution()?.probe_adb_baseline_until(
            &pending.instance_alias,
            Instant::now() + Duration::from_millis(adb_probe_ms),
            &|| self.fatal.is_shutdown_requested(),
        ) {
            if error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed) {
                let fence = self.fence_recovery_adb(
                    pending,
                    RuntimeHostError::execution(LADDER_OPERATION, &error),
                )?;
                return Ok(RestartEntry::Fenced { fence });
            }
            return Ok(RestartEntry::Unavailable {
                skip: RecoveryRungSkipReason::AdbUnavailable,
                refused: HostCode::RecoveryLadderAdbNotReady.as_str(),
            });
        }
        Ok(RestartEntry::Stop)
    }

    /// Workflow #403, #387 D1c-G: an ADB child or pipe cleanup left unconfirmed by the ladder's
    /// own ADB check (the rung 2 entry probe, the readiness wait's boot check and probes) belongs
    /// to the instance the ladder climbs on: it fences that instance as every unconfirmed close
    /// of its own resources does (`settle_unconfirmed_resources`: one `instance_resources_fenced`
    /// caused by `error`, `settle_unconfirmed_adb`), and the rung fails with the fence's code;
    /// the ladder goes on. Only what the contract keeps whole-Runtime (resources no registered
    /// instance owns, a ledger failure, a shutdown) retains the owner and ends the Runtime: that
    /// fatal is returned.
    fn fence_recovery_adb(
        &self,
        pending: &PendingRecoveryLadder,
        error: RuntimeHostError,
    ) -> RuntimeHostResult<&'static str> {
        self.settle_unconfirmed_adb(error, pending.instance_id, pending.links.clone())
            .map(|fence| fence.code())
    }

    /// Workflow #369-2: force-stops the instance's assigned application as a host-minted
    /// `ApplicationLifecycle { Stop }` request under the ladder's causation id:
    /// `command.received` / `command.validated`, then the existing `application.intent` /
    /// `application.completed`. Workflow #369 H-3: it runs on the ladder's key (its holder and
    /// its connection), with no lease of its own, and leaves the key with the ladder, a failed
    /// command too (#411 A47), so the climb goes on to its next configured rung. A non-fatal
    /// failure is recorded as a runtime lifecycle failure and returned as the rung's reason.
    fn stop_assigned_application(
        &self,
        pending: &PendingRecoveryLadder,
        resolved: &RegisteredInstance,
        key: &HostKey,
    ) -> RuntimeHostResult<Result<(), &'static str>> {
        let action = actingcommand_contract::ApplicationLifecycleAction::Stop;
        let instance_alias = resolved.instance_alias.as_str();
        let issuer = self.events.issuer();
        let request_id = issuer
            .mint_request_id()
            .map_err(|_| runtime_identifier_error())?;
        let correlation_id = issuer
            .mint_correlation_id()
            .map_err(|_| runtime_identifier_error())?;
        let (actor, source) = scheduled_request_transport_origin(resolved.provenance());
        let message = RuntimeRequest::new(
            request_id,
            correlation_id,
            Some(pending.causation_id),
            actor,
            source,
            unix_ms_now()?,
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: instance_alias.to_owned(),
                holder_id: key.token.holder_id(),
                action,
            },
        )
        .map_err(|_| ladder_invariant(HostCode::RecoveryApplicationStopRequestInvalid))?;
        let validated = message
            .validate()
            .map_err(|_| ladder_invariant(HostCode::RecoveryApplicationStopRequestInvalid))?;
        let links = self
            .events
            .request_links(&validated, Some(pending.instance_id), None, None);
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
                links.clone(),
                payload,
            )?;
        }
        match self.application_control(
            &validated,
            &key.token,
            action,
            key.connection_id,
            None,
            super::input::ApplicationKey::CheckedStop(None),
        ) {
            Ok(_) => Ok(Ok(())),
            Err(mut failure) => {
                // Workflow #403: an unconfirmed close fences the instance (or, when no single
                // instance owns it, retains the owner and marks the Runtime fatal, as on every
                // failed device path); the key itself stays with the ladder.
                if let super::resource_fence::UnconfirmedResources::Fenced(fence) = self
                    .settle_unconfirmed_resources(
                        &failure.error,
                        Some(pending.instance_id),
                        EventLinksDraft::default(),
                    )?
                {
                    *failure.error = fence;
                    failure.poison_runtime = false;
                }
                if failure.poison_runtime || failure.error.is_fatal() {
                    return Err(*failure.error);
                }
                self.append_lifecycle_failure(
                    RuntimeLifecycleFailureStage::OperationCleanup,
                    RuntimeLifecycleFailure::Host(&failure.error),
                    links,
                    None,
                )?;
                Ok(Err(failure.error.code()))
            }
        }
    }

    /// R3: the existing provider confirms the old process gone before the current instance
    /// is started. One admission guard spans both actions and the first readiness attempt.
    /// Workflow #381 B F3: a Stop whose readiness wait expired (`emulator_control_wait_timeout`)
    /// still leads on to the Start, with the Stop's rejected event as the `stop` of
    /// `recovery_environment_ready` and no `recovery_instance_stopped`; every other Stop failure
    /// fails the rung without a Start.
    /// Workflow #369 H-3: Stop and Start run on the ladder's key (the control's fence admits
    /// it, and the retained session is closed under it), each renewed before it to its
    /// configured bound and the margin (review L-3; Workflow #387 D1c); the readiness wait
    /// renews to its window's end. Workflow #369-1: the rung then waits for a usable environment
    /// (`await_recovery_readiness`), records `recovery_environment_ready`, and runs the
    /// instance's startup package on the key; only that run's success recovers the rung. #480
    /// PG-2b: the holding check comes again just before that run (`rung_step_interrupted`). Fix
    /// round 1 (item 4): from the Start on (each readiness attempt and poll, and that check), a
    /// pause that interrupts the rung hands its startup run off (`rung_hold_interrupted`); the
    /// checks before the Stop and before the Start hand nothing off.
    ///
    /// #503 MEM-3 (register §1.573; `contracts/emulator-control.md`, "Rungs"): the rung asks the
    /// start gate once, through the one gate function (`rung_start_gate`). At the holding check
    /// before its Stop it judges, once, whether the instance's wake could bring it back
    /// (`rung_wake_brings_back`). Where it could, the gate is asked at the holding check before the
    /// Start (the Stop confirmed, or a timed-out Stop's old process gone); held, the emulator stays
    /// stopped, the instance is handed to the idle planner (`sleep_after_rung`) and the rung ends
    /// `GateHeld` (ruling 3); should the planner not take it (fix round 1: an instruction or a
    /// fence since the Stop, which the hand-off's own look sees; by reading never its phase), the
    /// Start goes on as before this slice, so the emulator is never left stopped with nothing
    /// owning it, and one record says so (`recovery_emulator_start_hand_off_refused`, ruling 4).
    /// Where it could not, the gate is asked at the holding check before the Stop; held, the rung
    /// stops nothing and ends `SkippedBy` (ruling 5). Fix round 1 (ruling 1): a pass hands the
    /// rung the mark of its Start under way (`RungStartMark`), which it keeps from the pass (after
    /// the Stop where the wake could bring the instance back, before it otherwise, so across the
    /// Stop too) until its Start has returned (where the Start's stamp of the spacing clears it,
    /// and the guard is dropped right after) or the rung ends in any other way (every `return` and
    /// `?` below, and a panic's unwinding, drop it); while it is kept no automatic start goes on
    /// and no other rung passes. With the gate open, no turn held and no other rung starting, the
    /// rung restarts as before. The stretch of entry blocks is marked once the Stop is dispatched
    /// (`note_entry_emulator_restart`, ruling 6).
    ///
    /// EMU-HANG H3 (the coordinator's rulings of 12-06): where the wake could not bring the
    /// instance back (a fence's ladder is such a rung), the ask before the Stop counts the commit
    /// that Stop frees while the emulator reads running in the registry
    /// (`emulator_reads_running`): a restart stops before it starts, so it takes no more than it
    /// frees. Passed only by it, the rung goes on as on any pass and keeps its mark from that pass
    /// to its Start's return (`recovery_emulator_start_stop_credited` says so); held all the same,
    /// it is skipped as before.
    fn recovery_emulator_restart(
        &self,
        pending: &PendingRecoveryLadder,
        resolved: &RegisteredInstance,
        bounds: &EmulatorRestartBounds<'_>,
        key: &mut HostKey,
    ) -> RuntimeHostResult<RungAttempt> {
        let margin_ms = pending.config.hold.margin_ms;
        // Workflow #437 ORD-1c fix round 1 (`contracts/device-group.md`, "The member in front"):
        // an emulator restart stops every application of the device, so it has none in front.
        self.forget_front(pending.instance_id, super::switch::FrontLoss::Device)?;
        let instance_guard = self
            .instance_guard(pending.instance_id)
            .map_err(|failure| *failure.error)?;
        let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        let mut stopped = None;
        // #503 MEM-3: whether the instance's wake could bring it back, judged at the holding check
        // before the Stop.
        let mut sleeps = false;
        // #503 MEM-3 fix round 1 (ruling 1): the mark of this rung's Start under way, from its
        // pass to its Start's return; dropped on every way out of the rung.
        let mut under_way = None;
        for action in [EmulatorInstanceAction::Stop, EmulatorInstanceAction::Start] {
            if let Some(reason) = self.ladder_hold_interrupted(pending, key)? {
                return Ok(RungAttempt::Failed {
                    run_id: None,
                    reason,
                });
            }
            if action == EmulatorInstanceAction::Stop {
                sleeps =
                    self.rung_wake_brings_back(pending.instance_id, &pending.instance_alias)?;
                if !sleeps {
                    // EMU-HANG H3: asked before the Stop, the gate counts what that Stop frees
                    // while the emulator reads running.
                    let own_stop = self.emulator_reads_running(pending.instance_id)?;
                    match self.rung_start_gate(
                        pending.instance_id,
                        &pending.instance_alias,
                        own_stop,
                    )? {
                        RungGate::Pass(mark) => under_way = mark,
                        RungGate::Held(held) => {
                            return Ok(RungAttempt::SkippedBy {
                                outcome: Outcome::new(HostCode::RecoveryRungSkippedStartHeld)
                                    .caused_by(held),
                            });
                        }
                    }
                }
            } else if sleeps {
                match self.rung_start_gate(pending.instance_id, &pending.instance_alias, false)? {
                    RungGate::Pass(mark) => under_way = mark,
                    RungGate::Held(held) => {
                        if self.sleep_after_rung(pending.instance_id, &pending.instance_alias)? {
                            return Ok(RungAttempt::GateHeld { outcome: held });
                        }
                        // Fix round 1 (ruling 4): the planner would not take the stopped
                        // instance, so the Start goes on as before this slice, and is told.
                        self.record_rung_start_unheld(pending, held)?;
                    }
                }
            }
            let bound_ms = if action == EmulatorInstanceAction::Stop {
                bounds.stop_bound_ms
            } else {
                bounds.start_bound_ms
            };
            // A larger configured bound is kept. The same command and its name checks
            // must also fit on a ladder key when the configured bound is the minimum.
            let step_ms = bound_ms
                .saturating_add(super::emulator_name::NAME_CHECK_MS)
                .max(super::emulator_instance::control_step_ms(action));
            if let Some(failed) =
                self.ladder_step_renewal(key, step_ms.saturating_add(margin_ms))?
            {
                return Ok(failed);
            }
            self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                pending.links.clone(),
                CommandPayloadDraft::received(action.event_action(), AuditInput::new()),
            )?;
            // Workflow #490 ENTRY-A fix round 4 (ruling 4): the instance's stretch of entry blocks
            // notes that one of its ladders restarted the emulator; #503 MEM-3 (ruling 6): once
            // the rung's Stop is dispatched, so a rung skipped before it leaves the stretch
            // unmarked.
            if action == EmulatorInstanceAction::Stop {
                self.note_entry_emulator_restart(pending)?;
            }
            // Read the registered binding again after Stop; Start discovers its new port.
            let current = self
                .resolve_instance(&resolved.instance_alias)
                .map_err(|failure| *failure.error)?;
            // #503 MEM-3 fix round 1, tests: a hook a test set for this control of the rung.
            #[cfg(test)]
            self.before_rung_control_for_test(action)?;
            let driven = match self.drive_emulator_control_while_guarded(
                &current,
                pending.links.clone(),
                action,
                pending.request_id,
                &admission,
                key,
            ) {
                Ok(driven) => driven,
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    return Err(*failure.error);
                }
                Err(failure)
                    if action == EmulatorInstanceAction::Stop
                        && failure.error.code()
                            == super::emulator_instance::EMULATOR_CONTROL_WAIT_TIMEOUT =>
                {
                    let Some(rejected) = failure.terminal else {
                        return Ok(RungAttempt::Failed {
                            run_id: None,
                            reason: failure.error.code(),
                        });
                    };
                    stopped = Some(rejected);
                    continue;
                }
                Err(failure) => {
                    return Ok(RungAttempt::Failed {
                        run_id: None,
                        reason: failure.error.code(),
                    });
                }
            };
            if action == EmulatorInstanceAction::Stop {
                if driven.outcome.process_started {
                    return Ok(RungAttempt::Failed {
                        run_id: None,
                        reason: HostCode::RecoveryStopUnconfirmed.as_str(),
                    });
                }
                stopped = Some(driven.terminal);
                self.append_recovery_ladder_fact(
                    pending,
                    EventSeverity::Info,
                    RuntimeLifecyclePhase::RecoveryInstanceStopped {
                        stop: driven.terminal,
                    },
                )?;
                continue;
            }
            // #503 MEM-3 fix round 1 (ruling 1): the Start returned; its stamp of the spacing
            // cleared the mark of it under way where it met the provider, and the guard goes now,
            // before the readiness wait.
            drop(under_way.take());
            if !driven.outcome.running {
                return Ok(RungAttempt::Failed {
                    run_id: None,
                    reason: HostCode::RecoveryEnvironmentNotReady.as_str(),
                });
            }
            let stop = stopped.ok_or_else(|| ladder_invariant(HostCode::RecoveryStopMissing))?;
            let (current, preparation) = match self.await_recovery_readiness(
                pending,
                key,
                &instance_guard,
                admission,
                bounds,
            )? {
                Ok(ready) => ready,
                Err(reason) => {
                    return Ok(RungAttempt::Failed {
                        run_id: None,
                        reason,
                    });
                }
            };
            let event = self.append_event_raw(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                pending.links.clone(),
                ladder_fact_payload(
                    self.owner_epoch,
                    pending,
                    RuntimeLifecyclePhase::RecoveryEnvironmentReady {
                        stop,
                        start: driven.terminal,
                        preparation,
                    },
                ),
            )?;
            // #480 PG-2b: the holding check before the startup package's run, as before the Stop
            // and the Start; an instance without a startup package runs nothing here and ends
            // `environment_ready` as before. Fix round 1 (item 4): a pause that interrupts it
            // hands the startup run off.
            if self.has_startup_package(pending.instance_id)?
                && let Some(interrupted) = self.rung_step_interrupted(pending, key, true)?
            {
                return Ok(interrupted);
            }
            let startup = self
                .prepare_startup_package(&current, pending.links.clone(), pending.request_id)
                .map_err(|failure| *failure.error)?;
            return match startup {
                Some(mut startup) => {
                    startup.recovery_rung = true;
                    self.run_recovery_rung_package(&startup, true, pending, key)
                }
                None => Ok(RungAttempt::EnvironmentReady {
                    event: terminal(&event),
                }),
            };
        }
        Err(ladder_invariant(HostCode::RecoveryStartMissing))
    }

    /// #503 MEM-3 fix round 1 (register §1.573, ruling 4): the emulator-restart rung of `pending`,
    /// whose Start the start gate held after its Stop, starts the emulator all the same because the
    /// idle planner would not take the stopped instance (`sleep_after_rung` answered `false`), so
    /// that it is not left stopped with nothing owning it. One `runtime.failed` record at warning
    /// under the instance (fresh system links, as the gate's own records: no record of the ladder's
    /// request), `recovery_emulator_start_hand_off_refused` with the instance's alias, caused by
    /// what held the Start (`held`: the commit with its read and the reserve, or another start
    /// under way, `retry_after_ms` when the spacing held it).
    fn record_rung_start_unheld(
        &self,
        pending: &PendingRecoveryLadder,
        held: Outcome,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::RunRecoveryLadder;
        let links = self.events.system_links()?.with_instance_id(
            self.events
                .issuer()
                .issue_registered_instance(pending.instance_id),
        );
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                Outcome::new(HostCode::RecoveryEmulatorStartHandOffRefused)
                    .alias(pending.instance_alias.as_str())
                    .caused_by(held),
                DiagnosticDetailDraft::new("recovery_ladder", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )
        .map(|_| ())
    }

    /// Workflow #369-1: after a confirmed Start, waits until Android reports a resumed activity
    /// (the read-only boot check, review M5) and a fresh preparation passes (`capture.ok &&
    /// touch.ok`, no failure code), within the configured readiness window. The admission
    /// guard Start held covers the first attempt; later attempts take it again, and it is
    /// released while waiting, so the policy thread is never blocked by the wait (Workflow #369:
    /// the ladder's key withholds the instance from policy). The wait runs on this instance's
    /// worker and holds only this instance; other instances' host work runs on their own
    /// workers. A failed preparation is retried only when the existing rule calls it
    /// recoverable or the ADB baseline does not answer (review M3); every retry first polls the
    /// ADB baseline until it answers (bounded by the window), then waits the configured backoff
    /// (its last value repeated), never past the window's end. Each attempt makes the ladder's
    /// holding check (Workflow #369 H-3) and renews the key to the window's end; the
    /// preparation runs on the key and does not release it. Returns the current binding and the
    /// passing preparation event, or the rung's failure reason: `recovery_android_not_booted`
    /// when the window ends before the boot check ever passed (so no preparation ran, review
    /// L-R4-2), otherwise `recovery_environment_not_ready`. The window, the backoff and every
    /// poll's verdict read the host's `RuntimeClock` (test plan v2.2 section 3.10 H-1-rest,
    /// HOST-I2); a poll still sleeps `readiness_poll_ms` and reads the clock when it wakes. #480
    /// PG-2b fix round 1 (item 4): the emulator is up, so each of these holding checks, and every
    /// one of the retry wait (`await_recovery_retry`), owes the startup run: a pause that
    /// interrupts it hands that run off (`rung_hold_interrupted`).
    fn await_recovery_readiness<'guard>(
        &self,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
        instance_guard: &'guard Mutex<()>,
        held: MutexGuard<'guard, ()>,
        bounds: &EmulatorRestartBounds<'_>,
    ) -> RuntimeHostResult<Result<(RegisteredInstance, TerminalEvent), &'static str>> {
        let deadline_ms =
            super::installation::deadline_after(self.monotonic_ms()?, bounds.readiness_window_ms)?;
        let margin_ms = pending.config.hold.margin_ms;
        let alias = pending.instance_alias.as_str();
        let mut held = Some(held);
        let mut retries = 0_usize;
        let mut prepared = false;
        loop {
            if let Some(reason) = self.rung_hold_interrupted(pending, key, true)? {
                return Ok(Err(reason));
            }
            let window_ms = deadline_ms.saturating_sub(self.monotonic_ms()?);
            if let Some(RungAttempt::Failed { reason, .. }) =
                self.ladder_step_renewal(key, window_ms.saturating_add(margin_ms))?
            {
                return Ok(Err(reason));
            }
            let booted = match self.recovery_android_booted(pending)? {
                Ok(booted) => booted,
                Err(fenced) => return Ok(Err(fenced)),
            };
            if booted {
                prepared = true;
                let admission = match held.take() {
                    Some(admission) => admission,
                    None => lock(instance_guard, HostLocation::LockInstanceAdmission)?,
                };
                let current = self
                    .resolve_instance(alias)
                    .map_err(|failure| *failure.error)?;
                if !current.device_self_checked() {
                    return Ok(Err(HostCode::RecoveryPreparationUnconfirmed.as_str()));
                }
                let (check, preparation, recoverable) = self.prepare_recovery_connection(
                    &current,
                    pending.links.clone(),
                    &admission,
                    key,
                )?;
                if check.capture.ok && check.touch.ok && check.failure_code.is_none() {
                    return Ok(match preparation {
                        Some(preparation) => Ok((current, preparation)),
                        None => Err(HostCode::RecoveryPreparationUnconfirmed.as_str()),
                    });
                }
                drop(admission);
                if !recoverable {
                    match self.recovery_adb_unanswered(pending)? {
                        Ok(true) => {}
                        Ok(false) => {
                            return Ok(Err(HostCode::RecoveryEnvironmentNotReady.as_str()));
                        }
                        Err(fenced) => return Ok(Err(fenced)),
                    }
                }
            }
            drop(held.take());
            let wait_ms = bounds
                .readiness_backoff_ms
                .get(retries)
                .or_else(|| bounds.readiness_backoff_ms.last())
                .copied()
                .unwrap_or(0);
            let not_ready = if prepared {
                HostCode::RecoveryEnvironmentNotReady.as_str()
            } else {
                HostCode::RecoveryAndroidNotBooted.as_str()
            };
            if let Some(reason) = self.await_recovery_retry(
                pending,
                key,
                (wait_ms, Duration::from_millis(bounds.readiness_poll_ms)),
                deadline_ms,
                not_ready,
            )? {
                return Ok(Err(reason));
            }
            retries += 1;
        }
    }

    /// Workflow #369-1 (review M5): Android has booted once it reports a resumed activity
    /// (read-only, through the ADB baseline; no session is opened). An ADB failure is a "not
    /// yet"; one whose child or pipe cleanup is unconfirmed fences the instance (Workflow #387
    /// D1c-G, `fence_recovery_adb`): `Err` with the fence's code, which fails the rung.
    fn recovery_android_booted(
        &self,
        pending: &PendingRecoveryLadder,
    ) -> RuntimeHostResult<Result<bool, &'static str>> {
        match self
            .execution()?
            .observe_foreground_application(&pending.instance_alias)
        {
            Ok(observation) => Ok(Ok(observation.foreground.is_some())),
            Err(error) => {
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    return self
                        .fence_recovery_adb(pending, recovery_adb_fault(pending, &error))
                        .map(Err);
                }
                Ok(Ok(false))
            }
        }
    }

    /// Workflow #369-1 (review M3): whether the ADB baseline fails to answer one probe now. One
    /// whose child or pipe cleanup is unconfirmed fences the instance (Workflow #387 D1c-G):
    /// `Err` with the fence's code.
    fn recovery_adb_unanswered(
        &self,
        pending: &PendingRecoveryLadder,
    ) -> RuntimeHostResult<Result<bool, &'static str>> {
        match self
            .execution()?
            .probe_adb_baseline(&pending.instance_alias)
        {
            Ok(()) => Ok(Ok(false)),
            Err(error) => {
                if error.resource_quiescence() == Some(DeviceResourceQuiescence::Unconfirmed) {
                    return self
                        .fence_recovery_adb(pending, recovery_adb_fault(pending, &error))
                        .map(Err);
                }
                Ok(Ok(true))
            }
        }
    }

    /// Before the next readiness attempt: polls the ADB baseline every `poll` until it answers
    /// again, as `await_adb_baseline` does (review M-R4-1), then waits `wait_ms`; `timing` is
    /// `(wait_ms, poll)`, the configured backoff and poll. Both are bounded by `deadline_ms` on
    /// the host clock (HOST-I2), and every poll makes the ladder's holding check (review L1;
    /// Workflow #369 H-3, review2 L7: the scheduling pause too). `Some(reason)` ends the rung:
    /// shutdown, drain, a pause, a lost key, or no time left in the window (`not_ready`). The
    /// ADB probe itself is bounded by the wall-clock instant of what remains of the window.
    fn await_recovery_retry(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
        timing: (u64, Duration),
        deadline_ms: u64,
        not_ready: &'static str,
    ) -> RuntimeHostResult<Option<&'static str>> {
        let (wait_ms, poll) = timing;
        let alias = pending.instance_alias.as_str();
        let stopped = || self.fatal.is_shutdown_requested();
        loop {
            // #480 PG-2b fix round 1 (item 4): after the Start; a pause hands the startup run off.
            if let Some(reason) = self.rung_hold_interrupted(pending, key, true)? {
                return Ok(Some(reason));
            }
            let now_ms = self.monotonic_ms()?;
            if now_ms >= deadline_ms {
                return Ok(Some(not_ready));
            }
            let probe_deadline = Instant::now() + Duration::from_millis(deadline_ms - now_ms);
            match self
                .execution()?
                .probe_adb_baseline_until(alias, probe_deadline, &stopped)
            {
                Ok(()) => break,
                Err(error) => {
                    // Workflow #387 D1c-G: an unconfirmed cleanup fences the instance and ends
                    // the rung with the fence's code.
                    if error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed) {
                        return self
                            .fence_recovery_adb(
                                pending,
                                RuntimeHostError::execution(LADDER_OPERATION, &error),
                            )
                            .map(Some);
                    }
                    let remaining_ms = deadline_ms.saturating_sub(self.monotonic_ms()?);
                    thread::sleep(poll.min(Duration::from_millis(remaining_ms)));
                }
            }
        }
        let until_ms = self.monotonic_ms()?.saturating_add(wait_ms);
        if until_ms >= deadline_ms {
            return Ok(Some(not_ready));
        }
        loop {
            if let Some(reason) = self.rung_hold_interrupted(pending, key, true)? {
                return Ok(Some(reason));
            }
            let now_ms = self.monotonic_ms()?;
            if now_ms >= until_ms {
                return Ok(None);
            }
            thread::sleep(poll.min(Duration::from_millis(until_ms - now_ms)));
        }
    }

    /// Runs a rung's package on the ladder's key; it recovers when the run completes with
    /// `success` (its target page reached). Workflow #369 H-3: the ladder queues its
    /// continuation before the run, so the run's release hands the key back. A failure was
    /// already recorded by the runner. An unavailable entry channel or ADB skips the rung, or
    /// fails it under `rules.entry_unavailable = fail` (B5); after a destructive action (the
    /// emulator restart, Workflow #369-1; the application stop, Workflow #369-2) it always
    /// fails it, so `rungs_tried` counts the action that ran. #411 B37 (A35-S1, design §2.2): a
    /// success on a mapping its package marks `busy` is no recovery (`Busy`).
    fn run_recovery_rung_package(
        &self,
        run: &PendingStartupPackage,
        destructive: bool,
        pending: &PendingRecoveryLadder,
        key: &mut HostKey,
    ) -> RuntimeHostResult<RungAttempt> {
        Ok(match self.run_package_on_key(run, key, Some(pending))? {
            Ok((
                OperationSuccess {
                    result:
                        RuntimeResult::ContainedTaskCompleted {
                            run_id,
                            task_result: outcome,
                            ..
                        },
                    ..
                },
                busy,
            )) => match (outcome, busy) {
                (TaskOutcome::Success, Some(busy)) => RungAttempt::Busy { run_id, busy },
                (TaskOutcome::Success, None) => RungAttempt::Recovered { run_id },
                _ => RungAttempt::Failed {
                    run_id: Some(run_id),
                    reason: HostCode::RecoveryRungTargetNotReached.as_str(),
                },
            },
            Ok(_) => {
                return Err(ladder_invariant(HostCode::RecoveryRungResultInvalid));
            }
            Err(code) => match recovery_entry_skip(code) {
                Some(reason) if !destructive => {
                    unavailable_entry(&pending.config.rules, reason, code)
                }
                _ => RungAttempt::Failed {
                    run_id: None,
                    reason: code,
                },
            },
        })
    }

    /// Workflow #369 H-3: queues the ladder's holder-owned continuation (high, no deadline,
    /// ordered first and never gated) under the ladder's correlation and causation, just
    /// before a rung run.
    pub(super) fn queue_ladder_continuation(
        &self,
        pending: &PendingRecoveryLadder,
        key: &HostKey,
    ) -> Result<LadderContinuation, RequestFailure> {
        let request_id = self
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?;
        let resolved = self.resolve_instance(&pending.instance_alias)?;
        let request = self
            .ladder_claim_request(
                &resolved,
                request_id,
                pending.correlation_id,
                pending.causation_id,
                key.token.holder_id(),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        let continuation = HostClaim {
            request: &request,
            instance_alias: &pending.instance_alias,
            holder_id: key.token.holder_id(),
            connection_id: key.connection_id,
            kind: ClaimKind::LadderContinuation,
            priority: LeasePriority::High,
            lease_ttl_ms: pending.claim_ttl_ms(),
        };
        match self.request_host_claim(continuation, None)? {
            HostClaimAdmission::Queued { grant, .. } => Ok(LadderContinuation {
                request_id: *request_id.transport(),
                grant,
            }),
            HostClaimAdmission::Granted(_) => Err(RequestFailure::poison_without_terminal(
                ladder_invariant(HostCode::RecoveryLadderContinuationGrantedEarly),
            )),
        }
    }

    /// Workflow #369 H-3: after a rung run, the key is the continuation's grant. A
    /// continuation that was not granted is cancelled (unless W-2's shutdown order already
    /// did); the next holding check then finds whether the ladder still holds its key.
    pub(super) fn take_ladder_continuation(
        &self,
        key: &mut HostKey,
        continuation: LadderContinuation,
    ) -> RuntimeHostResult<()> {
        if let Some(token) = continuation.grant.wait(Duration::ZERO)? {
            key.continue_under(token);
            return Ok(());
        }
        let cancelled = self.cancel_host_claim(
            key.token.instance_id(),
            continuation.request_id,
            key.connection_id,
        )?;
        if !cancelled && let Some(token) = continuation.grant.wait(Duration::ZERO)? {
            key.continue_under(token);
        }
        Ok(())
    }

    /// One `recovery_rung_finished` fact: a failed or skipped rung carries why as its outcome
    /// (ledger revision 3; was the `reason` text).
    fn append_recovery_rung_finished(
        &self,
        pending: &PendingRecoveryLadder,
        rung: RecoveryRung,
        rung_result: RecoveryRungOutcome,
        run_id: Option<RunId>,
        outcome: Option<Outcome>,
        environment: Option<TerminalEvent>,
    ) -> RuntimeHostResult<()> {
        self.append_recovery_ladder_fact(
            pending,
            if rung_result == RecoveryRungOutcome::Failed {
                EventSeverity::Warning
            } else {
                EventSeverity::Info
            },
            RuntimeLifecyclePhase::RecoveryRungFinished {
                rung,
                rung_result,
                run_id,
                outcome,
                environment,
            },
        )
    }

    fn append_recovery_ladder_fact(
        &self,
        pending: &PendingRecoveryLadder,
        severity: EventSeverity,
        phase: RuntimeLifecyclePhase,
    ) -> RuntimeHostResult<()> {
        self.append_ladder_fact_as(pending, severity, phase, ClimbEnd::default())
    }

    /// [`Self::append_recovery_ladder_fact`] of a climb's end that `climb` describes further
    /// (Workflow #490 ENTRY-A fix rounds 2 and 3: whether a holding interruption or the game's
    /// update dialog ended it).
    fn append_ladder_fact_as(
        &self,
        pending: &PendingRecoveryLadder,
        severity: EventSeverity,
        phase: RuntimeLifecyclePhase,
        climb: ClimbEnd,
    ) -> RuntimeHostResult<()> {
        // Workflow #490 ENTRY-A and fix round 1 (`entry_blocks.rs`): what the fact tells its
        // instance's entry block. A plan drill acted on nothing and tells it nothing.
        let effect = if pending.plan_drill() {
            None
        } else {
            entry_effect(&phase, climb)
        };
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            pending.links.clone(),
            ladder_fact_payload(self.owner_epoch, pending, phase),
        )?;
        match effect {
            Some(EntryEffect::Ended) => self.note_entry_climb_ended_block(pending),
            Some(EntryEffect::Failed) => {
                self.note_entry_recovery_failed(pending, EntryRecoveryEnd::Exhausted)
            }
            Some(EntryEffect::UpdateDialog) => {
                self.note_entry_recovery_failed(pending, EntryRecoveryEnd::UpdateDialog)
            }
            Some(EntryEffect::PersonRequired) => {
                self.note_entry_recovery_failed(pending, EntryRecoveryEnd::PersonRequired)
            }
            // MAINT-HOLD (H8): the instance's entry block ends with its held recovery dropped (with
            // its record), so once the maintenance deferral's time has passed a candidate is
            // dispatched, which is the try; the stretch is not closed to later climbs.
            Some(EntryEffect::Maintenance) => self.end_entry_block(pending.instance_id),
            // A blackout that covers the instance ends its block there and drops the recovery
            // (nothing is dispatched inside it, and SR-4a3 raises nothing after it); one that only
            // comes within the rung's time limit holds the recovery until its end, and the block
            // ends once the blackout covers the instance (`take_up_entry_recoveries`).
            Some(EntryEffect::Blackout { until_unix_ms }) => {
                if self
                    .blackout_covering(pending.instance_id, &pending.instance_alias)?
                    .is_some()
                {
                    self.end_entry_block(pending.instance_id)
                } else if pending.drill.is_none() {
                    self.hold_entry_recovery(pending.instance_id, pending.clone(), until_unix_ms)
                } else {
                    Ok(())
                }
            }
            Some(EntryEffect::Transient) => self.hold_entry_recovery_again(pending.clone()),
            Some(EntryEffect::Interrupted) => self.hold_interrupted_entry_recovery(pending.clone()),
            None => Ok(()),
        }
    }
}

/// Workflow #490 ENTRY-A fix round 2 (ruling 2): whether a rung of kind `rung` restarts the
/// application: the application restart, and the emulator restart above it.
const fn restarts_application(rung: RecoveryRung) -> bool {
    match rung {
        RecoveryRung::ReturnHome => false,
        RecoveryRung::ApplicationRestart | RecoveryRung::EmulatorRestart => true,
    }
}

/// Workflow #490 ENTRY-A fix round 2 (ruling 1; `contracts/policy-suspension.md`, "A failure at
/// the entry"): whether a code's class is `pack_logic_mismatch`, the one class a failure at the
/// entry has (the entry's own layers found the screen not what their packages expect). Decided by
/// the code's class (`ladder_class_of`), never by its name.
fn entry_class(code: &CodeStr) -> bool {
    ladder_class_of(code.as_str())
        == Some(actingcommand_contract::outcome::LadderClass::PackLogicMismatch)
}

/// Workflow #490 ENTRY-A fix rounds 2 and 3: what ended a climb that its `exhausted` end fact does
/// not say and the entry block reads.
#[derive(Clone, Copy, Default)]
enum ClimbEnd {
    /// Its own course: its rungs ran and failed, or a busy or screen hold's limit stopped it.
    #[default]
    Ran,
    /// A holding interruption (a pause, business capacity, a drain or a shutdown): no failure of
    /// the recovery.
    Interrupted,
    /// Fix round 3 (ruling 4): the game's update dialog ended a rung's run (UPD-1): no climb again
    /// in the stretch.
    UpdateDialog,
    /// #479 PERSON: a page only a person can deal with ended a rung's run: no climb again in the
    /// stretch, as after the update dialog.
    PersonRequired,
    /// MAINT-HOLD (H8): a page of a game closed for maintenance ended a rung's run: the instance's
    /// entry block ends, its held recovery dropped.
    Maintenance,
}

/// Workflow #490 ENTRY-A fix round 1 (`entry_blocks.rs`): what one of a ladder's facts tells the
/// entry block of its instance.
enum EntryEffect {
    /// The ladder ended `recovered` or `environment_ready`: its climb counts in the instance's
    /// stretch and it ends the block. Fix round 3 (ruling 1): no evidence against a pair, at any
    /// rung.
    Ended,
    /// The ladder ended without recovering (`exhausted`), its rungs having run and failed (or a
    /// busy or screen hold's limit stopped it).
    Failed,
    /// Fix round 3 (ruling 4): the game's update dialog ended a rung's run, which ends the ladder
    /// `exhausted` at Warning: a person is told, and the block's ladder is not climbed again in its
    /// stretch.
    UpdateDialog,
    /// #479 PERSON: a page only a person can deal with ended a rung's run, which ends the ladder
    /// `exhausted` at Warning: the block's ladder is not climbed again in its stretch.
    PersonRequired,
    /// MAINT-HOLD (H8): a page of a game closed for maintenance ended a rung's run, which ends the
    /// ladder `exhausted` at Warning: the block ends and its held recovery is dropped, so the
    /// instance is held by the maintenance deferral alone and a candidate is let through once its
    /// time has passed.
    Maintenance,
    /// A blackout dropped the ladder; `until_unix_ms` is the blackout's end.
    Blackout { until_unix_ms: u64 },
    /// A transient obstacle refused the ladder (its admission's refusal, another ladder that holds
    /// or waits for the instance, a later preparation that superseded its own): no failure of the
    /// recovery, which is held again and tried at the lease sweep's next tick once nothing holds
    /// the instance.
    Transient,
    /// Fix round 2: a holding interruption ended the ladder's climb (`exhausted` at Warning,
    /// `recovery_ladder_interrupted`: a pause, business capacity, a drain or a shutdown): no
    /// failure of the recovery either, which is held again; fix round 3 (ruling 3): as a later
    /// climb of its stretch, paced from this end.
    Interrupted,
}

/// The entry block's reading of the ladder fact `phase`, `climb` saying what its end fact does not;
/// `None` for every fact that tells it nothing (a start, a rung, a cool-down's suppression, which
/// holds the recovery by itself).
fn entry_effect(phase: &RuntimeLifecyclePhase, climb: ClimbEnd) -> Option<EntryEffect> {
    match phase {
        RuntimeLifecyclePhase::RecoveryLadderFinished { ladder_result, .. } => {
            match ladder_result {
                RecoveryLadderOutcome::Recovered | RecoveryLadderOutcome::EnvironmentReady => {
                    Some(EntryEffect::Ended)
                }
                RecoveryLadderOutcome::Exhausted => Some(match climb {
                    ClimbEnd::Ran => EntryEffect::Failed,
                    ClimbEnd::Interrupted => EntryEffect::Interrupted,
                    ClimbEnd::UpdateDialog => EntryEffect::UpdateDialog,
                    ClimbEnd::PersonRequired => EntryEffect::PersonRequired,
                    ClimbEnd::Maintenance => EntryEffect::Maintenance,
                }),
                RecoveryLadderOutcome::Planned => None,
            }
        }
        RuntimeLifecyclePhase::RecoveryLadderSuppressed {
            reason,
            until_unix_ms,
            ..
        } => match reason {
            RecoveryLadderSuppression::Blackout => Some(EntryEffect::Blackout {
                until_unix_ms: *until_unix_ms,
            }),
            RecoveryLadderSuppression::AdmissionDenied
            | RecoveryLadderSuppression::AlreadyRunning
            | RecoveryLadderSuppression::PreparationSuperseded => Some(EntryEffect::Transient),
            RecoveryLadderSuppression::Cooldown => None,
        },
        _ => None,
    }
}

/// One of `pending`'s own ladder phases; a drill's is tagged `drill` (Workflow #390 DRILL-1).
fn ladder_fact_payload(
    owner_epoch: actingcommand_contract::OwnerEpoch,
    pending: &PendingRecoveryLadder,
    phase: RuntimeLifecyclePhase,
) -> RuntimePayloadDraft {
    if pending.drill.is_some() {
        RuntimePayloadDraft::recovery_drill_observed(owner_epoch, phase, AuditInput::new())
    } else {
        RuntimePayloadDraft::lifecycle_observed(owner_epoch, phase, AuditInput::new())
    }
}

/// #411 A56: the kernel's refusal of a recheck's entry comparison (a frame the display gate
/// refuses, an evaluation error), as a failure of the ladder's operation: its code, with the
/// values and the detail it carries.
fn entry_comparison_failure(
    error: &actingcommand_execution_kernel::ContainedTaskError,
) -> RequestFailure {
    let mut failed = RuntimeHostError::relayed_request(
        error.code().as_str(),
        LADDER_OPERATION.as_str(),
        RuntimeErrorCode::BackendOperationFailed,
    );
    if error.has_values() {
        let values = error.outcome();
        failed = failed.with_outcome_values(|_| values.operation(LADDER_OPERATION));
    }
    if let Some(detail) = error.detail() {
        failed = failed.with_native_detail(detail.to_owned());
    }
    RequestFailure::request(failed, RuntimeReceiptState::Failed, None)
}

/// The outcome of a failed rung (ledger revision 3): its reason's outcome; a holding
/// interruption (review L6) is `recovery_ladder_interrupted` (warning) caused by it, so a rung
/// an interruption ended records no error point, as an interrupted climb does not (review L-7).
fn rung_failure_outcome(
    pending: &PendingRecoveryLadder,
    key: &HostKey,
    reason: &'static str,
) -> Outcome {
    let outcome = rung_reason_outcome(pending, key, reason);
    if is_hold_interruption(reason) {
        interrupted(outcome)
    } else {
        outcome
    }
}

/// #411 B37 (A35-S1, design §5.3): the outcome of a rung whose run ended busy: the mapping's
/// key and the final page, the time held since the climb's first busy end and the configured
/// limit, and the wait before the return-home rung runs again (absent when the hold ends).
fn busy_rung_outcome(
    busy: &BusyEnd,
    held_ms: u64,
    limit_ms: u64,
    retry_after_ms: Option<u64>,
) -> Outcome {
    let mut outcome = Outcome::new(HostCode::RecoveryRungBusyOutcome)
        .outcome_key(busy.outcome_key.as_str())
        .held_ms(held_ms)
        .limit_ms(limit_ms);
    if let Some(page_id) = &busy.page_id {
        outcome = outcome.page_id(page_id.as_str());
    }
    if let Some(retry_after_ms) = retry_after_ms {
        outcome = outcome.retry_after_ms(retry_after_ms);
    }
    outcome
}

/// #411 A35 (A35-S2, design §5.3): the outcome of a return-home rung whose failure the settle
/// gate met on a changing screen: the frames probed (`count`) and the largest frame change
/// between two consecutive ones (`score_milli`), the time held since the climb's first
/// "changing" verdict and the configured limit, and the wait before the next probe (absent when
/// the hold ends).
fn screen_changing_outcome(
    (count, score_milli): (usize, u32),
    held_ms: u64,
    limit_ms: u64,
    retry_after_ms: Option<u64>,
) -> Outcome {
    let outcome = Outcome::new(HostCode::RecoveryRungScreenChanging)
        .count(count)
        .score_milli(score_milli)
        .held_ms(held_ms)
        .limit_ms(limit_ms);
    match retry_after_ms {
        Some(retry_after_ms) => outcome.retry_after_ms(retry_after_ms),
        None => outcome,
    }
}

/// `recovery_ladder_interrupted` caused by the holding interruption `cause`.
fn interrupted(cause: Outcome) -> Outcome {
    Outcome::new(HostCode::RecoveryLadderInterrupted).caused_by(cause)
}

/// The outcome of a rung's failure reason: the code it relays, with the instance and lease of
/// a lost key.
fn rung_reason_outcome(
    pending: &PendingRecoveryLadder,
    key: &HostKey,
    reason: &'static str,
) -> Outcome {
    let outcome = Outcome::relayed(reason);
    if spelled(reason, &[HostCode::RecoveryLadderKeyLost.code()]) {
        outcome
            .instance_id(identifier_text(&pending.instance_id))
            .lease_id(identifier_text(&key.token.lease_id()))
    } else {
        outcome
    }
}

/// Workflow #437 LADDER-FRONT: what a return-home rung skipped because the device did not say what is
/// in front is caused by: `application_foreground_unknown`, with why (`ios_front_problem`, and
/// `acib`'s own word, `acib_problem`) where an iOS handset's read gave it. A skip without a cause is
/// one whose device said that something else is in front.
fn front_untold(why: Option<actingcommand_device::IosFrontUnknown>) -> Outcome {
    let unknown = Outcome::new(HostCode::ApplicationForegroundUnknown);
    let Some(why) = why else {
        return unknown;
    };
    let unknown = unknown.ios_front_problem(why.problem);
    match why.acib_problem {
        Some(word) => unknown.acib_problem(word),
        None => unknown,
    }
}

/// The outcome of a skipped rung (ledger revision 3): the registered code of its skip reason.
fn rung_skip_outcome(reason: RecoveryRungSkipReason) -> Outcome {
    Outcome::new(match reason {
        RecoveryRungSkipReason::NoRecoveryPackage => HostCode::RecoveryRungSkippedNoRecoveryPackage,
        RecoveryRungSkipReason::NoStartupPackage => HostCode::RecoveryRungSkippedNoStartupPackage,
        RecoveryRungSkipReason::NoEmulatorControl => HostCode::RecoveryRungSkippedNoEmulatorControl,
        RecoveryRungSkipReason::CaptureUnavailable => {
            HostCode::RecoveryRungSkippedCaptureUnavailable
        }
        RecoveryRungSkipReason::InputUnavailable => HostCode::RecoveryRungSkippedInputUnavailable,
        RecoveryRungSkipReason::AdbUnavailable => HostCode::RecoveryRungSkippedAdbUnavailable,
        RecoveryRungSkipReason::ResourceFence => HostCode::RecoveryRungSkippedResourceFence,
        RecoveryRungSkipReason::BeforeStartRung => HostCode::RecoveryRungSkippedBeforeStartRung,
        RecoveryRungSkipReason::DeviceNotReady => HostCode::RecoveryRungSkippedDeviceNotReady,
        RecoveryRungSkipReason::DrillPlan => HostCode::RecoveryRungSkippedDrillPlan,
    })
}

/// Workflow #390 DRILL-1: the refusal of a drill whose admission was suppressed, by the reason
/// its `recovery_ladder_suppressed` records: the open cool-down window (until `until_unix_ms`),
/// a ladder that holds or waits for the instance, or an admission the rules that stay in code
/// refused (shutdown, a scheduling pause, business capacity, and from Workflow #386 SR-4a3 a
/// blackout: a drill's claim is a ladder's, which a blackout keeps silent). A drill is never a
/// preparation, so those reasons are refused as a closed admission.
fn drill_suppressed(reason: RecoveryLadderSuppression, until_unix_ms: u64) -> RuntimeHostError {
    match reason {
        RecoveryLadderSuppression::Cooldown => RuntimeHostError::request(
            HostCode::RecoveryLadderDrillCoolingDown,
            HostLocation::RecoveryLadderDrill,
            RuntimeErrorCode::LeaseCooldown,
        )
        .with_outcome_values(|outcome| outcome.next_eligible_unix_ms(until_unix_ms)),
        RecoveryLadderSuppression::AlreadyRunning => RuntimeHostError::request(
            HostCode::RecoveryLadderDrillAlreadyRunning,
            HostLocation::RecoveryLadderDrill,
            RuntimeErrorCode::LeaseBusy,
        ),
        RecoveryLadderSuppression::AdmissionDenied
        | RecoveryLadderSuppression::PreparationSuperseded
        | RecoveryLadderSuppression::Blackout => RuntimeHostError::request(
            HostCode::RecoveryAdmissionDenied,
            HostLocation::RecoveryLadderDrill,
            RuntimeErrorCode::RuntimeBusy,
        ),
    }
}

/// LADDER-RENEW (`contracts/runtime-outcomes.md`, "Failure scope"): the failure of a renewal of a
/// ladder's key as the climb meets it. A refusal the scheduler counts among its failures of the
/// whole (its codes on the Global list) is this one renewal's: the key and every other instance
/// are as they were. It is kept with its code, operation and terminal, no longer fatal
/// (`Operation`), so only the ladder's step fails. Any other failure (the ledger's, a clock's, a
/// lock's, a refusal that was not fatal) is returned as it is.
pub(super) fn ladder_renewal_refusal(failure: RequestFailure) -> RequestFailure {
    if global_family(failure.error.code()) != Some(GlobalFamily::SchedulerInvariant) {
        return failure;
    }
    let refused = RuntimeHostError::relayed_request(
        failure.error.code(),
        failure.error.operation(),
        RuntimeErrorCode::InvalidRequest,
    );
    RequestFailure::request(refused, failure.state, failure.terminal)
}

/// #480 PG-2b fix round 1: a failure of a rung's hand-off of its owed startup run
/// (`hand_off_owed_startup_run`), where the ladder can return a Runtime error only: one that
/// poisons the Runtime is fatal.
fn owed_startup_failure(failure: RequestFailure) -> RuntimeHostError {
    if failure.poison_runtime {
        (*failure.error).into_fatal()
    } else {
        *failure.error
    }
}

/// Review L6 (#666): whether a rung's failure reason ended the rung rather than being its own
/// failure: a reason `ladder_hold_interrupted` gives; a renewal refusal of the key
/// (`lease_expired`, `lease_missing`), which its next holding check reports as the key lost; or
/// a rung run that a scheduling pause's drain cancelled (`contained_task_paused`, which only the
/// pause drain sets). These are the interruptions of §2.2b A3–A6, and A9's
/// (`device_link_lost`, Workflow #398 RD-2).
fn is_hold_interruption(reason: &str) -> bool {
    spelled(
        reason,
        &[
            HostCode::DeviceLinkLost.code(),
            HostCode::RecoveryLadderShutdownRequested.code(),
            HostCode::RecoveryLadderDrainRequested.code(),
            HostCode::RecoveryAdmissionDenied.code(),
            actingcommand_contract::RuntimeErrorCode::ContainedTaskPaused.code(),
            HostCode::RecoveryLadderKeyLost.code(),
            actingcommand_contract::RuntimeErrorCode::LeaseExpired.code(),
            actingcommand_contract::RuntimeErrorCode::LeaseMissing.code(),
        ],
    )
}

/// The skip a rung package's entry refusal stands for: a known unavailable capture or input
/// channel, or an ADB baseline that does not answer. Workflow #398 RD-4 (model-398 §6.4, §6.5):
/// a handset's device-state gate holding the run before its first step (a keyguard waiting for
/// a person, heat, a low battery off power, another application in front, and since Workflow #515
/// NO-WAKE a screen that waits for a person to wake it) is the rung's entry held,
/// `device_not_ready`, skipped or failed as `rules.entry_unavailable` says.
fn recovery_entry_skip(code: &str) -> Option<RecoveryRungSkipReason> {
    if spelled(
        code,
        &[
            actingcommand_device::codes::DeviceStateCode::DeviceLocked.code(),
            actingcommand_device::codes::DeviceStateCode::DeviceAsleep.code(),
            crate::codes::DeviceStateHostCode::ThermalHold.code(),
            crate::codes::DeviceStateHostCode::BatteryLow.code(),
            crate::codes::DeviceStateHostCode::InUse.code(),
        ],
    ) {
        return Some(RecoveryRungSkipReason::DeviceNotReady);
    }
    if spelled(code, &[HostCode::RecoveryCaptureUnavailable.code()]) {
        Some(RecoveryRungSkipReason::CaptureUnavailable)
    } else if spelled(code, &[HostCode::RecoveryInputUnavailable.code()]) {
        Some(RecoveryRungSkipReason::InputUnavailable)
    } else if spelled(
        code,
        &[
            HostCode::StartupPackageAdbNotReady.code(),
            HostCode::RecoveryLadderAdbNotReady.code(),
        ],
    ) {
        Some(RecoveryRungSkipReason::AdbUnavailable)
    } else {
        None
    }
}

/// Workflow #369-1: an ADB child or pipe cleanup left unconfirmed during a readiness check is
/// not a "not yet". Workflow #387 D1c-G: it is the unconfirmed failure the instance's fence is
/// caused by (`fence_recovery_adb`); only where no fence may take it is it the Runtime's fatal.
fn recovery_adb_fault(
    pending: &PendingRecoveryLadder,
    error: &actingcommand_device::DeviceError,
) -> RuntimeHostError {
    let mut fatal = RuntimeHostError::fatal(
        HostCode::RecoveryReadinessAdbUnconfirmed,
        LADDER_OPERATION,
        RuntimeErrorCode::RuntimeHalted,
    )
    .with_native_detail(format!(
        "instance_alias={}; adb_failed={error}",
        pending.instance_alias
    ));
    fatal.lifecycle.instance_id = Some(pending.instance_id);
    fatal.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
    fatal
}

#[cfg(test)]
mod tests;
