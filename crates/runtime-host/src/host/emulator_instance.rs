// SPDX-License-Identifier: AGPL-3.0-only

//! Emulator instance control (`RuntimeOperation::ControlEmulatorInstance`, Runtime slice
//! #316-B).
//!
//! One explicit User+Ui or Cli request drives the provider's documented `control` surface:
//! once for `start` and `stop`; for `restart` (Workflow #381 B F1′, review M1) a Stop phase and
//! then a Start phase under one instance admission guard, each through the same drive path and
//! each recording its own `command.received` and `command.validated` under the restart's links,
//! as the ladder's emulator-restart rung does; the vendor's restart verb is never dispatched.
//! The Start follows a confirmed Stop or a Stop whose readiness wait expired, never another
//! Stop failure (F3).
//!
//! Workflow #369 H-4 (S6b): the request is an operator claim on the instance's key. It waits at
//! most `EMULATOR_CONTROL_CLAIM_WAIT_MS` for its turn in the instance's one queue (W-3; not
//! granted in time it is refused `lease_queue_expired` and nothing is driven), and it is granted
//! on a stopped (pending) instance too (Q-2a). It holds the key through the Stop, the Start, the
//! ADB baseline and the preparation, renewing it before the provider step (the Stop's or the
//! Start's bound) and before the preparation (Q-5, B1; review L-3); a refused renewal ends the
//! hold with the renewal's own code. The call-site fence admits the control's own key (lease id
//! and holder id, unexpired, no destructive step open; otherwise `emulator_control_busy`). The
//! instance's retained device session is closed first for every action under that key while the
//! daemon keeps running (a session must not outlive the endpoint it was opened on). The
//! provider is driven outside the fact write gate and outside any device session, with the
//! instance's admission guard held, so no keyless observe meets the changing emulator. After
//! `start` / `restart` the preparation phase reopens the session on the control's key and keeps
//! it open (Workflow #191 H: the session belongs to the instance and only an external command
//! disconnects it); after `stop` nothing reopens it.
//!
//! Slice #316-B2: a discovery-bound instance may be registered with a PENDING endpoint (it
//! was stopped at startup). After a successful Start the registry and the host record are
//! bound to the discovered host and the reported port while the admission guard is still
//! held, and one more `runtime.instance_bound` event records the binding; after `Stop` they
//! return to pending. A running outcome without a port fails typed
//! (`emulator_control_endpoint_unresolved`) instead of guessing.
//!
//! Every request is recorded intent -> result: `client.cli_command` / `client.ui_action` plus
//! `command.received`, then `command.validated` (Performed) on success, or `command.rejected`
//! plus one `runtime.failed` whose outcome links the bounded Sensitive vendor output as
//! `foreign_mumu_manager_error` with the tool's exit code (`exit_code`, never an OS error), and
//! a typed primary detail. Success also
//! records the instance program fact `device.connected` (and, after `Stop`, invalidates it
//! with `device_closed`). Workflow #381 B F4 (review M3): after a failed provider control the
//! instance's state is read once (bounded) and applied before the failure is recorded; a
//! failed restart records one `command.rejected` and one `runtime.failed` for both phases
//! (`emulator_restart_stop_failed` / `emulator_restart_start_failed`, coordinator answer D2).
//!
//! Slice #316-B4: the stuck-recovery ladder's emulator-restart rung drives the same action
//! through `drive_emulator_control_while_guarded` after recording its own `command.received`
//! intent. Workflow #369-1: on that recovery path this module neither prepares the connection
//! nor schedules the startup package; the rung's own readiness wait does both. Workflow #369
//! H-3: the rung runs on the ladder's key, which the fence admits (lease id and holder id, no
//! destructive step) and under which the retained session is closed; the ladder renews it.
//!
//! Workflow #369 H-4, M6 (S6b): the control's hold ends with its release. After a `start` /
//! `restart` (#411 A50: whether or not its preparation passed; #411 A71: also while a pause
//! holds the instance), an instance with a startup package hands the key to the package's claim
//! on that release, through the gate (`hand_off_startup_package`), so no dispatch can see the
//! instance free between the start and the startup run; behind a closed gate the claim waits
//! queued and runs after the resume. A hold that hands no startup claim over (a stop) first
//! cancels the instance's queued startup claims (coordinator ruling on review #716). A failed
//! preparation's admitted ladder (`record_preparation_finished`) gets the key straight from the
//! release (H-1, P1; `release_to_preparation_ladder`), the startup claim waiting queued behind
//! it. Workflow #369 S6c: so does a failed control that hands no startup claim over, a provider
//! step that itself failed included (the same ruling, item 1; merge ledger :529).
//!
//! Workflow #369 S6c (H-5): an autostart claim drives the same start path on its own key
//! (`drive_configured_start`), and a start it refuses before driving anything records the same
//! failure pair (`refuse_configured_start`). emu-watch (Alice's ruling 35): a scheduling pause does
//! not withhold the startup package of that configured start: its claim waits queued behind the
//! pause as a gated entry and runs after the resume. And an operator emulator control of an
//! instance is a person acting on it: the emulator watch forgets the restarts it made there.
//!
//! #411 A50 (the production host on 10-21, after an emulator restart): an operator `start` or
//! `restart` (and the autostart's start, which drives the same path) of an instance that has a
//! startup package queues it whether or not the connection preparation passed, since the game the
//! package starts is what a capture by package needs. #411 A71 (10-24: a start under a pause
//! whose package A50 withheld never ran after the resume): a scheduling pause that holds the
//! instance (its own or the global one) no longer withholds it; the package's claim waits queued
//! behind the pause, as a configured start's does, and runs after the resume, and the answer
//! says which pause holds it (`startup_package_withheld`). A restart launches only after the old
//! VM has exited: when its Stop's readiness wait expired, the restart reads the emulator status
//! as A48's self-check does (the bounded read after the failure first, then one read every
//! `ADB_BASELINE_POLL_INTERVAL` on the Runtime clock) until it reads stopped, at most
//! `emulator_control.restart_exit_wait_ms` (the configuration in effect); still running at the
//! bound, the restart fails `emulator_restart_previous_instance_running` and launches nothing.
//! This holds for the operator's restart and the ladder's emulator-restart rung alike, whose
//! Stop goes through the same drive; the key is renewed to the wait's bound first.
//!
//! #503 EMU-UNSTOP (0.12.128; the owner on 2026-12-03: a hung emulator may be recovered by the
//! Runtime itself; `contracts/emulator-control.md`, "Restart"). While
//! `emulator_control.end_unstoppable_instance` is true (the default), every Stop of any kind first
//! reads the instance's own processes through the provider, ending nothing
//! (`emulator_instance_processes_read`, a record under the instance and a daemon line), and keeps
//! the time the Stop is sent. A restart whose old emulator still runs at its bound then ends the
//! instance's one own emulator process (the provider reads again and ends exactly one with nothing
//! in doubt, by its id and creation time; `emulator_instance_process_ended`), renews the key to the
//! bound again and reads the status again for at most the same bound; it launches only once it
//! reads stopped, its Stop's failure carrying `ended_process_count`. Nothing ended, or still
//! running after the end, it fails `emulator_restart_previous_instance_running` as before, with
//! `instance_process_problem`. The virtual machine is never ended; a person's, an agent's or the
//! Lab's single `stop`, any other Stop failure and a `start` end nothing. With the key false nothing
//! of this is read or recorded.
//!
//! EMU-HANG H1 (0.12.139; the coordinator's rulings of 12-06: an idle Stop that could not stop a
//! hung emulator was sent again and again and failed each time, until a person's restart ended the
//! instance's emulator process). An automatic single Stop, the idle action's `stop_emulator`
//! (relief's stop goes through it too, `drive_idle_stop`), whose readiness wait expired waits for
//! the old emulator to exit as a restart's Stop does (`await_previous_instance_exit`, the key
//! renewed to the wait's bound first, the end of the instance's one own emulator process at the
//! bound while `emulator_control.end_unstoppable_instance` is true). Read stopped, the Stop counts
//! as stopped and ends as one that returned the emulator stopped does (the start gate's share of it
//! ended, `emulator_stop_process_unverified`, the endpoint back to pending, the facts invalidated,
//! `command.validated`), so the idle action is done. Still running, it fails as before with its
//! `emulator_control_wait_timeout`, which then carries why nothing let it stop
//! (`instance_process_problem`: `unread` with the key false, and `os_error`,
//! `ended_process_count`). Fix round 1: H5, before the wait the key is renewed to its bound and the
//! last status read (`MuMuManager info`, 10 s), and before the end to the end, the second wait and
//! its last read, never after the end (a restart's wait alike); H6, an automatic Stop ends nothing
//! of an instance a scheduling pause or an operator's request has come to hold since it was sent
//! (`instance_held`). EMU-HANG H4: a person's control forgets the emulator watch's restarts
//! only once its key is granted, so a control refused before (`lease_queue_expired`, a hazard of
//! the emulator host) leaves the watch's bound as it was.

use super::emulator_autostart::{AutomaticStartHold, KeyedStart};
use super::emulator_name::{EmulatorNameVerdict, NAME_CHECK_MS};
use super::failure_scope::Contained;
use super::host_claims::HostKey;
use super::lease::HostClaim;
use super::recovery_ladder::{PendingRecoveryLadder, ladder_renewal_refusal};
use super::resource_close::lapsed_key_refusal;
use super::runtime_facts::{TASK_GAME_FACT_KEY, TASK_PAGE_FACT_KEY, TASK_SERVER_FACT_KEY};
use super::startup_package::PendingStartupPackage;
use super::*;
use crate::codes::HostCode;
use crate::codes::HostLocation;
use crate::codes::InstanceProcessProblem;
use crate::{DeviceProcessPresence, EmulatorControlFailure, EmulatorControlOutcome, InstanceState};
use actingcommand_contract::codes::{ContractLocation, RuntimeErrorCode};
use actingcommand_contract::outcome::{Location, Outcome, VocabularyToken};
use actingcommand_contract::{
    CONNECTION_PREPARATION_WAIT_MS, EmulatorInstanceAction, EmulatorRunningState, FactValue,
    StartupPackageWithheld,
};
use actingcommand_device::InstanceProcessEnd;
use actingcommand_device::codes::DeviceStage;
use actingcommand_execution_kernel::ExecutionKernelLocation;

/// Workflow #369 H-4 (S6b): an operator's emulator Stop, its key renewed to this bound and the
/// margin before the provider step (review L-3; Workflow #381 B, coordinator answer D3): the
/// control bound 60 s + the readiness wait 120 s + the last `info` poll 10 s + the last process
/// listing 10 s (F2) + the state read after a failure and its confirmation (20 s) = 220 s. A
/// recovery ladder's rung 3 takes its own bounds from the `recovery_ladder` configuration
/// (Workflow #387 D1c).
const OPERATOR_STOP_BOUND_MS: u64 = 200_000 + NAME_CHECK_MS;
/// Start: 60 + 120 s, a last readiness read and confirmation, then 30 s for ADB.
const OPERATOR_START_BOUND_MS: u64 = 210_000 + NAME_CHECK_MS;
/// Workflow #369 Q-5 (B1): an operator's hold renews to a step's bound plus this margin.
const OPERATOR_HOLD_MARGIN_MS: u64 = 5_000;
/// #503 EMU-UNSTOP: what the end of an instance's own emulator process is allowed (the provider's
/// read afresh and the end, which waits at most 1 s); the client's receipt wait of a restart
/// allows the same.
const PROCESS_END_ALLOWANCE_MS: u64 = 5_000;

/// The whole dispatch, including the name check and any status confirmation. The ladder's
/// configured provider bound can be longer; it must never shorten this fence.
pub(super) fn control_step_ms(action: EmulatorInstanceAction) -> u64 {
    let provider_ms = if action == EmulatorInstanceAction::Stop {
        OPERATOR_STOP_BOUND_MS.saturating_add(PROCESS_END_ALLOWANCE_MS)
    } else {
        OPERATOR_START_BOUND_MS
    };
    provider_ms.saturating_add(NAME_CHECK_MS)
}

/// A restart phase as a token of the catalog vocabulary `emulator_restart_phase` (ledger
/// revision 3: the `restart_phase` value of a failed restart's outcome).
#[derive(Clone, Copy)]
struct RestartPhaseToken(&'static str);

impl VocabularyToken for RestartPhaseToken {
    const VOCABULARY: &'static str = "emulator_restart_phase";

    fn token(self) -> &'static str {
        self.0
    }
}

/// How a restart's Stop ended, as a token of the catalog vocabulary `emulator_stop_result`.
#[derive(Clone, Copy)]
struct StopResultToken(&'static str);

impl VocabularyToken for StopResultToken {
    const VOCABULARY: &'static str = "emulator_stop_result";

    fn token(self) -> &'static str {
        self.0
    }
}

/// The `stop_result` of a confirmed Stop.
const STOP_RESULT_CONFIRMED: StopResultToken = StopResultToken("confirmed");

/// The other tokens of the vocabulary `emulator_stop_result`: the stage a Stop failed at, and
/// the token its result takes (Workflow #378 A2-P: an explicit table, where the token was the
/// last part of a dotted stage).
const STOP_RESULT_STAGES: [(Location, &str); 18] = [
    // The default stage of a failure without a device diagnostic (acceptance H-L7).
    (HostLocation::MumuManagerControl.location(), "control"),
    (
        DeviceStage::MumuManagerControlExit.location(),
        "control_exit",
    ),
    (
        DeviceStage::MumuManagerControlErrcode.location(),
        "control_errcode",
    ),
    (
        DeviceStage::MumuManagerLaunchError.location(),
        "launch_error",
    ),
    (
        DeviceStage::MumuManagerWaitTimeout.location(),
        "wait_timeout",
    ),
    (DeviceStage::MumuManagerRun.location(), "run"),
    (DeviceStage::MumuManagerTimeout.location(), "timeout"),
    (DeviceStage::MumuManagerPath.location(), "path"),
    (DeviceStage::MumuManagerErrcode.location(), "errcode"),
    (DeviceStage::MumuManagerEntry.location(), "entry"),
    (DeviceStage::MumuManagerExit.location(), "exit"),
    (DeviceStage::MumuManagerShape.location(), "shape"),
    (DeviceStage::MumuManagerDecode.location(), "decode"),
    (DeviceStage::MumuManagerJson.location(), "json"),
    (
        DeviceStage::MumuManagerOutputBound.location(),
        "output_bound",
    ),
    (
        HostLocation::EmulatorControlBinding.location(),
        "unavailable",
    ),
    (
        ExecutionKernelLocation::EmulatorControlSupport.location(),
        "unsupported",
    ),
    (
        HostLocation::EmulatorControlRegistration.location(),
        "unregistered",
    ),
];

/// The vocabulary token of the stage a Stop failed at; `None` for a stage the table does not
/// list, which the outcome then leaves out.
fn stop_result_token(stage: Location) -> Option<StopResultToken> {
    STOP_RESULT_STAGES
        .iter()
        .find(|(location, _)| *location == stage)
        .map(|&(_, token)| StopResultToken(token))
}

/// A Stop's process check as a token of the catalog vocabulary `device_process_presence`.
#[derive(Clone, Copy)]
struct ProcessPresenceToken(DeviceProcessPresence);

impl VocabularyToken for ProcessPresenceToken {
    const VOCABULARY: &'static str = "device_process_presence";

    fn token(self) -> &'static str {
        self.0.as_str()
    }
}

const CONTROL_OPERATION: ContractLocation = ContractLocation::ControlEmulatorInstance;
/// Workflow #369 Q-2, H-4: how long an operator emulator control waits for its turn in the
/// instance's queue before it is refused `lease_queue_expired` (the client's receipt wait adds
/// it, `client.rs`).
const EMULATOR_CONTROL_CLAIM_WAIT_MS: u64 = 5_000;
pub(super) const DEVICE_CONNECTED_FACT_KEY: &str = "device.connected";
/// The provider control's readiness wait expired (`mumu_manager_wait_timeout`).
pub(super) const EMULATOR_CONTROL_WAIT_TIMEOUT: &str =
    HostCode::EmulatorControlWaitTimeout.as_str();
/// Every other failure of the provider control once it was dispatched or refused by the tool.
const EMULATOR_CONTROL_FAILED: &str = HostCode::EmulatorControlFailed.as_str();
/// Longest wait for adbd after the vendor reports the instance running (#316-B3); a
/// self-check's recognition of a running emulator waits the same (#411 A48).
pub(super) const ADB_BASELINE_WAIT: Duration = Duration::from_secs(30);
pub(super) const ADB_BASELINE_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// A performed control action: its result terminal and, after `start` / `restart` of an
/// instance with a startup package, that package with its scheduling intent recorded, which the
/// control's release hands its key to (Workflow #369 H-4, S6b); after a failed preparation, the
/// ladder it admitted, which the release hands the key to instead (H-1, P1).
pub(super) struct EmulatorControlDriven {
    pub(super) outcome: EmulatorControlOutcome,
    adb_wait_ms: u64,
    /// Workflow #381 B: a restart's Stop phase provider time (0 for a single action), so the
    /// result's `elapsed_ms` stays the whole request's.
    stop_ms: u64,
    pub(super) terminal: TerminalEvent,
    pub(super) startup_package: Option<PendingStartupPackage>,
    /// #411 A50: why no startup package was queued although the instance has one.
    startup_withheld: Option<StartupPackageWithheld>,
    ladder: Option<PendingRecoveryLadder>,
}

/// A failed operator control (Workflow #369 S6b): the request's failure and, for a restart
/// whose Stop failed while its Start succeeded (Workflow #381 B D2 (c)), the startup package the
/// Start's success path scheduled, or the ladder its failed preparation admitted, which the key
/// still goes to after the failure record.
struct FailedControl {
    failure: RequestFailure,
    startup_package: Option<Box<PendingStartupPackage>>,
    ladder: Option<Box<PendingRecoveryLadder>>,
}

impl From<RequestFailure> for FailedControl {
    fn from(failure: RequestFailure) -> Self {
        Self {
            failure,
            startup_package: None,
            ladder: None,
        }
    }
}

impl From<RuntimeHostError> for FailedControl {
    fn from(error: RuntimeHostError) -> Self {
        RequestFailure::poison_without_terminal(error).into()
    }
}

/// Who drives one control action and on which key (Workflow #381 B, coordinator answer D2;
/// Workflow #369 H-3, H-4).
enum ControlMode<'key> {
    /// An operator `start` or `stop` on its claim's key, which the action renews before its
    /// provider step and before its preparation: the action records its own failure.
    Operator(&'key mut HostKey),
    /// A phase of an operator restart on the restart's claim key, renewed as an operator
    /// action's: a failure the Runtime survives is returned unrecorded, so the restart records
    /// one failure for the request, under the restart's action.
    RestartPhase(&'key mut HostKey),
    /// The ladder's emulator-restart rung on its key, which the ladder renews itself (but for
    /// the restart's wait for the old VM, #411 A50): the action records its own failure.
    Ladder(&'key mut HostKey),
    /// emu-watch: an autostart claim's configured start on its key, as an operator `start`,
    /// except that a scheduling pause does not withhold the startup package (Alice's ruling 35:
    /// the pause holds it queued as a gated entry until the resume). #480 PG-1 fix round 3:
    /// `intent_recorded` is false until the start's `command.received` is written, which comes
    /// only after the last ask of the hold, just before the provider's Start
    /// (`drive_configured_control`); a failure before it is returned unrecorded, so that its
    /// intent is written first.
    Configured {
        key: &'key mut HostKey,
        intent_recorded: bool,
        watch: bool,
    },
    /// EMU-HANG H1: the idle action's `stop_emulator` (relief's stop among them) on its claim's
    /// key, as an operator `stop` in every step, except that a Stop whose readiness wait expired
    /// waits for the old emulator to exit as a restart's Stop does, and counts as stopped once it
    /// reads stopped.
    AutomaticStop(&'key mut HostKey),
}

impl ControlMode<'_> {
    fn token(&self) -> &LeaseToken {
        match self {
            Self::Operator(key)
            | Self::RestartPhase(key)
            | Self::Ladder(key)
            | Self::Configured { key, .. }
            | Self::AutomaticStop(key) => &key.token,
        }
    }

    /// The operator's claim key; `None` on the ladder's rung.
    fn operator_key(&self) -> Option<&HostKey> {
        match self {
            Self::Operator(key)
            | Self::RestartPhase(key)
            | Self::Configured { key, .. }
            | Self::AutomaticStop(key) => Some(&**key),
            Self::Ladder(_) => None,
        }
    }

    /// emu-watch: an autostart claim's configured start.
    fn configured(&self) -> bool {
        matches!(self, Self::Configured { .. })
    }

    /// #480 PG-1 fix round 3: a configured start whose `command.received` is not written yet.
    fn intent_pending(&self) -> bool {
        matches!(
            self,
            Self::Configured {
                intent_recorded: false,
                ..
            }
        )
    }

    fn restart_phase(&self) -> bool {
        matches!(self, Self::RestartPhase(_))
    }

    /// The action a failure is recorded under: a restart phase's is the restart's.
    fn record_action(&self, action: EmulatorInstanceAction) -> EventAction {
        if self.restart_phase() {
            EmulatorInstanceAction::Restart.event_action()
        } else {
            action.event_action()
        }
    }

    /// #411 A50: a phase of a restart, the operator's or the ladder's rung.
    fn restarts(&self) -> bool {
        matches!(self, Self::RestartPhase(_) | Self::Ladder(_))
    }

    /// EMU-HANG H1: an automatic single Stop (the idle action's `stop_emulator`).
    fn automatic_stop(&self) -> bool {
        matches!(self, Self::AutomaticStop(_))
    }

    /// #411 A50, EMU-HANG H1: a Stop whose readiness wait expired waits for the old emulator to
    /// exit: a restart's, or an automatic single Stop.
    fn awaits_exit(&self) -> bool {
        self.restarts() || self.automatic_stop()
    }

    /// Workflow #511 HOSTDESK-4: an automatic start's (an autostart claim's configured start, the
    /// ladder's rung), whose records of the emulator host program are also report lines, as its
    /// placement's.
    fn automatic(&self) -> bool {
        matches!(self, Self::Configured { .. } | Self::Ladder(_))
    }

    /// #411 A50: before a restart waits for its old VM to exit, the key is renewed to the wait's
    /// bound, whoever holds it (the ladder renews its key only before its own steps). Workflow
    /// #511 HOSTDESK-4: and before a Start's launch is dispatched a second time after the rule of
    /// the withdrawal ended the host program, to the Start's bound. LADDER-RENEW: a renewal of the
    /// ladder's key that the scheduler refuses fails the rung alone, as one the ladder makes itself
    /// does (`ladder_renewal_refusal`).
    fn renew_for_exit_wait(
        &mut self,
        host: &HostShared,
        bound_ms: u64,
    ) -> Result<(), RequestFailure> {
        let lease_ttl_ms = bound_ms.saturating_add(OPERATOR_HOLD_MARGIN_MS);
        match self {
            Self::Ladder(key) => host
                .renew_host_key(key, lease_ttl_ms)
                .map_err(ladder_renewal_refusal),
            Self::Operator(key)
            | Self::RestartPhase(key)
            | Self::Configured { key, .. }
            | Self::AutomaticStop(key) => host.renew_host_key(key, lease_ttl_ms),
        }
    }

    /// Workflow #369 Q-5 (B1; review L-3): an operator hold renews before a step whose bound
    /// may exceed what is left of its key; the ladder renews its own key.
    fn renew(&mut self, host: &HostShared, bound_ms: u64) -> Result<(), RequestFailure> {
        match self {
            Self::Operator(key)
            | Self::RestartPhase(key)
            | Self::Configured { key, .. }
            | Self::AutomaticStop(key) => {
                host.renew_host_key(key, bound_ms.saturating_add(OPERATOR_HOLD_MARGIN_MS))
            }
            Self::Ladder(_) => Ok(()),
        }
    }
}

/// A failed control action.
enum ControlFailure {
    /// Recorded, or one the Runtime does not survive.
    Request(RequestFailure),
    /// A restart phase's failure, not recorded yet; #480 PG-1 fix round 3: or a configured
    /// start's before its `command.received` is written.
    Unrecorded(Box<UnrecordedControl>),
}

impl From<RequestFailure> for ControlFailure {
    fn from(failure: RequestFailure) -> Self {
        Self::Request(failure)
    }
}

impl From<RuntimeHostError> for ControlFailure {
    fn from(error: RuntimeHostError) -> Self {
        Self::Request(RequestFailure::poison_without_terminal(error))
    }
}

/// A restart phase's failure as the restart records it.
struct UnrecordedControl {
    error: RuntimeHostError,
    state: RuntimeReceiptState,
    effect: EffectDisposition,
    /// Present when the provider control itself failed: the device failure and the state the
    /// bounded read after it observed (review M3).
    provider: Option<ProviderControlFailure>,
}

struct ProviderControlFailure {
    failure: Box<EmulatorControlFailure>,
    observed: Option<InstanceState>,
    /// #503 EMU-UNSTOP: how many of the instance's own emulator processes a restart's Stop ended
    /// before its old emulator read stopped (0 or 1).
    ended_processes: u32,
}

/// #503 EMU-UNSTOP: what the end of an instance's own emulator process did.
enum ProcessEndStep {
    /// The one process was ended.
    Ended,
    /// Nothing was ended: why, and the system's error when it refused the end.
    Untouched {
        problem: InstanceProcessProblem,
        os_error: Option<u32>,
    },
}

/// #503 EMU-UNSTOP: why a restart still running at its bound fails after its end step: the
/// problem, the system's error and how many processes it ended. EMU-HANG H1: and why an automatic
/// single Stop does.
struct Unstopped {
    problem: InstanceProcessProblem,
    os_error: Option<u32>,
    ended: u32,
}

/// EMU-HANG H1: what the wait for the old emulator's exit found, for the Stop that waited
/// (`await_previous_instance_exit`).
enum PreviousExit {
    /// The status read stopped: how many of the instance's own emulator processes were ended first
    /// (0 or 1) and how long the wait took, the end included.
    Exited { ended: u32, waited_ms: u64 },
    /// An automatic single Stop's emulator still ran at the bound (a restart's fails there with
    /// its own code instead): why nothing let it stop; none when a shutdown was requested.
    Running(Option<Unstopped>),
}

/// A restart phase whose provider control failed with one of the two codes an operator
/// restart reports under its own codes (F4): the cause, its effect and the device failure.
struct WrappedFailure {
    code: HostCode,
    effect: EffectDisposition,
    provider: ProviderControlFailure,
}

impl UnrecordedControl {
    /// The failure as one a restart reports under its own code, or itself when it is any other
    /// failure (a busy fence, a session close, a rebinding, an ADB baseline), which a restart
    /// records as it stands.
    fn into_wrapped(self: Box<Self>) -> Result<WrappedFailure, Box<Self>> {
        let code = match self.error.code() {
            EMULATOR_CONTROL_WAIT_TIMEOUT => HostCode::EmulatorControlWaitTimeout,
            EMULATOR_CONTROL_FAILED => HostCode::EmulatorControlFailed,
            _ => return Err(self),
        };
        let failure = *self;
        match failure.provider {
            Some(provider) => Ok(WrappedFailure {
                code,
                effect: failure.effect,
                provider,
            }),
            None => Err(Box::new(UnrecordedControl {
                error: failure.error,
                state: failure.state,
                effect: failure.effect,
                provider: None,
            })),
        }
    }
}

/// The last observed state of an instance, as a failed restart reports it (F4).
#[derive(Clone, Copy)]
struct ObservedState {
    process_started: bool,
    android_started: bool,
    adb_port_present: bool,
}

impl ObservedState {
    fn of(state: &InstanceState) -> Self {
        Self {
            process_started: state.process_started,
            android_started: state.android_started,
            adb_port_present: state.adb_port.is_some(),
        }
    }

    /// A confirmed Start: running means Android started.
    fn running(outcome: &EmulatorControlOutcome) -> Self {
        Self {
            process_started: outcome.process_started,
            android_started: outcome.running,
            adb_port_present: outcome.adb_port.is_some(),
        }
    }

    /// The bounded read after the failure, else the failure's last observation.
    fn after(provider: &ProviderControlFailure) -> Option<Self> {
        provider
            .observed
            .as_ref()
            .or(provider.failure.last_state.as_ref())
            .map(Self::of)
    }
}

/// How the Start phase of a restart whose Stop failed ended, with its time.
enum StartAfterStop<'a> {
    NotDispatched,
    Confirmed(&'a EmulatorControlDriven, u64),
    /// The last state the failed Start observed, when it is known.
    Failed(Option<ObservedState>, u64),
}

/// The tokens of a failed operator restart (F4.1), written into the failure record's primary
/// detail.
struct RestartReport<'a> {
    code: HostCode,
    phase: &'static str,
    stop_result: Option<StopResultToken>,
    stop_ms: u64,
    start_ms: Option<u64>,
    state: Option<ObservedState>,
    device_process_present: DeviceProcessPresence,
    /// #503 EMU-UNSTOP: how many of the instance's own emulator processes the Stop ended.
    ended_processes: u32,
    /// The failing phase: its control code is the `cause`, its device failure the detail.
    failure: &'a WrappedFailure,
    effect: EffectDisposition,
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The stage a provider control failed at: its device diagnostic's, else the default
/// `mumu_manager_control` (acceptance H-L7).
fn failure_stage(failure: &EmulatorControlFailure) -> Location {
    failure
        .error
        .diagnostic()
        .map_or(HostLocation::MumuManagerControl.location(), |diagnostic| {
            diagnostic.stage()
        })
}

/// The canonical spelling of an instance id, for an outcome's `instance_id` value.
fn instance_token(instance_id: InstanceId) -> String {
    match serde_json::to_value(instance_id) {
        Ok(serde_json::Value::String(text)) => text,
        _ => String::new(),
    }
}

impl HostShared {
    /// `ControlEmulatorInstance`. Workflow #369 H-4 (S6b): after its intent is recorded, the
    /// request waits for the instance's key as an operator claim (`await_emulator_control_claim`)
    /// and drives the action on it under the instance's admission guard; its release then ends
    /// the hold (`end_emulator_control_hold`). A failure the Runtime survives releases the key
    /// as a failed lease end does; an unconfirmed close keeps it (`cleanup_composite_failure`).
    pub(super) fn control_emulator_instance(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        action: EmulatorInstanceAction,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        let links = self.append_client_command_intent(
            original,
            request,
            resolved.instance_id(),
            action.event_action(),
            None,
        )?;
        // Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not
        // resolve" and "The emulator under a number"): no emulator is known for the instance's entry,
        // or another than its own is under its number, so there is none to control; refused before its
        // claim and before the emulator host program is placed.
        if let Some(refusal) = resolved.unresolved_emulator() {
            let error = no_own_emulator(resolved.instance_id(), refusal.clone());
            return match self.emulator_control_failure(
                links,
                action.event_action(),
                error,
                RuntimeReceiptState::Denied,
                EffectDisposition::NotPerformed,
            ) {
                Ok(failure) | Err(failure) => Err(failure),
            };
        }
        // Workflow #511 HOSTDESK-2 (the owner's ruling): a start or restart while where
        // the emulator host program runs is a danger state is refused before its claim, nothing
        // driven; a read that cannot tell, or a setting not met, refuses nothing. A stop never
        // asks. HOSTDESK-3: a start or restart that passes places the host program on the
        // setting's desktop first, which never refuses it.
        if matches!(
            action,
            EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart
        ) {
            if let Some(hazard) = self
                .start_hazard(resolved.instance_id(), instance_alias, false)
                .map_err(RequestFailure::poison_without_terminal)?
            {
                return Err(self.refuse_control_for_hazard(
                    links,
                    action,
                    resolved.instance_id(),
                    instance_alias,
                    &hazard,
                ));
            }
            self.place_emulator_host(resolved.instance_id(), instance_alias, false)
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        let mut key = self.await_emulator_control_claim(original, &resolved, connection_id)?;
        // emu-watch (R3): a person's emulator control of the instance clears the restarts the
        // emulator watch made there, so a used-up bound holds the instance no longer. EMU-HANG H4:
        // only once its key is granted; a control refused before it did nothing.
        if let Err(error) = self.forget_watch_restarts(resolved.instance_id()) {
            let failure = RequestFailure::poison_without_terminal(error);
            return Err(self.end_failed_emulator_control(request, key, failure.into()));
        }
        // The binding is read again on the key: another control may have changed it meanwhile.
        let driven = match self.resolve_instance(instance_alias) {
            Ok(resolved) if action == EmulatorInstanceAction::Restart => {
                self.drive_emulator_restart(&resolved, links, &mut key)
            }
            Ok(resolved) => self.drive_emulator_control(&resolved, links, action, &mut key, false),
            Err(failure) => Err(failure.into()),
        };
        let mut driven = match driven {
            Ok(driven) => driven,
            Err(failed) => return Err(self.end_failed_emulator_control(request, key, failed)),
        };
        // Slice #316-B3: after `start` / `restart` the configured startup package is only
        // scheduled (intent event + the key handed to its claim, or the claim queued; Workflow
        // #369 H-4, S6b); it runs on the instance's worker.
        let startup_package = match self.end_emulator_control_hold(
            request,
            &key,
            driven.startup_package.take(),
            driven.ladder.take(),
        ) {
            Ok(startup_package) => startup_package,
            Err(failure) => {
                return Err(self.cleanup_composite_failure(key.token, key.connection_id, failure));
            }
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(driven.terminal),
            result: RuntimeResult::EmulatorInstanceControlled {
                instance_alias: instance_alias.to_owned(),
                action,
                instance_index: driven.outcome.instance_index,
                running: driven.outcome.running,
                adb_port: driven.outcome.adb_port,
                elapsed_ms: driven
                    .stop_ms
                    .saturating_add(driven.outcome.elapsed_ms)
                    .saturating_add(driven.adb_wait_ms),
                startup_package,
                startup_package_withheld: driven.startup_withheld,
            },
            failure_outcome: None,
        })
    }

    /// Workflow #369 Q-2, Q-2a, H-4, W-3: the operator claim of an emulator control (a minted
    /// holder, the scheduler's default lease TTL, drain capacity, no bound-endpoint or
    /// performance-control check, so a stopped instance is granted too). It waits at most
    /// `EMULATOR_CONTROL_CLAIM_WAIT_MS` for its turn; not granted in time, the request is refused
    /// `lease_queue_expired` and nothing is driven. A restart is one claim. `named` is the
    /// registration the control named its instance by.
    fn await_emulator_control_claim(
        &self,
        original: &RuntimeRequest,
        named: &RegisteredInstance,
        connection_id: ConnectionId,
    ) -> Result<HostKey, RequestFailure> {
        let holder_id = *self
            .events
            .issuer()
            .mint_holder_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?
            .transport();
        let lease_ttl_ms = lock(&self.scheduler, HostLocation::ReadEmulatorControlClaimTtl)?
            .config()
            .lease_ttl_ms;
        let token = self.await_operator_claim(
            HostClaim {
                request: original,
                instance_alias: &named.instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::EmulatorControl,
                priority: actingcommand_contract::LeasePriority::Normal,
                lease_ttl_ms,
            },
            named,
            EMULATOR_CONTROL_CLAIM_WAIT_MS,
        )?;
        Ok(HostKey {
            request: original.clone(),
            token,
            connection_id,
            own_front: None,
        })
    }

    /// Workflow #369 H-4, M6, P1: ends an operator control's hold with its explicit release
    /// (the control's request id). With a startup package scheduled, the key goes to the
    /// package's claim through the gate (`hand_off_startup_package`); #411 A50: when a failed
    /// preparation also admitted a ladder, the package's claim is queued and the release hands the
    /// key to the ladder (H-1, P1; `release_to_preparation_ladder`), the claim waiting behind it.
    /// Otherwise (a stop; #411 A71: a pause no longer withholds the package) the instance's
    /// queued startup claims are cancelled first (coordinator ruling on review #716: a startup
    /// run against a stopped emulator is meaningless), then the release hands the key straight to
    /// the ladder a failed preparation admitted, or to the next eligible claim.
    pub(super) fn end_emulator_control_hold(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        key: &HostKey,
        startup_package: Option<PendingStartupPackage>,
        ladder: Option<PendingRecoveryLadder>,
    ) -> Result<StartupPackageDisposition, RequestFailure> {
        let request_id = key.request.request_id();
        let ladder = match (startup_package, ladder) {
            // #411 A50: a startup package queued after a failed preparation waits queued behind
            // the ladder that preparation admitted, which takes the key from the release (H-1,
            // P1).
            (Some(pending), Some(ladder)) => {
                let scheduled = self.schedule_startup_package(Some(pending))?;
                self.release_to_preparation_ladder(
                    request,
                    request_id,
                    &key.token,
                    key.connection_id,
                    ladder,
                )?;
                return Ok(scheduled);
            }
            (Some(pending), None) => {
                return self.hand_off_startup_package(request, request_id, key, pending);
            }
            (None, ladder) => ladder,
        };
        self.cancel_queued_startup_claims(key.token.instance_id())?;
        match ladder {
            Some(ladder) => self.release_to_preparation_ladder(
                request,
                request_id,
                &key.token,
                key.connection_id,
                ladder,
            )?,
            None => {
                self.release_lease(request, request_id, &key.token, key.connection_id, None)?;
            }
        }
        Ok(StartupPackageDisposition::None)
    }

    /// The end of a failed operator control's hold: a failure the Runtime does not survive, or
    /// one with neither a startup package nor a ladder, ends the key as a failed lease end does
    /// (`cleanup_composite_failure`: an unconfirmed close keeps it, any other end hands it on).
    /// Workflow #369 S6c: the latter hands no startup claim over, so it first cancels the
    /// instance's queued startup claims, as a stop and a failed preparation do (coordinator
    /// ruling on review #716, item 1: a startup run against a stopped or unprepared emulator is
    /// meaningless; merge ledger :529: a provider step that itself failed cancelled nothing).
    /// A restart whose Start succeeded after a failed Stop (Workflow #381 B D2 (c)) hands its
    /// key to the startup package, or to the ladder its failed preparation admitted, after the
    /// failure record, as on success.
    fn end_failed_emulator_control(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        key: HostKey,
        failed: FailedControl,
    ) -> RequestFailure {
        let FailedControl {
            failure,
            startup_package,
            ladder,
        } = failed;
        if failure.poison_runtime {
            return self.cleanup_composite_failure(key.token, key.connection_id, failure);
        }
        if startup_package.is_none() && ladder.is_none() {
            if let Err(cancel) = self.cancel_queued_startup_claims(key.token.instance_id()) {
                return failure.replace_with_poison(*cancel.error);
            }
            return self.cleanup_composite_failure(key.token, key.connection_id, failure);
        }
        match self.end_emulator_control_hold(
            request,
            &key,
            startup_package.map(|pending| *pending),
            ladder.map(|ladder| *ladder),
        ) {
            Ok(_) => failure,
            Err(end) if end.poison_runtime => failure.replace_with_poison(*end.error),
            Err(_) => self.cleanup_composite_failure(key.token, key.connection_id, failure),
        }
    }

    /// Workflow #369 S6c (H-5): the configured start of an autostart claim on the claim's own
    /// `key`: H-4's start path (`drive_configured_control`: the fence on the key, the close, the
    /// renewal before the provider step, the start's `command.received`, the provider Start, the
    /// binding, the ADB baseline, the renewal before the preparation, `command.validated` or the
    /// failure pair, `runtime.instance_bound`, the preparation on the key), then the hold's end
    /// as an operator start's: the key goes to the startup package's claim through the gate, or
    /// to the ladder a failed preparation admitted; a failed start ends it as a failed operator
    /// control does. The error is the recorded failure, or one the Runtime does not survive.
    /// #480 PG-1 (fix rounds 2 and 3; the coordinator's ruling of fix round 3: a start that a
    /// pause stopped was never a command): with the instance's admission guard in hand, as the
    /// last thing before the provider's Start, the drive asks `automatic_start_hold` once more,
    /// and the start's `command.received` (a Runtime-origin intent under the claim's `links`) is
    /// written only after that, so a claim that yielded or was held before left no `command.*`
    /// record at all; held there, it starts, binds and records nothing, and the key comes back
    /// to the claim (`KeyedStart::Held`), which ends as held and records its skip.
    pub(super) fn drive_configured_start(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        mut key: HostKey,
        watch: bool,
    ) -> Result<KeyedStart, RequestFailure> {
        let drive = self.drive_configured_control(resolved, links, &mut key, watch);
        // #480 PG-1, tests: the Start was driven and the claim still holds its key.
        #[cfg(test)]
        self.configured_start_driven_for_test()?;
        let mut driven = match drive {
            Ok(Ok(driven)) => driven,
            Ok(Err(hold)) => {
                return Ok(KeyedStart::Held {
                    key: Box::new(key),
                    hold,
                });
            }
            Err(failed) => return Err(self.end_failed_emulator_control(request, key, failed)),
        };
        match self.end_emulator_control_hold(
            request,
            &key,
            driven.startup_package.take(),
            driven.ladder.take(),
        ) {
            Ok(_) => Ok(KeyedStart::Driven),
            Err(failure) => {
                Err(self.cleanup_composite_failure(key.token, key.connection_id, failure))
            }
        }
    }

    /// #480 PG-1, test builds: runs, once, the hook a test set for a configured emulator start
    /// whose Start was driven and whose claim still holds its key.
    #[cfg(test)]
    fn configured_start_driven_for_test(&self) -> RuntimeHostResult<()> {
        let hook = lock(
            &self.configured_start_driven_hook_for_test,
            HostLocation::RunEmulatorAutostart,
        )?
        .take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(())
    }

    /// IDLE-1: the idle action `stop_emulator` on its emulator-control claim's own `key`: its
    /// `command.received` (a Runtime-origin intent under the claim's `links`), H-4's stop path
    /// (`drive_emulator_control`: the fence on the key, the retained session's close, the renewal
    /// before the provider step, the provider Stop, the endpoint back to pending, the facts'
    /// invalidation, `command.validated` or the failure pair), then the hold's end as an operator
    /// stop's: the instance's queued startup claims are cancelled and the key is released. The
    /// error is the recorded failure, or one the Runtime does not survive. EMU-HANG H1: the Stop is
    /// an automatic single Stop (`ControlMode::AutomaticStop`): its readiness wait expired, it
    /// waits for the old emulator to exit as a restart's Stop does and counts as stopped once it
    /// reads stopped.
    pub(super) fn drive_idle_stop(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        mut key: HostKey,
    ) -> Result<(), RequestFailure> {
        let action = EmulatorInstanceAction::Stop;
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::received(action.event_action(), AuditInput::new()),
        )?;
        let mut driven = match self.drive_emulator_control(resolved, links, action, &mut key, true)
        {
            Ok(driven) => driven,
            Err(failed) => return Err(self.end_failed_emulator_control(request, key, failed)),
        };
        match self.end_emulator_control_hold(
            request,
            &key,
            driven.startup_package.take(),
            driven.ladder.take(),
        ) {
            Ok(_) => Ok(()),
            Err(failure) => {
                Err(self.cleanup_composite_failure(key.token, key.connection_id, failure))
            }
        }
    }

    /// Workflow #369 S6c (H-5, Q-5): a configured start an autostart claim refuses before it
    /// drives anything (no internet access in time, a refused renewal): its intent and the
    /// existing failure pair (`command.rejected` + `runtime.failed`) under the claim's `links`,
    /// nothing performed. Returns the recorded failure, or one the Runtime does not survive.
    pub(super) fn refuse_configured_start(
        &self,
        links: EventLinksDraft,
        error: RuntimeHostError,
    ) -> RequestFailure {
        let action = EmulatorInstanceAction::Start.event_action();
        if let Err(failure) = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::received(action, AuditInput::new()),
        ) {
            return failure;
        }
        match self.emulator_control_failure(
            links,
            action,
            error,
            RuntimeReceiptState::Denied,
            EffectDisposition::NotPerformed,
        ) {
            Ok(failure) | Err(failure) => failure,
        }
    }

    /// Performs one operator `start` or `stop` whose intent is already recorded under `links`,
    /// on its claim's `key` and under the instance's admission guard: fence, session close,
    /// renewal, provider control, rebinding, `backend.selfcheck.*` invalidation (which leaves a
    /// gated physical instance unavailable), ADB baseline, renewal, `command.validated` (or
    /// `command.rejected` + `runtime.failed`), `runtime.instance_bound`, `device.connected`,
    /// after `start` of a physical instance its connection preparation phase on the key
    /// (Workflow #317 sc3), and the startup package's scheduling intent. EMU-HANG H1:
    /// `automatic_stop`, the idle action's Stop (`drive_idle_stop`), drives it as
    /// `ControlMode::AutomaticStop`.
    fn drive_emulator_control(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        action: EmulatorInstanceAction,
        key: &mut HostKey,
        automatic_stop: bool,
    ) -> Result<EmulatorControlDriven, FailedControl> {
        let control_request_id = key.request.request_id();
        // Workflow #429 R-0b (register §1.238): the control shows while it drives, on its own
        // claim's key; its guard drops however the drive returns.
        let _activity = self
            .begin_instance_activity(
                resolved.instance_id(),
                super::instance_activity::ActivityStart::EmulatorControl {
                    request_id: control_request_id,
                    key: super::instance_activity::KeyHold::Own,
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        let instance_guard = self.instance_guard(resolved.instance_id())?;
        let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        let mut mode = if automatic_stop {
            ControlMode::AutomaticStop(key)
        } else {
            ControlMode::Operator(key)
        };
        match self.drive_control_phase(
            resolved,
            links.clone(),
            action,
            control_request_id,
            &admission,
            &mut mode,
        ) {
            Ok(driven) => Ok(driven),
            Err(ControlFailure::Request(failure)) => Err(failure.into()),
            Err(ControlFailure::Unrecorded(failure)) => Err(self
                .record_unrecorded(links, action.event_action(), *failure)
                .into()),
        }
    }

    /// emu-watch (H-5): an autostart claim's configured Start on its claim's `key`, as
    /// `drive_emulator_control` drives an operator's (a pause does not withhold its startup
    /// package). #480 PG-1 fix round 3 (the coordinator's ruling: a start that a pause stopped
    /// was never a command; the module's rule that the start's `command.received` is written
    /// only when the Start begins): in this order, the wait for the instance's admission guard,
    /// the fence on the key, the close of an old session and the renewal before the provider step
    /// (`ready_control_phase`), then `automatic_start_hold` once more, with the guard in hand, as
    /// the last thing before the provider's Start (fix round 2's place), and only then the
    /// start's `command.received` (a Runtime-origin intent under the claim's `links`) and the
    /// Start itself (`perform_control_phase`). Held there, it answers the hold (`Ok(Err(_))`):
    /// nothing was started or bound, and no `command.*` or `runtime.failed` record was written. A
    /// failure before the intent comes back unrecorded and is recorded after its intent
    /// (`command.received`, `command.rejected`, `runtime.failed`), as `refuse_configured_start`
    /// records a start refused before anything was driven.
    fn drive_configured_control(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        key: &mut HostKey,
        watch: bool,
    ) -> Result<Result<EmulatorControlDriven, AutomaticStartHold>, FailedControl> {
        let action = EmulatorInstanceAction::Start;
        let control_request_id = key.request.request_id();
        // Workflow #429 R-0b (register §1.238): the control shows while it drives, on its own
        // claim's key; its guard drops however the drive returns.
        let _activity = self
            .begin_instance_activity(
                resolved.instance_id(),
                super::instance_activity::ActivityStart::EmulatorControl {
                    request_id: control_request_id,
                    key: super::instance_activity::KeyHold::Own,
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        let instance_guard = self.instance_guard(resolved.instance_id())?;
        let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        // The console's live view, S6 (since 0.12.190), as in `drive_control_phase`.
        let _withheld = self.withhold_display(resolved.instance_id(), action);
        let readied = self.ready_control_phase(
            resolved,
            links.clone(),
            action,
            &admission,
            &mut ControlMode::Configured {
                key: &mut *key,
                intent_recorded: false,
                watch,
            },
        );
        let already_up = match readied {
            Ok(already_up) => already_up,
            Err(ControlFailure::Request(failure)) => return Err(failure.into()),
            Err(ControlFailure::Unrecorded(failure)) => {
                self.append_configured_start_intent(links.clone())?;
                return Err(self
                    .record_unrecorded(links, action.event_action(), *failure)
                    .into());
            }
        };
        // #480 PG-2c fix round 2: the last question, the admission guard in hand; a pause
        // recorded from here on finds this start's claim lease and lists `automatic_start`
        // (`automatic_start_hold`, which names the lines this rests on), and the start is
        // finished as before.
        if let Some(hold) =
            self.automatic_start_hold(&resolved.instance_alias, HostLocation::RunEmulatorAutostart)?
        {
            return Ok(Err(hold));
        }
        self.append_configured_start_intent(links.clone())?;
        let mut mode = ControlMode::Configured {
            key,
            intent_recorded: true,
            watch,
        };
        match self.perform_control_phase(
            resolved,
            links.clone(),
            action,
            control_request_id,
            &admission,
            &mut mode,
            already_up,
        ) {
            Ok(driven) => Ok(Ok(driven)),
            Err(ControlFailure::Request(failure)) => Err(failure.into()),
            Err(ControlFailure::Unrecorded(failure)) => Err(self
                .record_unrecorded(links, action.event_action(), *failure)
                .into()),
        }
    }

    /// emu-watch (H-5): a configured start's `command.received`, a Runtime-origin intent under
    /// its claim's `links`; #480 PG-1 fix round 3: written by `drive_configured_control` just
    /// before the provider's Start, or just before the failure that ended the start before it.
    fn append_configured_start_intent(&self, links: EventLinksDraft) -> Result<(), RequestFailure> {
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            CommandPayloadDraft::received(
                EmulatorInstanceAction::Start.event_action(),
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }

    /// Workflow #381 B F1′ (review M1): an operator restart is a Stop phase and then a Start
    /// phase under one instance admission guard, each through the existing drive path with its
    /// own `command.received` and `command.validated` under the restart's links; the vendor's
    /// restart verb is never dispatched. F3: the Start follows a confirmed Stop or a Stop whose
    /// readiness wait expired, never another Stop failure. Coordinator answer D2: a failed
    /// restart records one `command.rejected` and one `runtime.failed` (after the Start phase
    /// when one ran), the receipt's terminal; a Start that succeeded after an expired Stop still
    /// prepares the connection and schedules the startup package, as on success. Workflow #369
    /// H-4 (S6b): the restart is one claim; both phases run on its `key`, each renewing it
    /// before its own provider step (review L-3).
    fn drive_emulator_restart(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        key: &mut HostKey,
    ) -> Result<EmulatorControlDriven, FailedControl> {
        let instance_id = resolved.instance_id();
        let instance_alias = resolved.instance_alias.as_str();
        let control_request_id = key.request.request_id();
        // Workflow #429 R-0b (register §1.238): the restart shows as one control across both
        // phases, on its own claim's key; its guard drops however the restart returns.
        let _activity = self
            .begin_instance_activity(
                instance_id,
                super::instance_activity::ActivityStart::EmulatorControl {
                    request_id: control_request_id,
                    key: super::instance_activity::KeyHold::Own,
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        let instance_guard = self.instance_guard(instance_id)?;
        let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        let stop_started = Instant::now();
        let stop = self.drive_restart_phase(
            instance_alias,
            &links,
            EmulatorInstanceAction::Stop,
            control_request_id,
            &admission,
            key,
        )?;
        let stop_ms = elapsed_ms(stop_started);
        let restart_action = EmulatorInstanceAction::Restart.event_action();
        let stop = match stop {
            Ok(stopped) => Ok(stopped),
            Err(failure) => match failure.into_wrapped() {
                Ok(wrapped) if wrapped.code == HostCode::EmulatorControlWaitTimeout => Err(wrapped),
                // F3: no Start after any other Stop failure.
                Ok(wrapped) => {
                    return Err(self
                        .report_stop_failed(
                            &links,
                            instance_id,
                            &wrapped,
                            stop_ms,
                            StartAfterStop::NotDispatched,
                        )
                        .into());
                }
                Err(other) => {
                    return Err(self.record_unrecorded(links, restart_action, *other).into());
                }
            },
        };
        let start_started = Instant::now();
        let start = self.drive_restart_phase(
            instance_alias,
            &links,
            EmulatorInstanceAction::Start,
            control_request_id,
            &admission,
            key,
        )?;
        let start_ms = elapsed_ms(start_started);
        match (stop, start) {
            // The startup package stays on the result: the control's release hands it the key.
            (Ok(stopped), Ok(mut started)) => {
                started.stop_ms = stopped.outcome.elapsed_ms;
                Ok(started)
            }
            (Ok(stopped), Err(failure)) => match failure.into_wrapped() {
                Ok(wrapped) => {
                    let report = RestartReport {
                        code: HostCode::EmulatorRestartStartFailed,
                        phase: "start",
                        stop_result: Some(STOP_RESULT_CONFIRMED),
                        stop_ms,
                        start_ms: Some(start_ms),
                        state: ObservedState::after(&wrapped.provider),
                        device_process_present: stopped
                            .outcome
                            .device_process_present
                            .unwrap_or(DeviceProcessPresence::Unknown),
                        ended_processes: 0,
                        failure: &wrapped,
                        effect: EffectDisposition::Indeterminate,
                    };
                    Err(self
                        .record_restart_report(&links, instance_id, &report)
                        .into())
                }
                Err(other) => Err(self.record_unrecorded(links, restart_action, *other).into()),
            },
            (Err(stop_failure), Ok(mut started)) => {
                // D2 (c): the Start ran its success path; the restart's one record follows it,
                // and the control's release hands the key to the startup package, or to the
                // ladder a failed preparation admitted, after it.
                let pending = started.startup_package.take();
                let ladder = started.ladder.take();
                let failure = self.report_stop_failed(
                    &links,
                    instance_id,
                    &stop_failure,
                    stop_ms,
                    StartAfterStop::Confirmed(&started, start_ms),
                );
                let (startup_package, ladder) = if failure.poison_runtime {
                    (None, None)
                } else {
                    (pending.map(Box::new), ladder.map(Box::new))
                };
                Err(FailedControl {
                    failure,
                    startup_package,
                    ladder,
                })
            }
            (Err(stop_failure), Err(start_failure)) => {
                let start_state = start_failure
                    .into_wrapped()
                    .ok()
                    .and_then(|wrapped| ObservedState::after(&wrapped.provider));
                Err(self
                    .report_stop_failed(
                        &links,
                        instance_id,
                        &stop_failure,
                        stop_ms,
                        StartAfterStop::Failed(start_state, start_ms),
                    )
                    .into())
            }
        }
    }

    /// One phase of an operator restart: its `command.received` under the restart's links,
    /// then the drive on the binding registered now (a Start follows the Stop's binding), on the
    /// restart's `key`. The outer error is recorded or ends the Runtime; the inner one is the
    /// phase's unrecorded failure.
    fn drive_restart_phase(
        &self,
        instance_alias: &str,
        links: &EventLinksDraft,
        action: EmulatorInstanceAction,
        control_request_id: RequestId,
        admission: &MutexGuard<'_, ()>,
        key: &mut HostKey,
    ) -> Result<Result<EmulatorControlDriven, Box<UnrecordedControl>>, RequestFailure> {
        self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::received(action.event_action(), AuditInput::new()),
        )?;
        let current = self.resolve_instance(instance_alias)?;
        match self.drive_control_phase(
            &current,
            links.clone(),
            action,
            control_request_id,
            admission,
            &mut ControlMode::RestartPhase(key),
        ) {
            Ok(driven) => Ok(Ok(driven)),
            Err(ControlFailure::Unrecorded(failure)) => Ok(Err(failure)),
            Err(ControlFailure::Request(failure)) => Err(failure),
        }
    }

    /// The stuck-recovery ladder's emulator-restart rung: a cold recovery holds the instance's
    /// admission guard across confirmed Stop and Start, on the ladder's `key` (Workflow #369
    /// H-3), which the ladder renews itself: the fence admits that lease by its lease id and
    /// holder id while no destructive step is open (a call-site parameter;
    /// `monitor_recovery_admission` is unchanged), the retained session is closed under it
    /// (`reuse_active_lease`), and nothing is prepared or scheduled here. #411 A50: a Stop whose
    /// readiness wait expired waits here for the old VM to exit, renewing the ladder's key to that
    /// wait's bound first (`await_previous_instance_exit`).
    pub(super) fn drive_emulator_control_while_guarded(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        action: EmulatorInstanceAction,
        control_request_id: RequestId,
        admission: &MutexGuard<'_, ()>,
        key: &mut HostKey,
    ) -> Result<EmulatorControlDriven, RequestFailure> {
        // Workflow #429 R-0b (register §1.238): the rung's control runs on the ladder's key, so
        // the ladder still shows while it drives.
        let _activity = self
            .begin_instance_activity(
                resolved.instance_id(),
                super::instance_activity::ActivityStart::EmulatorControl {
                    request_id: control_request_id,
                    key: super::instance_activity::KeyHold::Borrowed,
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        match self.drive_control_phase(
            resolved,
            links.clone(),
            action,
            control_request_id,
            admission,
            &mut ControlMode::Ladder(key),
        ) {
            Ok(driven) => Ok(driven),
            Err(ControlFailure::Request(failure)) => Err(failure),
            Err(ControlFailure::Unrecorded(failure)) => {
                Err(self.record_unrecorded(links, action.event_action(), *failure))
            }
        }
    }

    /// The drive of one control action (see `drive_emulator_control`) on the key `mode` holds;
    /// `mode` also decides who records its failure and who renews the key. Its two parts, which
    /// a configured start drives apart (`drive_configured_control`, #480 PG-1 fix round 3):
    /// what readies the provider step (`ready_control_phase`), then the provider step and what
    /// follows it (`perform_control_phase`).
    fn drive_control_phase(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        action: EmulatorInstanceAction,
        control_request_id: RequestId,
        admission: &MutexGuard<'_, ()>,
        mode: &mut ControlMode<'_>,
    ) -> Result<EmulatorControlDriven, ControlFailure> {
        // The console's live view, S6 (since 0.12.190): a Stop first takes down the stream the
        // Runtime keeps of the device for its views, before the retained session and the emulator,
        // and none is opened until the action is over.
        let _withheld = self.withhold_display(resolved.instance_id(), action);
        let already_up =
            self.ready_control_phase(resolved, links.clone(), action, admission, mode)?;
        self.perform_control_phase(
            resolved,
            links,
            action,
            control_request_id,
            admission,
            mode,
            already_up,
        )
    }

    /// The first part of a control action's drive, under the instance's admission guard: the
    /// fence on the control's key, the close of the instance's retained session and the renewal
    /// before the provider step. A failure here performed nothing. Since 0.12.205
    /// (`emulator_status.rs`) it answers the status of an emulator a Start need not launch: the read
    /// of its name, its own, says that its start finished under an old launch error, and ADB answers.
    fn ready_control_phase(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        action: EmulatorInstanceAction,
        admission: &MutexGuard<'_, ()>,
        mode: &mut ControlMode<'_>,
    ) -> Result<Option<InstanceState>, ControlFailure> {
        let instance_id = resolved.instance_id();
        let record_action = mode.record_action(action);
        // Workflow #369 H-3, H-4: the call-site fence admits the control's own key (lease id and
        // holder id, unexpired, no destructive step open).
        let fence = self
            .monitor_recovery_admission(instance_id)
            .map_err(RequestFailure::poison_without_terminal)?;
        if !self
            .own_key_admitted(instance_id, mode.token())
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Err(self.control_failed(
                mode,
                links,
                record_action,
                busy_error(instance_id, fence.reason),
                RuntimeReceiptState::Denied,
                EffectDisposition::NotPerformed,
                None,
            ));
        }
        // A retained session was opened on the endpoint in force before the action; it must
        // not survive the (re)binding below. It is closed under the control's key. Closing with
        // no session open is a no-op.
        match self.close_retained_instance_while_guarded(
            instance_id,
            links.clone(),
            true,
            LeaseReleaseReason::HostShutdown,
            admission,
        ) {
            Ok(Ok(())) => {}
            Ok(Err(close_error)) => {
                // ISO-2 (#419, ISO-M row C02): the retained session of a crashed or hung
                // emulator whose close failed with its resources confirmed is gone and its
                // failure recorded; the control goes on. Workflow #403: an unconfirmed close
                // fenced the instance; the control fails with the fence's non-fatal failure.
                if let Some(mut error) = self
                    .settle_retained_close_failure(
                        HostLocation::CloseEmulatorDeviceSession,
                        instance_id,
                        &close_error,
                    )
                    .map_err(RequestFailure::poison_without_terminal)?
                {
                    error.lifecycle.instance_id = Some(instance_id);
                    return Err(self.control_failed(
                        mode,
                        links,
                        record_action,
                        error,
                        RuntimeReceiptState::Failed,
                        EffectDisposition::NotPerformed,
                        None,
                    ));
                }
            }
            Err(error) if error.projection().code == RuntimeErrorCode::LeaseBusy => {
                return Err(self.control_failed(
                    mode,
                    links,
                    record_action,
                    busy_error(instance_id, MonitorRecoveryCoordinationReason::ActiveLease),
                    RuntimeReceiptState::Denied,
                    EffectDisposition::NotPerformed,
                    None,
                ));
            }
            // #503 HALT-1 (#475's model): the control's own key lapsed between its admission
            // above and this close, which its lapsed lease refused before it began. The refusal
            // is recorded once, fences the instance and is owed under the key
            // (`fence_expired_close_of`); the control fails with a refusal of its own that is not
            // fatal, before its provider step, and its key's end makes the close. Until 0.12.86 the
            // refusal was the control's fatal failure.
            Err(refused) if self.expiry_close_refused(&refused) => {
                self.fence_expired_close_of(mode.token(), instance_id, refused, links.clone())?;
                let refusal =
                    lapsed_key_refusal(HostLocation::CloseEmulatorDeviceSession, mode.token());
                return Err(self.control_failed(
                    mode,
                    links,
                    record_action,
                    refusal,
                    RuntimeReceiptState::Failed,
                    EffectDisposition::NotPerformed,
                    None,
                ));
            }
            Err(error) => {
                return Err(self.control_failed(
                    mode,
                    links,
                    record_action,
                    error,
                    RuntimeReceiptState::Failed,
                    EffectDisposition::NotPerformed,
                    None,
                ));
            }
        }
        // Include the name check and confirmation in the renewal. The ladder budgets them on
        // its own key. No command can start when the renewal failed.
        if let Err(refused) = mode.renew(self, control_step_ms(action)) {
            return Err(self.renewal_refused(
                mode,
                links,
                record_action,
                instance_id,
                refused,
                EffectDisposition::NotPerformed,
            ));
        }
        // Since 0.12.200 (`emulator_name.rs`): the vendor's command goes by the number, and an emulator
        // that stood stopped may have been deleted or renumbered meanwhile, so the name under it is
        // read first. With another emulator there nothing is sent, a Stop neither; a
        // configured start is held instead, by its last question (`drive_configured_control`).
        // A watch start needs a name; no control may use an unconfirmed different one.
        let (verdict, read) =
            self.check_emulator_identity(instance_id, &resolved.instance_alias)?;
        let its = matches!(verdict, EmulatorNameVerdict::Its);
        let refusal = match verdict {
            EmulatorNameVerdict::Other(_) if mode.configured() => None,
            EmulatorNameVerdict::Other(refusal) => Some(no_own_emulator(instance_id, *refusal)),
            EmulatorNameVerdict::Unread(_)
                if !matches!(mode, ControlMode::Configured { watch: true, .. }) =>
            {
                None
            }
            EmulatorNameVerdict::Unread(detail) | EmulatorNameVerdict::Unsettled(detail) => {
                Some(super::emulator_name::name_read_refusal(
                    instance_id,
                    &resolved.instance_alias,
                    detail,
                ))
            }
            EmulatorNameVerdict::Its => None,
        };
        if let Some(refusal) = refusal {
            return Err(self.control_failed(
                mode,
                links,
                record_action,
                refusal,
                RuntimeReceiptState::Denied,
                EffectDisposition::NotPerformed,
                None,
            ));
        }
        // Since 0.12.205 (`emulator_status.rs`): its own by name, the emulator a Start is for may be
        // up although the tool denies it; ADB tells, and one that is up is launched by nothing.
        let already_up = match read {
            Some(mut state)
                if its
                    && action != EmulatorInstanceAction::Stop
                    && state.started_despite_launch_error() =>
            {
                self.settle_emulator_status(instance_id, &resolved.instance_alias, &mut state)?;
                state.running().then_some(state)
            }
            _ => None,
        };
        if !self.own_key_admitted(instance_id, mode.token())? {
            return Err(self.control_failed(
                mode,
                links,
                record_action,
                lapsed_key_refusal(HostLocation::FenceOwnEmulatorControl, mode.token()),
                RuntimeReceiptState::Failed,
                EffectDisposition::NotPerformed,
                None,
            ));
        }
        Ok(already_up)
    }

    /// The second part of a control action's drive, still under the instance's admission
    /// guard: the provider step and what follows it (see `drive_emulator_control`). Since 0.12.205
    /// a Start of an emulator `ready_control_phase` found up (`already_up`) sends no launch and goes
    /// on with that status as a Start that ended.
    #[allow(clippy::too_many_arguments)]
    fn perform_control_phase(
        &self,
        resolved: &RegisteredInstance,
        links: EventLinksDraft,
        action: EmulatorInstanceAction,
        control_request_id: RequestId,
        admission: &MutexGuard<'_, ()>,
        mode: &mut ControlMode<'_>,
        already_up: Option<InstanceState>,
    ) -> Result<EmulatorControlDriven, ControlFailure> {
        let instance_id = resolved.instance_id();
        let event_action = action.event_action();
        let record_action = mode.record_action(action);
        // #503 EMU-UNSTOP: every Stop reads the instance's own processes first, ending nothing,
        // and keeps the time it is sent for the end a restart may make at its bound.
        let stop_sent_unix_ms = if action == EmulatorInstanceAction::Stop {
            self.read_processes_before_stop(resolved)?
        } else {
            None
        };
        // Outside the fact write gate and outside any device session, on the control's key; the
        // per-instance admission guard stays held so no keyless observe meets the changing
        // emulator.
        let started = already_up.and_then(|read| started_already(resolved, read));
        // Since 0.12.205: a Start that found its emulator up sent no launch, and its
        // `command.validated` says so; it is no start of an emulator to whoever counts those
        // (`observe_pacing_emulator_start`).
        let effect = if started.is_some() {
            EffectDisposition::NotPerformed
        } else {
            EffectDisposition::Performed
        };
        let mut controlled = match started {
            Some(started) => Ok(started),
            None => self
                .execution()?
                .control_instance(&resolved.instance_alias, action),
        };
        // Workflow #511 HOSTDESK-4 fix round 2: a Start's launch the vendor's command line refused
        // asks the rule of the withdrawal; when it ended the host program, the launch is
        // dispatched once more, once (`launch_again_after_withdrawal`).
        let again =
            self.launch_again_after_withdrawal(resolved, &links, action, mode, &mut controlled);
        // #503 MEM (register §1.556): every Start of any kind returns here, whatever its result;
        // the automatic starts' spacing counts from it. Nothing waits here. #503 MEM-3 fix round
        // 1: a ladder rung's mark of this Start under way ends here with the stamp. Workflow #511
        // HOSTDESK-4 fix round 2: a Start whose renewal before its second launch was refused too.
        if action == EmulatorInstanceAction::Start {
            self.note_emulator_start_returned(instance_id)?;
        }
        again?;
        let mut outcome = match controlled {
            Ok(outcome) => outcome,
            Err(failure) => {
                // Workflow #381 B F4 (review M3): one bounded read of the instance's current
                // state, applied before the failure is recorded; a failed read is no
                // observation.
                let mut observed = self.read_own_emulator(resolved).map_err(|error| {
                    let (original, _, _) = emulator_control_error(&failure, instance_id, None);
                    self.control_read_failed(
                        mode,
                        &links,
                        record_action,
                        error.with_note(original.record_outcome()),
                    )
                })?;
                // Since 0.12.205 (`emulator_status.rs`): its own, and then whether it is on.
                if let Some(read) = observed.as_mut() {
                    self.settle_emulator_status(instance_id, &resolved.instance_alias, read)?;
                }
                // #411 A38: a control command that passed its own bound is judged by that one
                // status read: the requested state there settles the step as done, recorded
                // with the timeout and the read; any other read fails it with the existing code,
                // carrying the read.
                let timed_out =
                    failure_stage(&failure) == DeviceStage::MumuManagerTimeout.location();
                let (mut error, state, effect) = emulator_control_error(
                    &failure,
                    instance_id,
                    observed.as_ref().filter(|_| timed_out),
                );
                let settled = observed.as_ref().filter(|_| timed_out).and_then(|read| {
                    timeout_settled(resolved, action, &failure, read)
                        .map(|done| (read.clone(), done))
                });
                if let Some((read, settled)) = settled {
                    self.record_control_timeout_settled(
                        &links,
                        instance_id,
                        &error,
                        failure.elapsed_ms,
                        &read,
                    )?;
                    settled
                } else {
                    if let Err(applied) =
                        self.apply_failure_observation(resolved, &links, observed.as_ref(), effect)
                    {
                        return Err(self.control_failed(
                            mode,
                            links,
                            record_action,
                            applied,
                            RuntimeReceiptState::Failed,
                            effect,
                            None,
                        ));
                    }
                    // #411 A50: a restart starts after a Stop whose readiness wait expired only
                    // once the old VM has exited; still running at the bound, it fails here.
                    // #503 EMU-UNSTOP: unless the end of the instance's own emulator process at
                    // the bound let it read stopped, which the Stop's failure then says.
                    // EMU-HANG H1: an automatic single Stop waits the same way; read stopped, it
                    // counts as stopped and goes on below as a Stop that returned its emulator
                    // stopped; still running, its failure says why nothing let it stop.
                    // A restart's old emulator that read stopped only in that wait is applied here as
                    // the bounded read above applies a stopped one: until then the registry holds
                    // what that read left, running or unknown.
                    let mut ended_processes = 0;
                    let mut exited = None;
                    if action == EmulatorInstanceAction::Stop
                        && mode.awaits_exit()
                        && error.code() == EMULATOR_CONTROL_WAIT_TIMEOUT
                    {
                        let first = observed.as_ref().or(failure.last_state.as_ref());
                        match self.await_previous_instance_exit(
                            resolved,
                            mode,
                            &links,
                            record_action,
                            first,
                            &error,
                            effect,
                            stop_sent_unix_ms,
                        )? {
                            PreviousExit::Exited { ended, waited_ms } => {
                                ended_processes = ended;
                                if mode.automatic_stop() {
                                    exited = stopped_after_exit(resolved, &failure, waited_ms);
                                }
                                if exited.is_none() && ended > 0 {
                                    error = error.with_more_outcome_values(|outcome| {
                                        outcome.ended_process_count(ended)
                                    });
                                }
                                if exited.is_none()
                                    && first.is_none_or(|state| state.process_started)
                                    && let Err(applied) = self.record_observed_stopped(instance_id)
                                {
                                    return Err(self.control_failed(
                                        mode,
                                        links,
                                        record_action,
                                        applied,
                                        RuntimeReceiptState::Failed,
                                        effect,
                                        None,
                                    ));
                                }
                            }
                            PreviousExit::Running(Some(unstopped)) => {
                                ended_processes = unstopped.ended;
                                error = error.with_more_outcome_values(|outcome| {
                                    with_unstopped(outcome, &unstopped)
                                });
                            }
                            PreviousExit::Running(None) => {}
                        }
                    }
                    match exited {
                        Some(stopped) => stopped,
                        None => {
                            return Err(self.control_failed(
                                mode,
                                links,
                                record_action,
                                error,
                                state,
                                effect,
                                Some(ProviderControlFailure {
                                    failure,
                                    observed,
                                    ended_processes,
                                }),
                            ));
                        }
                    }
                }
            }
        };
        // Since 0.12.200: the read that found the started emulator ready names it too. One that is not
        // the instance's is bound to nothing and prepared for nothing; it is left running, as what it
        // runs is not the instance's to end. Since 0.12.205 one that came up late (`launch_err_code`)
        // needs its name: without one no port of it is bound or asked, as in every read of such a
        // status (`emulator_status.rs`), and a later read that names it finds it running.
        if action != EmulatorInstanceAction::Stop
            && (outcome.instance_name.is_some() || outcome.launch_err_code != 0)
        {
            let refusal = match self.judge_emulator_ready(
                instance_id,
                &resolved.instance_alias,
                &mut outcome,
            )? {
                EmulatorNameVerdict::Other(refusal) => Some(no_own_emulator(instance_id, *refusal)),
                EmulatorNameVerdict::Unread(detail) | EmulatorNameVerdict::Unsettled(detail) => {
                    Some(super::emulator_name::name_read_refusal(
                        instance_id,
                        &resolved.instance_alias,
                        detail,
                    ))
                }
                EmulatorNameVerdict::Its => None,
            };
            if let Some(refusal) = refusal {
                // The launch ran and no answer settled what it left of the instance's own emulator.
                self.forget_emulator_reading(instance_id)?;
                return Err(self.control_failed(
                    mode,
                    links,
                    record_action,
                    refusal,
                    RuntimeReceiptState::Failed,
                    EffectDisposition::Indeterminate,
                    None,
                ));
            }
        }
        // #503 MEM-4 (the coordinator's ruling of 12-02): every Stop of any kind that did not fail
        // comes here, and one that returned its emulator stopped (no process in its outcome; a
        // Stop the status read after its timeout settled as done included; EMU-HANG H1: and an
        // automatic single Stop that read stopped after its wait for the old emulator) ends the
        // emulator's share of the start gate's reserve. A Stop that failed returned above and
        // leaves the share to its window's end, since its emulator most likely still runs and
        // still takes its commit.
        if action == EmulatorInstanceAction::Stop && !outcome.process_started {
            self.note_emulator_stop_returned(instance_id)?;
            self.end_contradicted_status(instance_id)?;
        }
        // Workflow #381 B D6: a Stop that `info` alone confirmed (its process listing failed)
        // is recorded once at Warning before its `command.validated`.
        if action == EmulatorInstanceAction::Stop
            && outcome.device_process_present == Some(DeviceProcessPresence::Unknown)
        {
            self.record_stop_process_unverified(&links, instance_id, outcome.elapsed_ms)?;
        }
        // Still under the admission guard: bind the reported port (or return to pending)
        // before any lease can be granted on the instance.
        let rebound = match self.rebind_instance_endpoint(resolved, action, &outcome) {
            Ok(rebound) => rebound,
            Err(error) => {
                return Err(self.control_failed(
                    mode,
                    links,
                    record_action,
                    error,
                    RuntimeReceiptState::Failed,
                    EffectDisposition::Indeterminate,
                    None,
                ));
            }
        };
        // Workflow #317 sc1: the self-check facts describe the session closed above, opened on
        // the binding just replaced; they are dropped before any lease can open a new one, and
        // a gated physical instance stays unavailable until its next self-check passes (sc3).
        if let Err(error) = self.invalidate_backend_selfcheck_facts(instance_id) {
            return Err(self.control_failed(
                mode,
                links,
                record_action,
                error,
                RuntimeReceiptState::Failed,
                EffectDisposition::Indeterminate,
                None,
            ));
        }
        // Slice #316-B3 (ADB baseline): the vendor reports `running` a few seconds before
        // adbd answers. Still under the admission guard, a bound Start succeeds only once the
        // ADB baseline answers; a timeout is a non-fatal backend failure that records neither
        // `device.connected` nor a startup package.
        let adb_wait_ms = if action == EmulatorInstanceAction::Stop {
            0
        } else {
            match self.await_adb_baseline(&rebound, &outcome) {
                Ok(waited_ms) => {
                    // Since 0.12.205 (`emulator_status.rs`): up although the tool still carries its
                    // launch error, as it will at every read until the emulator is next shut down.
                    if let Some(adb_port) =
                        outcome.adb_port.filter(|_| outcome.launch_err_code != 0)
                    {
                        self.note_contradicted_status(
                            instance_id,
                            &resolved.instance_alias,
                            adb_port,
                            outcome.launch_err_code,
                            None,
                        )?;
                    }
                    waited_ms
                }
                Err(error) => {
                    // Workflow #387 D1c-G: an adb child or pipe of this wait left unconfirmed
                    // belongs to this instance: it fences the instance and the action fails with
                    // the fence; only where no fence may take it is it the Runtime's fatal.
                    let error = self
                        .settle_unconfirmed_adb(error, instance_id, links.clone())
                        .unwrap_or_else(|fatal| fatal);
                    return Err(self.control_failed(
                        mode,
                        links,
                        record_action,
                        error,
                        RuntimeReceiptState::Failed,
                        EffectDisposition::Indeterminate,
                        None,
                    ));
                }
            }
        };
        // Workflow #369 H-4 (B1; review L-3): a started physical instance is prepared on the
        // operator's key; the key is renewed to the preparation's bound before the action is
        // validated, so a refused renewal is the action's failure, as an unready ADB is.
        let prepares = mode.operator_key().is_some()
            && action != EmulatorInstanceAction::Stop
            && rebound.device_self_checked();
        if prepares && let Err(refused) = mode.renew(self, CONNECTION_PREPARATION_WAIT_MS) {
            return Err(self.renewal_refused(
                mode,
                links,
                record_action,
                instance_id,
                refused,
                EffectDisposition::Indeterminate,
            ));
        }
        let validated = self.append_event(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::validated(event_action, effect, AuditInput::new()),
        )?;
        let terminal_event = terminal(&validated);
        if action != EmulatorInstanceAction::Stop {
            self.append_event(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links.clone(),
                instance_bound_payload(&rebound),
            )?;
        }
        self.record_device_connected(instance_id, action, outcome.running, terminal_event)?;
        // Workflow #317 sc3 (b), #316 goal 5: a started physical instance is connected and
        // self-checked at once; it stays unavailable until that self-check passes. A failed
        // preparation is recorded and does not fail the completed control action; Workflow #369
        // H-1, P1: the ladder it admitted goes back with the result, and the control's release
        // hands the operator's key straight to it. Workflow #369-1: the ladder's emulator restart
        // waits for readiness itself (`recovery_ladder`), so nothing is prepared or scheduled
        // here on that path.
        let Some(key) = mode.operator_key() else {
            return Ok(EmulatorControlDriven {
                outcome,
                adb_wait_ms,
                stop_ms: 0,
                terminal: terminal_event,
                startup_package: None,
                startup_withheld: None,
                ladder: None,
            });
        };
        let ladder = if prepares {
            let (_, ladder) = self
                .prepare_instance_connection(
                    &rebound.instance_alias,
                    instance_id,
                    links.clone(),
                    admission,
                    &key.token,
                    key.connection_id,
                )
                .map_err(RequestFailure::poison_without_terminal)?;
            ladder
        } else {
            None
        };
        // #411 A50: the startup package is queued whether or not the preparation passed (the
        // game it starts is what a capture by package needs). #411 A71 (emu-watch, Alice's
        // ruling 35: a pause holds only dispatches): a scheduling pause that holds the instance
        // queues it too, as it does a configured start's: its claim waits queued behind the
        // pause as a gated entry and runs after the resume, and an operator's answer says which
        // pause holds it (`startup_package_withheld`).
        let startup_withheld = if action == EmulatorInstanceAction::Stop || mode.configured() {
            None
        } else {
            self.startup_package_withheld(&rebound)?
        };
        let startup_package = if action == EmulatorInstanceAction::Stop {
            None
        } else {
            self.prepare_startup_package(&rebound, links, control_request_id)?
        };
        Ok(EmulatorControlDriven {
            outcome,
            adb_wait_ms,
            stop_ms: 0,
            terminal: terminal_event,
            startup_package,
            startup_withheld,
            ladder,
        })
    }

    /// #411 A50, A71: which scheduling pause holds the startup package an operator's start or
    /// restart of `resolved` queues: its own scheduling pause, or the global one; the package's
    /// claim then waits queued behind it and runs after the resume. `None` when the instance has
    /// no startup package or no pause holds it.
    fn startup_package_withheld(
        &self,
        resolved: &RegisteredInstance,
    ) -> Result<Option<StartupPackageWithheld>, RequestFailure> {
        if !self.has_startup_package(resolved.instance_id())? {
            return Ok(None);
        }
        let pauses = lock(&self.scheduling_pause, HostLocation::ReadRoutineGate)?;
        Ok(if pauses.holds_instance(&resolved.instance_alias) {
            Some(StartupPackageWithheld::InstancePaused)
        } else if pauses.holds_global() {
            Some(StartupPackageWithheld::SchedulingPaused)
        } else {
            None
        })
    }

    /// #411 A50: a restart whose Stop's readiness wait expired launches only once the old VM
    /// has exited. The emulator status is read as A48's self-check reads it (`MuMuManager info`,
    /// bounded): `first`, the bounded read after the failure or else the failure's last
    /// observation, then one read every `ADB_BASELINE_POLL_INTERVAL` on the Runtime clock, until
    /// one reads the process stopped, at most `emulator_control.restart_exit_wait_ms` (the
    /// configuration in effect) from the wait's start; a failed read is no observation. The key
    /// is renewed to the bound first (a refused renewal fails the step with its code). `Ok`: the
    /// old VM has exited, and the Stop's failure stands as before. Still running at the bound (or
    /// at a shutdown request), the step fails `emulator_restart_previous_instance_running` with
    /// the last read, the time waited and the bound, the Stop's failure as its cause; nothing is
    /// launched.
    ///
    /// #503 EMU-UNSTOP: still running at the bound, no shutdown requested and
    /// `emulator_control.end_unstoppable_instance` true, the instance's one own emulator process
    /// is ended first (`end_unstoppable_process`, its creation held against
    /// `stop_sent_unix_ms`); ended, the key is renewed to the bound again and the status read
    /// again the same way for at most the same bound, and `Ok(1)` once it reads stopped. Nothing
    /// ended, or still running after the end, the failure carries `instance_process_problem` (and
    /// `os_error`, `ended_process_count`), its `elapsed_ms` both waits and the end. `Ok(Exited)`
    /// with `ended` 0: the old VM exited without an end.
    ///
    /// EMU-HANG H1: an automatic single Stop (`ControlMode::AutomaticStop`) waits and ends the same
    /// way; still running at the bound it records nothing here and answers `Ok(Running)` with why
    /// nothing let it stop (with the key false, `unread`: nothing was read or ended), which its own
    /// `emulator_control_wait_timeout` then carries.
    ///
    /// EMU-HANG H5 (the coordinator's rulings of 12-06, fix round 1): the key is renewed before the
    /// wait to its bound and the one status read it may start just before that bound
    /// (`exit_wait_cover_ms`), and, before the end, to the end's allowance, the second wait and its
    /// last read; it is not renewed after the end, so a refused renewal never follows an ended
    /// process. H6: before the end, an automatic Stop whose instance a scheduling pause or an
    /// operator's request has come to hold (`held_for_operator`) ends nothing and answers
    /// `Running` with `instance_held`; a restart does not ask.
    #[allow(clippy::too_many_arguments)]
    fn await_previous_instance_exit(
        &self,
        resolved: &RegisteredInstance,
        mode: &mut ControlMode<'_>,
        links: &EventLinksDraft,
        record_action: EventAction,
        first: Option<&InstanceState>,
        stop_failure: &RuntimeHostError,
        effect: EffectDisposition,
        stop_sent_unix_ms: Option<u64>,
    ) -> Result<PreviousExit, ControlFailure> {
        if first.is_some_and(|state| !state.process_started) {
            return Ok(PreviousExit::Exited {
                ended: 0,
                waited_ms: 0,
            });
        }
        let instance_id = resolved.instance_id();
        let bound_ms = self.restart_exit_wait_ms()?;
        // EMU-HANG H5: the key covers the wait and the last status read it may start at its bound.
        if let Err(refused) = mode.renew_for_exit_wait(self, exit_wait_cover_ms(bound_ms)) {
            return Err(self.renewal_refused(
                mode,
                links.clone(),
                record_action,
                instance_id,
                refused,
                effect,
            ));
        }
        let started_ms = self.monotonic_ms()?;
        let mut last = first.cloned();
        if self
            .read_until_stopped(resolved, started_ms.saturating_add(bound_ms), &mut last)
            .map_err(|error| {
                self.control_read_failed(
                    mode,
                    links,
                    record_action,
                    error.with_note(stop_failure.record_outcome()),
                )
            })?
        {
            return Ok(PreviousExit::Exited {
                ended: 0,
                waited_ms: self.monotonic_ms()?.saturating_sub(started_ms),
            });
        }
        // #503 EMU-UNSTOP: the end of the instance's own emulator process, then the same wait.
        let mut unstopped = None;
        if !self.fatal.is_shutdown_requested() {
            if self.other_emulator_holds(instance_id)? {
                // Since 0.12.200 (`emulator_name.rs`): what runs under the number is another
                // emulator's process, as one of the reads above told.
                unstopped = Some(Unstopped {
                    problem: InstanceProcessProblem::InstanceHeld,
                    os_error: None,
                    ended: 0,
                });
            } else if self.end_unstoppable_instance()? {
                // EMU-HANG H6: an automatic Stop ends nothing of an instance a pause or an
                // operator's request has come to hold since it was sent.
                if mode.automatic_stop() && self.held_for_operator(resolved)? {
                    return Ok(PreviousExit::Running(Some(Unstopped {
                        problem: InstanceProcessProblem::InstanceHeld,
                        os_error: None,
                        ended: 0,
                    })));
                }
                // EMU-HANG H5: renewed before the end, to cover the end, the second wait and its
                // last status read; nothing is renewed after the end, so no refused renewal can
                // follow an ended process.
                let after_end_ms = NAME_CHECK_MS
                    .saturating_add(PROCESS_END_ALLOWANCE_MS)
                    .saturating_add(exit_wait_cover_ms(bound_ms));
                if let Err(refused) = mode.renew_for_exit_wait(self, after_end_ms) {
                    return Err(self.renewal_refused(
                        mode,
                        links.clone(),
                        record_action,
                        instance_id,
                        refused,
                        effect,
                    ));
                }
                self.check_next_control(resolved, mode, links, record_action)?;
                if mode.automatic_stop() && self.held_for_operator(resolved)? {
                    return Ok(PreviousExit::Running(Some(Unstopped {
                        problem: InstanceProcessProblem::InstanceHeld,
                        os_error: None,
                        ended: 0,
                    })));
                }
                match self.end_unstoppable_process(resolved, stop_sent_unix_ms)? {
                    ProcessEndStep::Ended => {
                        let again_ms = self.monotonic_ms()?;
                        if self
                            .read_until_stopped(
                                resolved,
                                again_ms.saturating_add(bound_ms),
                                &mut last,
                            )
                            .map_err(|error| {
                                self.control_read_failed(
                                    mode,
                                    links,
                                    record_action,
                                    error.with_note(stop_failure.record_outcome()),
                                )
                            })?
                        {
                            return Ok(PreviousExit::Exited {
                                ended: 1,
                                waited_ms: self.monotonic_ms()?.saturating_sub(started_ms),
                            });
                        }
                        unstopped = Some(Unstopped {
                            problem: InstanceProcessProblem::StillRunning,
                            os_error: None,
                            ended: 1,
                        });
                    }
                    ProcessEndStep::Untouched { problem, os_error } => {
                        unstopped = Some(Unstopped {
                            problem,
                            os_error,
                            ended: 0,
                        });
                    }
                }
            } else if mode.automatic_stop() {
                // EMU-HANG H1: the key false reads and ends nothing; the automatic Stop's failure
                // says so.
                unstopped = Some(Unstopped {
                    problem: InstanceProcessProblem::Unread,
                    os_error: None,
                    ended: 0,
                });
            }
        }
        if mode.automatic_stop() {
            return Ok(PreviousExit::Running(unstopped));
        }
        let waited_ms = self.monotonic_ms()?.saturating_sub(started_ms);
        let mut error = RuntimeHostError::request(
            HostCode::EmulatorRestartPreviousInstanceRunning,
            CONTROL_OPERATION,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome
                .instance_id(instance_token(instance_id))
                .elapsed_ms(waited_ms)
                .timeout_ms(bound_ms)
                .config_key(actingcommand_runtime_config::EMULATOR_RESTART_EXIT_WAIT_MS);
            let outcome = match &last {
                Some(state) => outcome
                    .process_started(state.process_started)
                    .android_started(state.android_started)
                    .adb_port_present(state.adb_port.is_some()),
                None => outcome,
            };
            // #503 EMU-UNSTOP: why nothing was ended, or why the end did not let it stop.
            match &unstopped {
                Some(unstopped) => with_unstopped(outcome, unstopped),
                None => outcome,
            }
        })
        .with_caused_by(stop_failure.record_outcome());
        error.lifecycle.instance_id = Some(instance_id);
        Err(self.control_failed(
            mode,
            links.clone(),
            record_action,
            error,
            RuntimeReceiptState::Failed,
            effect,
            None,
        ))
    }

    /// EMU-HANG H6 (the coordinator's rulings of 12-06, fix round 1): whether `resolved` is held
    /// when an automatic Stop's end of its emulator process is due: a scheduling pause holds it
    /// (its own or the global one, whatever its reason), or an operator's request (a person's, an
    /// agent's, the Lab's: an operator claim) waits for it in its queue. Such an instance is a
    /// person's now; the Runtime ends nothing of it.
    fn held_for_operator(&self, resolved: &RegisteredInstance) -> RuntimeHostResult<bool> {
        let instance_id = resolved.instance_id();
        let paused = {
            let pauses = lock(&self.scheduling_pause, HostLocation::ReadRoutineGate)?;
            pauses.holds_global() || pauses.holds_instance(&resolved.instance_alias)
        };
        if paused {
            return Ok(true);
        }
        let at = HostLocation::EmulatorInstanceProcesses;
        Ok(lock(&self.scheduler, at)?
            .queued_on(instance_id)
            .map_err(|error| RuntimeHostError::scheduler(at, &error))?
            .iter()
            .any(|entry| {
                entry.instance_id() == instance_id
                    && entry.kind().class() == actingcommand_scheduler::ClaimClass::Operator
            }))
    }

    /// #411 A50: reads the emulator status of `resolved` every `ADB_BASELINE_POLL_INTERVAL` on
    /// the Runtime clock until one reads the process stopped (`true`), or `deadline_ms` passes or
    /// a shutdown is requested (`false`); a failed read is no observation, and `last` keeps the
    /// last read that answered.
    fn read_until_stopped(
        &self,
        resolved: &RegisteredInstance,
        deadline_ms: u64,
        last: &mut Option<InstanceState>,
    ) -> RuntimeHostResult<bool> {
        loop {
            let now_ms = self.monotonic_ms()?;
            if now_ms >= deadline_ms || self.fatal.is_shutdown_requested() {
                return Ok(false);
            }
            self.clock
                .pause(ADB_BASELINE_POLL_INTERVAL.min(Duration::from_millis(deadline_ms - now_ms)));
            if let Some(state) = self.read_own_emulator(resolved)? {
                if !state.process_started {
                    return Ok(true);
                }
                *last = Some(state);
            }
        }
    }

    /// A status failure alone gives no observation. A different name, even when its confirmation
    /// failed, stops this control instead of letting the wait continue to a forced process end.
    fn read_own_emulator(
        &self,
        resolved: &RegisteredInstance,
    ) -> RuntimeHostResult<Option<InstanceState>> {
        let Ok(mut state) = self
            .execution()?
            .read_emulator_instance_state(&resolved.instance_alias)
        else {
            return Ok(None);
        };
        let id = resolved.instance_id();
        let alias = &resolved.instance_alias;
        match self.judge_emulator_state(id, alias, &mut state)? {
            EmulatorNameVerdict::Its => Ok(Some(state)),
            EmulatorNameVerdict::Unread(_) => Ok(None),
            EmulatorNameVerdict::Other(refusal) => Err(no_own_emulator(id, *refusal)),
            EmulatorNameVerdict::Unsettled(detail) => {
                Err(super::emulator_name::name_read_refusal(id, alias, detail))
            }
        }
    }

    /// An additional launch or a forced end needs a fresh positive identification. The
    /// earlier command was sent already, so preserve its indeterminate effect on refusal.
    fn check_next_control(
        &self,
        resolved: &RegisteredInstance,
        mode: &ControlMode<'_>,
        links: &EventLinksDraft,
        record_action: EventAction,
    ) -> Result<(), ControlFailure> {
        let id = resolved.instance_id();
        let alias = &resolved.instance_alias;
        let refused = match self.check_emulator_name(id, alias)? {
            EmulatorNameVerdict::Its if self.own_key_admitted(id, mode.token())? => return Ok(()),
            EmulatorNameVerdict::Its => {
                lapsed_key_refusal(HostLocation::FenceOwnEmulatorControl, mode.token())
            }
            EmulatorNameVerdict::Other(refusal) => no_own_emulator(id, *refusal),
            EmulatorNameVerdict::Unread(detail) | EmulatorNameVerdict::Unsettled(detail) => {
                super::emulator_name::name_read_refusal(id, alias, detail)
            }
        };
        Err(self.control_read_failed(mode, links, record_action, refused))
    }

    fn control_read_failed(
        &self,
        mode: &ControlMode<'_>,
        links: &EventLinksDraft,
        record_action: EventAction,
        error: RuntimeHostError,
    ) -> ControlFailure {
        if error.is_fatal() {
            return error.into();
        }
        self.control_failed(
            mode,
            links.clone(),
            record_action,
            error,
            RuntimeReceiptState::Failed,
            EffectDisposition::Indeterminate,
            None,
        )
    }

    /// #503 EMU-UNSTOP: just before a Stop of any kind of `resolved` is sent, while
    /// `emulator_control.end_unstoppable_instance` is true, one read of the instance's own
    /// processes through the provider, ending nothing: `emulator_instance_processes_read` (a
    /// record under the instance and a daemon line). Then the time the Stop is sent, on the
    /// Runtime clock, against which the end a restart may make at its bound holds the processes'
    /// creation. `None` (nothing read, recorded or sampled) while the key is false or the provider
    /// has no processes to read for the instance.
    fn read_processes_before_stop(
        &self,
        resolved: &RegisteredInstance,
    ) -> RuntimeHostResult<Option<u64>> {
        if !self.end_unstoppable_instance()? {
            return Ok(None);
        }
        let Some(read) = self
            .execution()?
            .read_instance_processes(&resolved.instance_alias, None)
        else {
            return Ok(None);
        };
        let outcome = Outcome::new(HostCode::EmulatorInstanceProcessesRead)
            .alias(resolved.instance_alias.as_str())
            .count(read.own.len())
            .virtual_machine_found(read.virtual_machine);
        let outcome = match read.problem {
            Some(problem) => outcome.instance_process_problem(problem_token(problem)),
            None => outcome,
        };
        self.record_instance_processes(resolved.instance_id(), EventSeverity::Info, outcome)?;
        Ok(Some(self.clock.sample()?.unix_ms))
    }

    /// #503 EMU-UNSTOP: the end of `resolved`'s one own emulator process, its Stop sent at
    /// `stop_sent_unix_ms`, through the provider, which reads again first and ends exactly one
    /// with nothing in doubt, by its id and creation time, never the virtual machine. Ended:
    /// `emulator_instance_process_ended` (a warning under the instance and a daemon line). Ended
    /// nothing: why (`unread` when the processes were not read before the Stop or the provider
    /// has none to read), with the system's error when it refused.
    fn end_unstoppable_process(
        &self,
        resolved: &RegisteredInstance,
        stop_sent_unix_ms: Option<u64>,
    ) -> RuntimeHostResult<ProcessEndStep> {
        let unread = ProcessEndStep::Untouched {
            problem: InstanceProcessProblem::Unread,
            os_error: None,
        };
        let Some(stop_sent_unix_ms) = stop_sent_unix_ms else {
            return Ok(unread);
        };
        let Some(end) = self
            .execution()?
            .end_instance_process(&resolved.instance_alias, stop_sent_unix_ms)
        else {
            return Ok(unread);
        };
        Ok(match end {
            InstanceProcessEnd::Untouched(read) => ProcessEndStep::Untouched {
                problem: read
                    .problem
                    .map_or(InstanceProcessProblem::NotFound, problem_token),
                os_error: None,
            },
            InstanceProcessEnd::EndFailed { os_error, .. } => ProcessEndStep::Untouched {
                problem: InstanceProcessProblem::EndFailed,
                os_error,
            },
            InstanceProcessEnd::Ended { process, .. } => {
                self.record_instance_processes(
                    resolved.instance_id(),
                    EventSeverity::Warning,
                    Outcome::new(HostCode::EmulatorInstanceProcessEnded)
                        .alias(resolved.instance_alias.as_str())
                        .count(1_u32)
                        .pid(process.process_id),
                )?;
                ProcessEndStep::Ended
            }
        })
    }

    /// #503 EMU-UNSTOP: what the read or the end of an instance's own processes tells a person: a
    /// `runtime.failed` record under the instance (fresh system links: it is no record of the
    /// control), its severity `severity`, and the same outcome as a daemon line.
    fn record_instance_processes(
        &self,
        instance_id: InstanceId,
        severity: EventSeverity,
        outcome: Outcome,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::EmulatorInstanceProcesses;
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            severity,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new("emulator_control", at, "runtime_host", at.as_str()),
                AuditInput::new(),
            ),
        )?;
        self.report_emulator_autostart(outcome)
    }

    /// Workflow #511 HOSTDESK-4 fix round 2: after the launch of `resolved`'s `action`, answered
    /// `controlled`, the rule of the withdrawal (`withdraw_refusing_host`). When it ended the host
    /// program, the key is renewed to the Start's bound and the launch dispatched once more, once:
    /// its answer replaces `controlled`, its time the whole Start's (the refused launch's, the
    /// withdrawal's and its own). A refused renewal ends the control as any refused renewal does,
    /// its effect indeterminate (a launch ran); the caller stamps the Start's return first.
    fn launch_again_after_withdrawal(
        &self,
        resolved: &RegisteredInstance,
        links: &EventLinksDraft,
        action: EmulatorInstanceAction,
        mode: &mut ControlMode<'_>,
        controlled: &mut actingcommand_device::EmulatorControlResult<EmulatorControlOutcome>,
    ) -> Result<(), ControlFailure> {
        let instance_id = resolved.instance_id();
        let Some(before_ms) = self.withdraw_refusing_host(
            instance_id,
            &resolved.instance_alias,
            action,
            controlled,
            mode.automatic(),
        )?
        else {
            return Ok(());
        };
        if let Err(refused) = mode.renew_for_exit_wait(self, control_step_ms(action)) {
            let record_action = mode.record_action(action);
            return Err(self.renewal_refused(
                mode,
                links.clone(),
                record_action,
                instance_id,
                refused,
                EffectDisposition::Indeterminate,
            ));
        }
        let checking = self.monotonic_ms()?;
        self.check_next_control(resolved, mode, links, mode.record_action(action))?;
        let before_ms = before_ms.saturating_add(self.monotonic_ms()?.saturating_sub(checking));
        *controlled = self
            .execution()?
            .control_instance(&resolved.instance_alias, action);
        match controlled {
            Ok(outcome) => outcome.elapsed_ms = outcome.elapsed_ms.saturating_add(before_ms),
            Err(failure) => failure.elapsed_ms = failure.elapsed_ms.saturating_add(before_ms),
        }
        Ok(())
    }

    /// Workflow #369 Q-5: an operator control whose renewal was refused (`lease_expired`,
    /// `lease_missing`) ends its hold with the existing `command.rejected` + `runtime.failed`
    /// pair, carrying the renewal's own code; a failure the Runtime does not survive is
    /// returned as it is. LADDER-RENEW: the code is the refusal's, not its Runtime error code's
    /// spelling: the two are one for every refusal but a ladder's that `ladder_renewal_refusal`
    /// made the rung's.
    fn renewal_refused(
        &self,
        mode: &ControlMode<'_>,
        links: EventLinksDraft,
        record_action: EventAction,
        instance_id: InstanceId,
        refused: RequestFailure,
        effect: EffectDisposition,
    ) -> ControlFailure {
        if refused.poison_runtime || refused.error.is_fatal() {
            return ControlFailure::Request(refused);
        }
        let mut error = RuntimeHostError::relayed_request(
            refused.error.code(),
            CONTROL_OPERATION.as_str(),
            refused.error.projection().code,
        );
        error.lifecycle.instance_id = Some(instance_id);
        self.control_failed(
            mode,
            links,
            record_action,
            error,
            RuntimeReceiptState::Failed,
            effect,
            None,
        )
    }

    /// A failed control action: an operator restart's phase returns a failure the Runtime
    /// survives unrecorded; #480 PG-1 fix round 3: a configured start whose `command.received`
    /// is not written yet returns every failure unrecorded (`drive_configured_control` writes
    /// that intent, then records it); every other one is recorded now (`command.rejected` +
    /// `runtime.failed` under `record_action`).
    #[allow(clippy::too_many_arguments)]
    fn control_failed(
        &self,
        mode: &ControlMode<'_>,
        links: EventLinksDraft,
        record_action: EventAction,
        error: RuntimeHostError,
        state: RuntimeReceiptState,
        effect: EffectDisposition,
        provider: Option<ProviderControlFailure>,
    ) -> ControlFailure {
        if (mode.restart_phase() && !error.is_fatal()) || mode.intent_pending() {
            return ControlFailure::Unrecorded(Box::new(UnrecordedControl {
                error,
                state,
                effect,
                provider,
            }));
        }
        match self.emulator_control_failure(links, record_action, error, state, effect) {
            Ok(failure) | Err(failure) => ControlFailure::Request(failure),
        }
    }

    /// Records a failure as it stands (the code it carries, under `record_action`).
    fn record_unrecorded(
        &self,
        links: EventLinksDraft,
        record_action: EventAction,
        failure: UnrecordedControl,
    ) -> RequestFailure {
        match self.emulator_control_failure(
            links,
            record_action,
            failure.error,
            failure.state,
            failure.effect,
        ) {
            Ok(failure) | Err(failure) => failure,
        }
    }

    /// A restart whose Stop's provider control failed: `emulator_restart_stop_failed` whatever
    /// the Start did (F4), with the last state known.
    fn report_stop_failed(
        &self,
        links: &EventLinksDraft,
        instance_id: InstanceId,
        stop: &WrappedFailure,
        stop_ms: u64,
        start: StartAfterStop<'_>,
    ) -> RequestFailure {
        let (start_ms, state, effect) = match start {
            StartAfterStop::NotDispatched => {
                (None, ObservedState::after(&stop.provider), stop.effect)
            }
            StartAfterStop::Confirmed(started, start_ms) => (
                Some(start_ms),
                Some(ObservedState::running(&started.outcome)),
                EffectDisposition::Indeterminate,
            ),
            StartAfterStop::Failed(state, start_ms) => {
                (Some(start_ms), state, EffectDisposition::Indeterminate)
            }
        };
        let report = RestartReport {
            code: HostCode::EmulatorRestartStopFailed,
            phase: "stop",
            stop_result: stop_result_token(failure_stage(&stop.provider.failure)),
            stop_ms,
            start_ms,
            state,
            device_process_present: stop
                .provider
                .failure
                .device_process_present
                .unwrap_or(DeviceProcessPresence::Unknown),
            ended_processes: stop.provider.ended_processes,
            failure: stop,
            effect,
        };
        self.record_restart_report(links, instance_id, &report)
    }

    /// The one failure record of a restart (F4, D2): `command.rejected` under the restart's
    /// action, the receipt's terminal, and one `runtime.failed` whose outcome carries the
    /// report's values and whose native detail is the failing phase's vendor output.
    fn record_restart_report(
        &self,
        links: &EventLinksDraft,
        instance_id: InstanceId,
        report: &RestartReport<'_>,
    ) -> RequestFailure {
        let provider = &report.failure.provider;
        let diagnostic = provider.failure.error.diagnostic();
        let stage = failure_stage(&provider.failure);
        let category = diagnostic.map_or("child_exit", |diagnostic| diagnostic.category().as_str());
        // Ledger revision 3: the report's tokens are the outcome's values and the failing
        // phase's control code its `caused_by` link (they were the detail's message).
        let error = RuntimeHostError::request(
            report.code,
            CONTROL_OPERATION,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| restart_report_outcome(outcome, report))
        .with_diagnostic_detail(DiagnosticDetailDraft::new(
            category,
            stage,
            "mumu_manager",
            ContractLocation::ControlInstance.as_str(),
        ));
        // Acceptance H-M1: the control command's exit status is MuMuManager's, not an OS error.
        let mut error = control_output(error, &provider.failure);
        error.lifecycle.caused_by =
            Some(Outcome::new(report.failure.code).operation(CONTROL_OPERATION));
        error.lifecycle.instance_id = Some(instance_id);
        match self.emulator_control_failure(
            links.clone(),
            EmulatorInstanceAction::Restart.event_action(),
            error,
            RuntimeReceiptState::Failed,
            report.effect,
        ) {
            Ok(failure) | Err(failure) => failure,
        }
    }

    /// Workflow #381 B D6: a Stop confirmed by `info` alone, its process listing having
    /// failed, is recorded once at Warning (`emulator_stop_process_unverified`) under the
    /// request's links, before its `command.validated`.
    fn record_stop_process_unverified(
        &self,
        links: &EventLinksDraft,
        instance_id: InstanceId,
        stop_elapsed_ms: u64,
    ) -> Result<(), RequestFailure> {
        self.append_event(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                Outcome::new(HostCode::EmulatorStopProcessUnverified)
                    .operation(ContractLocation::ControlInstance)
                    .instance_id(instance_token(instance_id))
                    .device_process_present(ProcessPresenceToken(DeviceProcessPresence::Unknown))
                    .stop_elapsed_ms(stop_elapsed_ms),
                DiagnosticDetailDraft::new(
                    "emulator_control",
                    HostLocation::MumuManagerProcessList,
                    "mumu_manager",
                    ContractLocation::ControlInstance.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }

    /// #411 A38: a control command that passed its own bound and that the one status read after
    /// it (`read`) settled as done is recorded once at Warning
    /// (`emulator_control_timeout_settled`) under the request's links, before its
    /// `command.validated`: the read as values, the command's timeout (`timeout`, the failure it
    /// would otherwise have been) as its `caused_by` link.
    fn record_control_timeout_settled(
        &self,
        links: &EventLinksDraft,
        instance_id: InstanceId,
        timeout: &RuntimeHostError,
        elapsed_ms: u64,
        read: &InstanceState,
    ) -> Result<(), RequestFailure> {
        self.append_event(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                Outcome::new(HostCode::EmulatorControlTimeoutSettled)
                    .operation(ContractLocation::ControlInstance)
                    .instance_id(instance_token(instance_id))
                    .elapsed_ms(elapsed_ms)
                    .process_started(read.process_started)
                    .android_started(read.android_started)
                    .adb_port_present(read.adb_port.is_some())
                    .caused_by(timeout.record_outcome()),
                DiagnosticDetailDraft::new(
                    "emulator_control",
                    DeviceStage::MumuManagerTimeout.location(),
                    "mumu_manager",
                    ContractLocation::ControlInstance.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        Ok(())
    }

    /// Workflow #381 B F4 (review M3): applies the state the bounded read observed after a
    /// failed provider control. Stopped: the binding returns to pending, the self-check facts
    /// are dropped, `device.connected` is recorded false and the Stop invalidations follow.
    /// Running: the reported port is bound (a changed binding is recorded by
    /// `runtime.instance_bound`) and the self-check facts are dropped. No settled observation
    /// (the read failed, or the instance is between the two): when the vendor command ran
    /// (effect `indeterminate`) the self-check facts and `device.connected` are dropped,
    /// otherwise nothing changes.
    fn apply_failure_observation(
        &self,
        resolved: &RegisteredInstance,
        links: &EventLinksDraft,
        observed: Option<&InstanceState>,
        effect: EffectDisposition,
    ) -> RuntimeHostResult<()> {
        let instance_id = resolved.instance_id();
        match observed {
            Some(state) if !state.process_started => self.record_observed_stopped(instance_id),
            Some(state) if state.running() => {
                // Workflow #390 九处-1: the emulator runs as of this read, whether or not its
                // port changed.
                let observed_at_unix_ms = self.clock.sample()?.unix_ms;
                let bound_port = {
                    let mut registry = lock(
                        &self.registered_instances,
                        HostLocation::ReadObservedBinding,
                    )?;
                    let record = registry.get_mut(&instance_id);
                    let bound_port = record.as_ref().and_then(|record| {
                        record.bound_adb_endpoint().map(|endpoint| endpoint.port())
                    });
                    if let Some(record) = record {
                        record.emulator_state =
                            EmulatorRunningState::observed(true, observed_at_unix_ms);
                    }
                    bound_port
                };
                if let Some(port) = state.adb_port.filter(|port| bound_port != Some(*port)) {
                    let rebound = self.bind_observed_endpoint(instance_id, Some(port))?;
                    self.append_event_raw(
                        EventSeverity::Info,
                        EventSource::Runtime,
                        OriginModule::Runtime,
                        EventActor::Runtime,
                        links.clone(),
                        instance_bound_payload(&rebound),
                    )?;
                }
                self.invalidate_backend_selfcheck_facts(instance_id)
            }
            _ if effect == EffectDisposition::Indeterminate => {
                // Workflow #390 九处-1: the vendor command ran and no read settled what it left,
                // so the Runtime holds no reading of the emulator any more.
                self.forget_emulator_reading(instance_id)?;
                self.invalidate_backend_selfcheck_facts(instance_id)?;
                self.invalidate_present_fact(instance_id, DEVICE_CONNECTED_FACT_KEY)
            }
            _ => Ok(()),
        }
    }

    /// From now on it is not known whether the emulator of `instance_id` runs, until the next read
    /// that tells.
    fn forget_emulator_reading(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        if let Some(record) = lock(
            &self.registered_instances,
            HostLocation::ReadObservedBinding,
        )?
        .get_mut(&instance_id)
        {
            record.emulator_state = EmulatorRunningState::Unknown;
        }
        Ok(())
    }

    /// An instance a failed control left stopped, by the bounded read after it or by a restart's
    /// wait for its old emulator: the binding returns to pending and the registry reads the
    /// emulator off, the self-check facts are dropped, `device.connected` is recorded false, then
    /// the Stop invalidations.
    fn record_observed_stopped(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        self.bind_observed_endpoint(instance_id, None)?;
        self.invalidate_backend_selfcheck_facts(instance_id)?;
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        self.record_runtime_fact(RuntimeFactRecord {
            scope: RuntimeFactScope::Instance { instance_id },
            key: DEVICE_CONNECTED_FACT_KEY.to_owned(),
            value: FactValue::Boolean(false),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })?;
        self.invalidate_stopped_facts(instance_id)
    }

    /// Workflow #369 H-3: the call-site fence of the ladder's own Stop and Start: the
    /// instance's lease is `own` (lease id and holder id), unexpired, with no destructive step
    /// open.
    fn own_key_admitted(
        &self,
        instance_id: InstanceId,
        own: &LeaseToken,
    ) -> RuntimeHostResult<bool> {
        let now = self.monotonic_ms()?;
        Ok(
            lock(&self.scheduler, HostLocation::FenceOwnEmulatorControl)?
                .active_lease(instance_id)
                .is_some_and(|lease| {
                    lease.token().lease_id() == own.lease_id()
                        && lease.token().holder_id() == own.holder_id()
                        && lease.token().expires_at_monotonic_ms() > now
                        && !lease.destructive_step_active()
                }),
        )
    }

    /// Polls the ADB baseline of the freshly bound endpoint until adbd answers `device`
    /// (`ADB_BASELINE_WAIT` at most, one probe every `ADB_BASELINE_POLL_INTERVAL`). Returns
    /// the milliseconds waited; the probes themselves are not recorded, the wait is part of
    /// the receipt's `elapsed_ms`. A timeout is `emulator_control_adb_not_ready`
    /// (`backend_operation_failed`) whose native detail carries the port, the wait and the
    /// last ADB error. A probe whose adb child or pipe cleanup is unconfirmed ends the wait with
    /// that failure, which the caller settles (Workflow #387 D1c-G, `settle_unconfirmed_adb`). Since
    /// 0.12.205 the wait of a Start that ended under a launch error of the tool's (`outcome`) is at
    /// least what that Start's own wait had left (`adb_baseline_wait`), and its timeout carries the
    /// tool's code and the whole time the Start waited.
    fn await_adb_baseline(
        &self,
        rebound: &RegisteredInstance,
        outcome: &EmulatorControlOutcome,
    ) -> RuntimeHostResult<u64> {
        let started = Instant::now();
        let wait = adb_baseline_wait(outcome);
        #[cfg(test)]
        let wait = self.adb_baseline_wait_for_test.unwrap_or(wait);
        let deadline = started + wait;
        let stopped = || self.fatal.is_shutdown_requested();
        let mut last_error = None;
        loop {
            if stopped() || Instant::now() >= deadline {
                break;
            }
            match self.execution()?.probe_adb_baseline_until(
                &rebound.instance_alias,
                deadline,
                &stopped,
            ) {
                Ok(()) => {
                    if stopped() || Instant::now() >= deadline {
                        break;
                    }
                    return Ok(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
                }
                Err(error) => {
                    if error.resource_quiescence()
                        == Some(actingcommand_contract::ResourceQuiescence::Unconfirmed)
                    {
                        return Err(RuntimeHostError::execution(CONTROL_OPERATION, &error));
                    }
                    last_error = Some(error);
                    if Instant::now() >= deadline || stopped() {
                        break;
                    }
                    thread::sleep(
                        ADB_BASELINE_POLL_INTERVAL
                            .min(deadline.saturating_duration_since(Instant::now())),
                    );
                }
            }
        }
        let waited_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut error = RuntimeHostError::request(
            HostCode::EmulatorControlAdbNotReady,
            CONTROL_OPERATION,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_native_detail(format!(
            "instance_alias={}; adb_port={}; waited_ms={waited_ms}; stopped={}; last_error={last_error:?}",
            rebound.instance_alias,
            rebound.bound_adb_endpoint().map_or_else(
                || "absent".to_owned(),
                |endpoint| endpoint.port().to_string()
            ),
            stopped()
        ));
        if outcome.launch_err_code != 0 {
            error = error.with_outcome_values(|values| {
                values
                    .launch_error_code(outcome.launch_err_code)
                    .elapsed_ms(outcome.elapsed_ms.saturating_add(waited_ms))
            });
        }
        error.lifecycle.instance_id = Some(rebound.instance_id());
        Err(error)
    }

    /// Applies the control outcome to the discovery binding: `Start` binds the reported port,
    /// `Stop` returns the entry to pending. The registry and the host record change together
    /// under the registry lock (readers check identity under that lock), so the resolved
    /// instance is re-read from the registry, never assumed.
    fn rebind_instance_endpoint(
        &self,
        resolved: &RegisteredInstance,
        action: EmulatorInstanceAction,
        outcome: &EmulatorControlOutcome,
    ) -> RuntimeHostResult<RegisteredInstance> {
        let instance_id = resolved.instance_id();
        let binding = resolved
            .adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding);
        let state_confirmed = match action {
            EmulatorInstanceAction::Stop => !outcome.process_started,
            EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => {
                outcome.process_started && outcome.running
            }
        };
        if !state_confirmed
            || binding.is_none_or(|binding| binding.instance_index() != outcome.instance_index)
        {
            let mut error = RuntimeHostError::request(
                HostCode::EmulatorControlInstanceUnconfirmed,
                CONTROL_OPERATION,
                RuntimeErrorCode::BackendOperationFailed,
            );
            error.lifecycle.instance_id = Some(instance_id);
            return Err(error);
        }
        let adb_port = match action {
            EmulatorInstanceAction::Stop => None,
            EmulatorInstanceAction::Start | EmulatorInstanceAction::Restart => {
                let Some(adb_port) = outcome.adb_port.filter(|port| *port != 0) else {
                    let mut error = RuntimeHostError::request(
                        HostCode::EmulatorControlEndpointUnresolved,
                        CONTROL_OPERATION,
                        RuntimeErrorCode::BackendOperationFailed,
                    )
                    .with_native_detail(format!(
                        "running={} adb_port=absent: the started instance reported no ADB port, so the binding stays as it was",
                        outcome.running
                    ));
                    error.lifecycle.instance_id = Some(instance_id);
                    return Err(error);
                };
                Some(adb_port)
            }
        };
        self.bind_observed_endpoint(instance_id, adb_port)
    }

    /// Binds the instance's discovery binding to `adb_port`, or returns it to pending: the
    /// provider's binding and the host record together, under the registry lock. Workflow #390
    /// 九处-1: the reading this binding follows is the emulator's running state now, `on` with a
    /// port and `off` without one. #411 A48: a self-check's recognition of a running emulator
    /// binds through it too (`selfcheck_emulator`).
    pub(super) fn bind_observed_endpoint(
        &self,
        instance_id: InstanceId,
        adb_port: Option<u16>,
    ) -> RuntimeHostResult<RegisteredInstance> {
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        let mut registry = lock(
            &self.registered_instances,
            HostLocation::RebindInstanceEndpoint,
        )?;
        let record = registry.get_mut(&instance_id).ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::RuntimeInstanceRegistryIncomplete,
                HostLocation::RebindInstanceEndpoint,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        self.execution()?
            .rebind_discovered_endpoint(&record.instance_alias, adb_port)
            .map_err(|error| {
                let mut error =
                    RuntimeHostError::execution(HostLocation::RebindInstanceEndpoint, &error);
                error.lifecycle.instance_id = Some(instance_id);
                error
            })?;
        let rebound = self
            .execution()?
            .resolve(&record.instance_alias)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::RebindInstanceEndpoint, &error)
            })?;
        // Since 0.12.200: a rebinding changes the port alone: the name the emulator is to have stays
        // this record's (`emulator_name.rs`), whatever the provider's discovery saw.
        let expected_name = record
            .adb_endpoint
            .as_ref()
            .and_then(ResolvedInstanceEndpoint::discovered_binding)
            .map(|binding| binding.instance_name().to_owned());
        let endpoint = rebound.adb_endpoint().cloned();
        record.audit_endpoint = rebound.audit_endpoint().to_owned();
        let endpoint = match expected_name {
            Some(name) => endpoint.map(|endpoint| endpoint.with_instance_name(&name)),
            None => endpoint,
        };
        if record.adb_endpoint != endpoint {
            self.invalidate_display_binding(instance_id);
            record.adb_endpoint = endpoint;
        } else if adb_port.is_some() {
            self.confirm_display_binding(instance_id);
        }
        record.emulator_state =
            EmulatorRunningState::observed(adb_port.is_some(), observed_at_unix_ms);
        Ok(record.clone())
    }

    /// The program-fact producer: `device.connected` = the observed running state. After
    /// `Stop` the key is additionally invalidated with `device_closed`; an absent key is not
    /// an error there.
    fn record_device_connected(
        &self,
        instance_id: InstanceId,
        action: EmulatorInstanceAction,
        running: bool,
        terminal_event: TerminalEvent,
    ) -> Result<(), RequestFailure> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let observed_at_unix_ms = self
            .clock
            .sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        self.record_runtime_fact(RuntimeFactRecord {
            scope,
            key: DEVICE_CONNECTED_FACT_KEY.to_owned(),
            value: FactValue::Boolean(running),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map_err(|error| fact_failure(error, terminal_event))?;
        if action == EmulatorInstanceAction::Stop {
            self.invalidate_stopped_facts(instance_id)
                .map_err(|error| fact_failure(error, terminal_event))?;
        }
        Ok(())
    }

    /// A stopped instance has no foreground (#316-B3) and runs no task either: its
    /// `device.connected`, foreground and task facts are invalidated with `device_closed`. Since 0.12.200
    /// so are those of an instance whose changed entry names another emulator (`instance_edit.rs`), what
    /// they said being of the one before.
    pub(super) fn invalidate_stopped_facts(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        for key in [
            DEVICE_CONNECTED_FACT_KEY,
            actingcommand_contract::APPLICATION_FOREGROUND_FACT_KEY,
            TASK_GAME_FACT_KEY,
            TASK_SERVER_FACT_KEY,
            TASK_PAGE_FACT_KEY,
        ] {
            self.invalidate_present_fact(instance_id, key)?;
        }
        Ok(())
    }

    /// Invalidates one instance fact with `device_closed`; an absent key is not an error. Workflow
    /// #501 S4: an external step's device, back from its runner, drops its foreground and page
    /// facts so.
    pub(super) fn invalidate_present_fact(
        &self,
        instance_id: InstanceId,
        key: &str,
    ) -> RuntimeHostResult<()> {
        match self.invalidate_runtime_fact(
            &RuntimeFactScope::Instance { instance_id },
            key,
            RuntimeFactInvalidationReason::DeviceClosed,
        ) {
            Ok(_) => Ok(()),
            Err(error) if error.code() == HostCode::RuntimeFactMissing.as_str() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Appends `command.rejected` then the `runtime.failed` record (exit code, native detail,
    /// primary detail) through the required-failure path; the rejected event is the terminal.
    /// Workflow #511 HOSTDESK-2: also a start refused for where the emulator host program runs
    /// (`refuse_control_for_hazard`).
    pub(super) fn emulator_control_failure(
        &self,
        links: EventLinksDraft,
        event_action: EventAction,
        error: RuntimeHostError,
        state: RuntimeReceiptState,
        effect: EffectDisposition,
    ) -> Result<RequestFailure, RequestFailure> {
        let diagnostic = match error.projection().code {
            RuntimeErrorCode::BackendOperationFailed => DiagnosticCode::BackendOperationFailed,
            RuntimeErrorCode::RuntimeBusy => DiagnosticCode::LeaseFencingDenied,
            _ => DiagnosticCode::RuntimeDiagnostic,
        };
        let rejected = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::rejected(event_action, diagnostic, effect, AuditInput::new()),
        )?;
        self.record_required_failure(&error, &rejected, links.clone())
            .map_err(RequestFailure::poison_without_terminal)?;
        let terminal_event = terminal(&rejected);
        if !error.is_fatal() {
            return Ok(RequestFailure::request(error, state, Some(terminal_event)));
        }
        // ISO-2 (#419 R2; ISO-M rows C05, C22, C31): a fatal failure of the controlled
        // instance's own session or binding (its endpoint rebind refused, its kernel session
        // still open) fences that instance, and the control fails with the fence's non-fatal
        // failure, from the ladder's rung, the autostart and an operator's control alike. A
        // `Global` failure latches.
        match self
            .contain_failure(error, None, links)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            Contained::Latched(error) => Ok(RequestFailure::poison(error, Some(terminal_event))),
            Contained::Fenced(error) | Contained::Failed(error) => {
                Ok(RequestFailure::request(error, state, Some(terminal_event)))
            }
        }
    }
}

/// Maps the typed device failure onto the host error: code, projection, receipt state and the
/// effect claim. The vendor output goes to `native_detail` only; the device observations are
/// the outcome's values and the primary detail keeps the stage (ledger revision 3). #411 A38:
/// `status_read` is the one state read after a control command that passed its own bound; with
/// no observation of the failure's own, it is the observation the failure carries. Workflow #469
/// H3 (register §1.399): `emulator_control_failed` also carries the stage the primary detail
/// records as its value `stage`, and the device diagnostic's category as `device_category` when
/// the failure carries a device diagnostic.
fn emulator_control_error(
    failure: &EmulatorControlFailure,
    instance_id: InstanceId,
    status_read: Option<&InstanceState>,
) -> (RuntimeHostError, RuntimeReceiptState, EffectDisposition) {
    let diagnostic = failure.error.diagnostic();
    let stage = failure_stage(failure);
    let category = diagnostic.map_or("child_exit", |diagnostic| diagnostic.category().as_str());
    let (code, runtime_code, state, words) = if stage
        == HostLocation::EmulatorControlBinding.location()
        || stage == HostLocation::EmulatorControlRegistration.location()
    {
        (
            HostCode::EmulatorControlUnavailable,
            RuntimeErrorCode::InvalidRequest,
            RuntimeReceiptState::Denied,
            None,
        )
    } else if stage == ExecutionKernelLocation::EmulatorControlSupport.location() {
        (
            HostCode::EmulatorControlUnsupported,
            RuntimeErrorCode::InvalidRequest,
            RuntimeReceiptState::Denied,
            None,
        )
    } else if stage == DeviceStage::MumuManagerWaitTimeout.location() {
        (
            HostCode::EmulatorControlWaitTimeout,
            RuntimeErrorCode::BackendOperationFailed,
            RuntimeReceiptState::Failed,
            None,
        )
    } else {
        (
            HostCode::EmulatorControlFailed,
            RuntimeErrorCode::BackendOperationFailed,
            RuntimeReceiptState::Failed,
            // Without a device diagnostic the failure has no category of its own: the detail's
            // `child_exit` is a default, so no `device_category` is set.
            Some((stage, diagnostic.map(|diagnostic| diagnostic.category()))),
        )
    };
    // Once the vendor command has run, its effect on the emulator is not known.
    let effect = if failure.exit_code.is_some() {
        EffectDisposition::Indeterminate
    } else {
        EffectDisposition::NotPerformed
    };
    // Ledger revision 3: the device failure's observations are the outcome's values (they were
    // the detail's `key=value` message); the stage stays the detail's, the vendor output the
    // native detail.
    let error = RuntimeHostError::request(code, CONTROL_OPERATION, runtime_code)
        .with_outcome_values(|outcome| {
            let outcome = outcome.elapsed_ms(failure.elapsed_ms);
            let outcome = match failure.exit_code {
                Some(exit_code) => outcome.exit_code(exit_code),
                None => outcome,
            };
            let outcome = match failure.last_state.as_ref().or(status_read) {
                Some(state) => outcome
                    .process_started(state.process_started)
                    .android_started(state.android_started)
                    .adb_port_present(state.adb_port.is_some()),
                None => outcome,
            };
            // Workflow #381 B F2, F4 (coordinator answer D5): a Stop's process check, carried
            // by its failure record (on the ladder's rung, the one carrier of
            // `device_process_present=true`).
            let outcome = match failure.device_process_present {
                Some(present) => outcome.device_process_present(ProcessPresenceToken(present)),
                None => outcome,
            };
            // Since 0.12.205: the launch error a Start failed for, by the tool's code.
            let outcome = match failure.last_state.as_ref() {
                Some(state) if stage == DeviceStage::MumuManagerLaunchError.location() => {
                    outcome.launch_error_code(state.launch_err_code)
                }
                _ => outcome,
            };
            // Workflow #469 H3: where the control failed, for `emulator_control_failed` alone;
            // the category only where the failure carries a device diagnostic.
            match words {
                Some((failed_at, Some(failed_category))) => {
                    outcome.stage(failed_at).device_category(failed_category)
                }
                Some((failed_at, None)) => outcome.stage(failed_at),
                None => outcome,
            }
        })
        .with_diagnostic_detail(DiagnosticDetailDraft::new(
            category,
            stage,
            "mumu_manager",
            ContractLocation::ControlInstance.as_str(),
        ));
    let mut error = control_output(error, failure);
    error.lifecycle.instance_id = Some(instance_id);
    (error, state, effect)
}

/// Since 0.12.200: the refusal of a control of `instance_id`, which has no emulator of its own to
/// control for `refusal`: the start resolved none for its entry, or another is under its number.
fn no_own_emulator(instance_id: InstanceId, refusal: Outcome) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(
        HostCode::EmulatorControlUnavailable,
        CONTROL_OPERATION,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_caused_by(refusal);
    error.lifecycle.instance_id = Some(instance_id);
    error
}

/// #411 A38: the outcome of a control command that passed its own bound when the one status
/// read after it, `read`, shows the action's requested state (running after a Start, the process
/// gone after a Stop): the readings are the read's and a Stop's process check is unknown, since
/// no listing ran (`emulator_stop_process_unverified` follows). `None` when the read does not
/// show it, or the instance has no discovery binding to name its index.
fn timeout_settled(
    resolved: &RegisteredInstance,
    action: EmulatorInstanceAction,
    failure: &EmulatorControlFailure,
    read: &InstanceState,
) -> Option<EmulatorControlOutcome> {
    if !read.satisfies(action) {
        return None;
    }
    let instance_index = resolved
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::discovered_binding)?
        .instance_index();
    Some(EmulatorControlOutcome {
        exit_code: failure.exit_code,
        output_summary: failure.output_summary.clone(),
        instance_index,
        process_started: read.process_started,
        running: read.running(),
        adb_port: read.adb_port,
        launch_err_code: 0,
        player_state: read.player_state.clone(),
        elapsed_ms: failure.elapsed_ms,
        device_process_present: (action == EmulatorInstanceAction::Stop)
            .then_some(DeviceProcessPresence::Unknown),
        instance_name: read.instance_name.clone(),
    })
}

/// EMU-HANG H1: the outcome of an automatic single Stop whose readiness wait expired (`failure`)
/// and whose emulator then read stopped, `waited_ms` later (the end of its own process included):
/// stopped, with no port, its time the Stop's and the wait's. Its process check is unknown, since
/// the device's own listing did not run (`emulator_stop_process_unverified` follows), as for a Stop
/// a status read settled (#411 A38). `None` when the instance has no discovery binding to name its
/// index.
fn stopped_after_exit(
    resolved: &RegisteredInstance,
    failure: &EmulatorControlFailure,
    waited_ms: u64,
) -> Option<EmulatorControlOutcome> {
    let instance_index = resolved
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::discovered_binding)?
        .instance_index();
    Some(EmulatorControlOutcome {
        exit_code: failure.exit_code,
        output_summary: failure.output_summary.clone(),
        instance_index,
        process_started: false,
        running: false,
        adb_port: None,
        launch_err_code: 0,
        player_state: None,
        elapsed_ms: failure.elapsed_ms.saturating_add(waited_ms),
        device_process_present: Some(DeviceProcessPresence::Unknown),
        instance_name: None,
    })
}

/// Since 0.12.205 (`emulator_status.rs`): the outcome of a Start whose emulator was up before it, by
/// `read`, the status ADB settled: no command was sent, so it has no exit code and took no time. `None`
/// when the instance has no discovery binding to name its index.
fn started_already(
    resolved: &RegisteredInstance,
    read: InstanceState,
) -> Option<EmulatorControlOutcome> {
    let instance_index = resolved
        .adb_endpoint
        .as_ref()
        .and_then(ResolvedInstanceEndpoint::discovered_binding)?
        .instance_index();
    Some(EmulatorControlOutcome {
        exit_code: None,
        output_summary: "no launch was sent: the emulator is up".to_owned(),
        instance_index,
        process_started: read.process_started,
        running: read.running(),
        adb_port: read.adb_port,
        launch_err_code: read.launch_err_code,
        player_state: read.player_state,
        elapsed_ms: 0,
        device_process_present: None,
        instance_name: read.instance_name,
    })
}

/// The longest wait for adbd after the Start that ended as `outcome`: `ADB_BASELINE_WAIT`, or, since
/// 0.12.205 for one that ended under the tool's launch error, what the Start's own wait had left when
/// that is longer: nothing but ADB tells then that the emulator is usable.
fn adb_baseline_wait(outcome: &EmulatorControlOutcome) -> Duration {
    if outcome.launch_err_code == 0 {
        return ADB_BASELINE_WAIT;
    }
    actingcommand_device::MUMU_MANAGER_STATE_WAIT_START
        .saturating_sub(Duration::from_millis(outcome.elapsed_ms))
        .max(ADB_BASELINE_WAIT)
}

/// EMU-HANG H5 (the coordinator's rulings of 12-06, fix round 1): the longest a wait for the old
/// emulator of `bound_ms` takes: its bound and the last status read it may start just before
/// the bound, including the one immediate confirmation of a different name.
fn exit_wait_cover_ms(bound_ms: u64) -> u64 {
    bound_ms.saturating_add(NAME_CHECK_MS)
}

/// #503 EMU-UNSTOP: `outcome` with why nothing let the old emulator stop (`unstopped`): the
/// problem, the system's error when it refused the end, and how many processes were ended when one
/// was. EMU-HANG H1: a restart's failure and an automatic single Stop's carry the same.
fn with_unstopped(outcome: Outcome, unstopped: &Unstopped) -> Outcome {
    let outcome = outcome.instance_process_problem(unstopped.problem);
    let outcome = match unstopped.os_error {
        Some(os_error) => outcome.os_error(os_error),
        None => outcome,
    };
    if unstopped.ended > 0 {
        outcome.ended_process_count(unstopped.ended)
    } else {
        outcome
    }
}

/// The failure's text as the error's native detail (ledger revision 3, acceptance H-M1): once
/// the control command exited, its output is a `foreign_mumu_manager_error` link with the exit
/// status as `exit_code` (0 for an errcode envelope, a launch error or the wait deadline);
/// without an exit the text is the device's, a `foreign_other_error` link. No exit status is
/// recorded as an OS error. EMU-BIND C (0.12.28, Fail Loud): when a refused `info` poll ended
/// the wait (a Stop's) or was the last one before its deadline (a Start's), the summary carries
/// that poll's own text (its exit status, stdout and stderr) after the control command's
/// output, so the link names the failing read and not only the launch's `errcode 0`.
fn control_output(error: RuntimeHostError, failure: &EmulatorControlFailure) -> RuntimeHostError {
    match failure.exit_code {
        Some(exit_code) => error.with_mumu_manager_output(&failure.output_summary, exit_code),
        None => error.with_native_detail(failure.output_summary.clone()),
    }
}

/// The values of a failed restart's outcome (F4.1; ledger revision 3).
fn restart_report_outcome(outcome: Outcome, report: &RestartReport<'_>) -> Outcome {
    let outcome = outcome
        .restart_phase(RestartPhaseToken(report.phase))
        .stop_elapsed_ms(report.stop_ms)
        .start_dispatched(report.start_ms.is_some())
        .device_process_present(ProcessPresenceToken(report.device_process_present));
    let outcome = match report.stop_result {
        Some(token) => outcome.stop_result(token),
        None => outcome,
    };
    let outcome = match report.start_ms {
        Some(start_ms) => outcome.start_elapsed_ms(start_ms),
        None => outcome,
    };
    // #503 EMU-UNSTOP: the Stop ended the instance's own emulator process before its Start.
    let outcome = if report.ended_processes > 0 {
        outcome.ended_process_count(report.ended_processes)
    } else {
        outcome
    };
    match report.state {
        Some(state) => outcome
            .process_started(state.process_started)
            .android_started(state.android_started)
            .adb_port_present(state.adb_port_present),
        None => outcome,
    }
}

/// #503 EMU-UNSTOP: why the device crate's read gives no one process to end, as the token of the
/// vocabulary `instance_process_problem`.
fn problem_token(problem: actingcommand_device::InstanceProcessProblem) -> InstanceProcessProblem {
    use actingcommand_device::InstanceProcessProblem as Read;
    match problem {
        Read::ProcessesUnlisted => InstanceProcessProblem::ProcessesUnlisted,
        Read::RootUnknown => InstanceProcessProblem::RootUnknown,
        Read::CommandLineUnreadable => InstanceProcessProblem::CommandLineUnreadable,
        Read::CreatedUnreadable => InstanceProcessProblem::CreatedUnreadable,
        Read::NotFound => InstanceProcessProblem::NotFound,
        Read::SeveralFound => InstanceProcessProblem::SeveralFound,
    }
}

/// The busy denial of the fence (`fence=<reason>` as native detail).
fn busy_error(
    instance_id: InstanceId,
    fence: MonitorRecoveryCoordinationReason,
) -> RuntimeHostError {
    let mut error = RuntimeHostError::request(
        HostCode::EmulatorControlBusy,
        CONTROL_OPERATION,
        RuntimeErrorCode::RuntimeBusy,
    )
    .with_native_detail(format!("fence={}", fence_reason_token(fence)));
    error.lifecycle.instance_id = Some(instance_id);
    error
}

fn fact_failure(error: RuntimeHostError, terminal_event: TerminalEvent) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison(error, Some(terminal_event))
    } else {
        RequestFailure::request(error, RuntimeReceiptState::Failed, Some(terminal_event))
    }
}

/// The fence reason's token (its snake_case name; a vocabulary token, not an outcome code).
const fn fence_reason_token(reason: MonitorRecoveryCoordinationReason) -> &'static str {
    match reason {
        MonitorRecoveryCoordinationReason::SchedulerAvailable => "scheduler_available",
        MonitorRecoveryCoordinationReason::ActiveLease => "active_lease",
        MonitorRecoveryCoordinationReason::LeaseExpired => RuntimeErrorCode::LeaseExpired.as_str(),
        MonitorRecoveryCoordinationReason::DestructiveStepActive => "destructive_step_active",
        MonitorRecoveryCoordinationReason::PreemptionPending => "preemption_pending",
        MonitorRecoveryCoordinationReason::TakeoverCooldown => "takeover_cooldown",
        MonitorRecoveryCoordinationReason::QueuedLeaseRequests => "queued_lease_requests",
    }
}

// Workflow #469 H3 (register §1.399): the stage, and no category, a provider control failure
// without a device diagnostic carries.
#[cfg(test)]
mod gate_469_h3;
