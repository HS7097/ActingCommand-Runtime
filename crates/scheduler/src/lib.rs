// SPDX-License-Identifier: AGPL-3.0-only

//! Per-instance C3a write admission, lease lifetime, and fencing authority.

#![forbid(unsafe_code)]

pub mod codes;
pub mod facts;

pub use codes::SchedulerCode;

use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ContainedTaskRequest, FencedWrite, FencedWritePurpose, HolderId, IdentifierIssuer, InstanceId,
    LeaseId, LeasePriority, LeaseQueueStatus, LeaseToken, MAX_LEASE_QUEUE_TIMEOUT_MS, OwnerEpoch,
    RequestId, RuntimeErrorCode, RuntimeErrorProjection, issue_fenced_write,
};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;

pub const DEFAULT_MAX_CLIENT_HEARTBEAT_INTERVAL_MS: u64 = 5_000;
pub const DEFAULT_TAKEOVER_COOLDOWN_MS: u64 = 6_000;
pub const DEFAULT_LEASE_TTL_MS: u64 = 120_000;
pub const DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS: u64 = 60_000;
pub const DEFAULT_MAX_QUEUE_DEPTH_PER_INSTANCE: usize = 64;
pub const MAX_QUEUE_DEPTH_PER_INSTANCE: usize = 4_096;

pub type SchedulerResult<T> = Result<T, SchedulerError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConnectionId(u64);

impl ConnectionId {
    pub fn new(value: u64) -> SchedulerResult<Self> {
        if value == 0 {
            return Err(SchedulerError::InvalidConnection);
        }
        Ok(Self(value))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchedulerConfig {
    pub maximum_client_heartbeat_interval_ms: u64,
    pub takeover_cooldown_ms: u64,
    pub lease_ttl_ms: u64,
    pub maximum_queue_timeout_ms: u64,
    pub max_queue_depth_per_instance: usize,
}

impl SchedulerConfig {
    pub fn validate(self) -> SchedulerResult<Self> {
        if self.maximum_client_heartbeat_interval_ms == 0
            || self.takeover_cooldown_ms <= self.maximum_client_heartbeat_interval_ms
            || self.lease_ttl_ms <= self.maximum_client_heartbeat_interval_ms
            || self.maximum_queue_timeout_ms == 0
            || self.maximum_queue_timeout_ms > MAX_LEASE_QUEUE_TIMEOUT_MS
            || self.max_queue_depth_per_instance == 0
            || self.max_queue_depth_per_instance > MAX_QUEUE_DEPTH_PER_INSTANCE
        {
            return Err(SchedulerError::InvalidConfig);
        }
        Ok(self)
    }
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self {
            maximum_client_heartbeat_interval_ms: DEFAULT_MAX_CLIENT_HEARTBEAT_INTERVAL_MS,
            takeover_cooldown_ms: DEFAULT_TAKEOVER_COOLDOWN_MS,
            lease_ttl_ms: DEFAULT_LEASE_TTL_MS,
            maximum_queue_timeout_ms: DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS,
            max_queue_depth_per_instance: DEFAULT_MAX_QUEUE_DEPTH_PER_INSTANCE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseReleaseReason {
    Explicit,
    Preempted,
    Disconnect,
    Expired,
    BackendFailure,
    HostShutdown,
    /// The dedicated close lease of an instance scheduling pause handing the device back
    /// (Workflow #191 ps2); it names no transfer.
    InstancePaused,
    /// The dedicated preparation lease of an instance's connection preparation phase
    /// (Workflow #317 sc3, #191 h2); it names no transfer.
    ConnectionPrepared,
    /// Workflow #437 MAPP-1c: the close lease of the session a keyless observation of a member
    /// of a device group of several opened ([`SeedScheduler::prepare_session_close_ahead`]); it
    /// names no transfer, so the claim that waited for the device is granted afterwards in its
    /// place in the queue, as it would have been without the close.
    SessionClosed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseTransferReason {
    Preempted,
    ExplicitRelease,
    Disconnect,
    Expired,
    BackendFailure,
    HostShutdown,
}

/// Workflow #369 Q-2: who holds or waits on an instance. The tag lives in memory only, on every
/// lease and queue entry, and is the one source for "who holds or waits"; it is never persisted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClaimKind {
    /// A policy dispatch: never queued, it dispatches only to a free instance.
    PolicyDispatch,
    /// A stuck-recovery ladder, granted by hand-off at its trigger's lease end.
    Ladder,
    /// The holding ladder's own continuation, queued before each rung run.
    LadderContinuation,
    /// An instance's startup package after an emulator start. Workflow #386 SR-4a3: blackout
    /// silence holds it (`ClaimGate::Silenced`).
    StartupPackage,
    /// A configured emulator start: at daemon start, and (emu-watch) the emulator watch's start
    /// of a configured emulator it found stopped. A scheduling pause never holds it in the queue
    /// (ruling 35); Workflow #386 SR-4a3: a blackout does (`ClaimGate::Silenced`). The emulator is
    /// not started under a pause all the same: the host's claim asks the pause on its key and ends
    /// there without a Start (PAUSE-AUTO since 0.12.34 for the instance's own pause, #480 PG-1
    /// since 0.12.72 for the global pause), so a queued one whose member the caller names
    /// ([`MemberGates::autostart_ends_at_grant`]) refuses no pause's hand-back and no dedicated
    /// lease.
    Autostart,
    /// A direct task run (CLI, console, MCP).
    DirectTaskRun,
    /// An operator emulator control (CLI, console).
    EmulatorControl,
    /// A safe reset or an application lifecycle command.
    InputLifecycle,
    /// The reconnect of an instance resume.
    ResumeReconnect,
    /// A self-check preparation.
    SelfCheck,
    /// #402 HS-2: the switch of an instance's touch and capture backends (`ConfigureSettings`
    /// naming its backend keys); an operator claim that waits for a free instance at most
    /// `CONNECTION_PREPARATION_CLAIM_WAIT_MS`, as a self-check does.
    BackendSwitch,
    /// The dedicated preparation lease of a daemon-start connection preparation (resume,
    /// self-check and emulator start prepare on their own claim's key since #369 S5 and S6b).
    DaemonStartPreparation,
    /// A Lab operation: an immediate try, never queued.
    LabOperation,
    /// A client `AcquireLease` or `QueueLease`.
    ClientLease,
    /// A dedicated retained-session or pause close lease.
    ResourceClose,
}

/// Workflow #369 Q-2: how a claim kind is ordered and gated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimClass {
    /// Waits while a scheduling pause holds its instance or the global gate (Q-3 (4)).
    Routine,
    /// Queued by the holder itself; ordered first and never gated, drained or capacity-checked.
    HolderOwned,
    /// Passes a closed gate.
    Operator,
    /// The Runtime's own dedicated leases, and (emu-watch R1) its configured emulator start,
    /// which a scheduling pause never holds.
    HostInternal,
}

impl ClaimKind {
    /// The kind's token (`vocab:claim_kind`, Q-2's kinds in snake_case).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PolicyDispatch => "policy_dispatch",
            Self::Ladder => "ladder",
            Self::LadderContinuation => "ladder_continuation",
            Self::StartupPackage => "startup_package",
            Self::Autostart => "autostart",
            Self::DirectTaskRun => "direct_task_run",
            Self::EmulatorControl => "emulator_control",
            Self::InputLifecycle => "input_lifecycle",
            Self::ResumeReconnect => "resume_reconnect",
            Self::SelfCheck => "self_check",
            Self::BackendSwitch => "backend_switch",
            Self::DaemonStartPreparation => "daemon_start_preparation",
            Self::LabOperation => "lab_operation",
            Self::ClientLease => "client_lease",
            Self::ResourceClose => "resource_close",
        }
    }

    pub const fn class(self) -> ClaimClass {
        match self {
            Self::PolicyDispatch | Self::Ladder | Self::StartupPackage => ClaimClass::Routine,
            Self::LadderContinuation => ClaimClass::HolderOwned,
            Self::DirectTaskRun
            | Self::EmulatorControl
            | Self::InputLifecycle
            | Self::ResumeReconnect
            | Self::SelfCheck
            | Self::BackendSwitch
            | Self::LabOperation
            | Self::ClientLease => ClaimClass::Operator,
            Self::Autostart | Self::DaemonStartPreparation | Self::ResourceClose => {
                ClaimClass::HostInternal
            }
        }
    }

    /// Q-3 (4): a routine entry is skipped while a pause holds. Since #369 S6b that includes the
    /// startup claim (H-4, M6; `scheduling-pause.md`); since emu-watch (Alice's ruling 35) the
    /// autostart claim is no routine entry: in the queue a pause holds only dispatches, never the
    /// emulator start, whose claim the host ends on its key under a pause (see `Autostart`).
    pub const fn gated_by_pause(self) -> bool {
        matches!(self.class(), ClaimClass::Routine)
    }

    pub const fn holder_owned(self) -> bool {
        matches!(self.class(), ClaimClass::HolderOwned)
    }

    /// Q-2a: the request-time checks today's grant paths make (a bound ADB endpoint and the
    /// performance-control lease gate). Emulator control, autostart, resume reconnect and
    /// self-check claims act on a stopped instance and skip them; a ladder and its
    /// continuation were admitted by the ladder; dedicated leases never took them.
    pub const fn takes_admission_checks(self) -> bool {
        matches!(
            self,
            Self::PolicyDispatch
                | Self::StartupPackage
                | Self::DirectTaskRun
                | Self::InputLifecycle
                | Self::LabOperation
                | Self::ClientLease
        )
    }

    /// Q-2a, Q-3 (0)/(1), C13: a grant to this kind uses drain capacity, and a transfer to it
    /// skips `capacity_allows_transfer` (a ladder's admission has already checked capacity; a
    /// continuation keeps its ladder's hold). #402 HS-2: a backend switch is a self-check of the
    /// new backends and takes neither the request-time checks nor business capacity; it checks
    /// the instance's endpoint itself (`endpoint_unavailable`).
    pub const fn skips_business_capacity(self) -> bool {
        matches!(
            self,
            Self::Ladder
                | Self::LadderContinuation
                | Self::EmulatorControl
                | Self::Autostart
                | Self::ResumeReconnect
                | Self::SelfCheck
                | Self::BackendSwitch
                | Self::DaemonStartPreparation
                | Self::ResourceClose
        )
    }
}

/// Workflow #369 Q-3 (4): the routine gate of one instance, read by the caller from the
/// scheduling pauses at the moment of the decision (the scheduler keeps no copy of it).
/// Workflow #386 SR-4a3 (`contracts/scheduling-blackout.md`, "Complete silence"): and from the
/// instance's blackouts, which the caller reads at the same moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimGate {
    Open,
    /// A scheduling pause holds the instance or the global gate: routine entries wait.
    RoutineHeld,
    /// Workflow #386 SR-4a3: blackout silence. The instance's startup package waits: a blackout
    /// covers the instance, or the next one starts before the package could end (its response
    /// deadline plus the quiet margin). `autostart`: a blackout covers the instance, so its
    /// configured emulator start waits too. `routine_held`: a scheduling pause holds the
    /// instance as well, as [`Self::RoutineHeld`] does.
    Silenced {
        routine_held: bool,
        autostart: bool,
    },
    /// Workflow #437 G1 (`contracts/device-group.md`, "A failure stays where it belongs"): the
    /// device of a member of a device group of several is held for another member's unconfirmed
    /// close (that member is fenced): every entry of this member waits, whatever its kind, but a
    /// holder-owned continuation, which only the device's current holder queues.
    DeviceHeld,
}

impl ClaimGate {
    /// Whether a scheduling pause (or what the caller reads as one) holds the routine entries.
    /// Workflow #437 G1: a device held for another member holds them too.
    pub const fn routine_held(self) -> bool {
        matches!(
            self,
            Self::RoutineHeld
                | Self::DeviceHeld
                | Self::Silenced {
                    routine_held: true,
                    ..
                }
        )
    }

    /// Workflow #386 SR-4a3: whether a blackout covers the instance (its emulator autostart
    /// waits).
    pub const fn blackout(self) -> bool {
        matches!(
            self,
            Self::Silenced {
                autostart: true,
                ..
            }
        )
    }

    /// Whether this gate holds an entry of `kind` back: a pause holds the routine entries
    /// (`gated_by_pause`); blackout silence holds the startup package, and in a blackout the
    /// emulator autostart. A direct run, a Lab operation and every other client or operator
    /// entry always pass.
    pub const fn holds(self, kind: ClaimKind) -> bool {
        match self {
            Self::Open => false,
            Self::RoutineHeld => kind.gated_by_pause(),
            Self::Silenced {
                routine_held,
                autostart,
            } => {
                (routine_held && kind.gated_by_pause())
                    || matches!(kind, ClaimKind::StartupPackage)
                    || (autostart && matches!(kind, ClaimKind::Autostart))
            }
            Self::DeviceHeld => !kind.holder_owned(),
        }
    }

    /// Workflow #386 SR-4a3: this gate with blackout silence laid over it (`autostart`: a
    /// blackout covers the instance; otherwise one starts before its startup package could end).
    pub const fn silenced(self, autostart: bool) -> Self {
        Self::Silenced {
            routine_held: self.routine_held(),
            autostart: autostart || self.blackout(),
        }
    }
}

/// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One queue, one worker, one lease per
/// device"): the routine gate of each member whose claims wait in one device's queue. A
/// scheduling pause stays per instance, so each queued entry is judged by its own member's gate.
/// A [`ClaimGate`] is the gate of every member (an instance alone on its device, as before); a
/// closure gives each member its own, as the caller reads its pauses and blackouts.
pub trait MemberGates {
    /// The routine gate of `member`.
    fn gate_of(&self, member: InstanceId) -> ClaimGate;

    /// #480 PG-1 (`contracts/scheduling-pause.md`, "Instance pause: three stages", (c)): whether a
    /// queued autostart claim of `member` ends at its grant without a Start, as the caller reads
    /// it with the gate (a scheduling pause holds `member`: the host's claim asks the pause on its
    /// key and ends there). Such an entry refuses neither a pause's hand-back nor a dedicated
    /// lease, and a dedicated lease does not wait behind it. None by default.
    fn autostart_ends_at_grant(&self, _member: InstanceId) -> bool {
        false
    }

    /// #480 PG-2b (`contracts/scheduling-pause.md`, "Instance pause: three stages", (c)): whether
    /// a dedicated lease of `member` is the close lease of `member`'s own scheduling pause handing
    /// its device back, as the caller says: the entries of `member` that pause holds back (its
    /// routine entries, [`ClaimKind::gated_by_pause`]) are then not ahead of that lease
    /// ([`SeedScheduler::prepare_dedicated_lease`]). None by default.
    fn pause_hands_back(&self, _member: InstanceId) -> bool {
        false
    }
}

impl MemberGates for ClaimGate {
    fn gate_of(&self, _member: InstanceId) -> ClaimGate {
        *self
    }
}

impl<F: Fn(InstanceId) -> ClaimGate> MemberGates for F {
    fn gate_of(&self, member: InstanceId) -> ClaimGate {
        self(member)
    }
}

/// #480 PG-1: `gates`, with the word that the queued autostart claims of `member` end at their
/// grant without a Start ([`MemberGates::autostart_ends_at_grant`]): a scheduling pause holds
/// `member`, as the caller read it with the gates.
#[derive(Debug, Clone, Copy)]
pub struct AutostartEndsAtGrant<G> {
    pub gates: G,
    pub member: InstanceId,
}

impl<G: MemberGates> MemberGates for AutostartEndsAtGrant<G> {
    fn gate_of(&self, member: InstanceId) -> ClaimGate {
        self.gates.gate_of(member)
    }

    fn autostart_ends_at_grant(&self, member: InstanceId) -> bool {
        member == self.member
    }
}

/// #480 PG-2b: `gates` for the dedicated close lease of an instance pause's hand-back, with the
/// word that the lease is `member`'s own pause handing its device back
/// ([`MemberGates::pause_hands_back`]). That pause holds `member`'s automatic starts, so its queued
/// autostart claims end at their grant too ([`MemberGates::autostart_ends_at_grant`], as
/// [`AutostartEndsAtGrant`] says it).
#[derive(Debug, Clone, Copy)]
pub struct PauseHandBack<G> {
    pub gates: G,
    pub member: InstanceId,
}

impl<G: MemberGates> MemberGates for PauseHandBack<G> {
    fn gate_of(&self, member: InstanceId) -> ClaimGate {
        self.gates.gate_of(member)
    }

    fn autostart_ends_at_grant(&self, member: InstanceId) -> bool {
        member == self.member
    }

    fn pause_hands_back(&self, member: InstanceId) -> bool {
        member == self.member
    }
}

/// #480 PG-1: the queue a dedicated lease of `member` would jump, as [`ClaimGate::Open`] sees it,
/// less the entries whose claim the caller says ends at its grant. #480 PG-2b: less, too, when the
/// lease is the close lease of `member`'s own pause handing its device back
/// ([`MemberGates::pause_hands_back`]), the entries of `member` that pause holds back, read as
/// [`ClaimGate::RoutineHeld`] reads them (its routine entries): none of them can be granted while
/// the pause holds, the lease takes none of them out of the queue, and after the resume they are
/// granted in their place. Every other member's entries, and every entry of `member` that the
/// pause does not hold back, are read as before.
struct DedicatedLeaseGate<'a> {
    gates: &'a dyn MemberGates,
    member: InstanceId,
}

impl MemberGates for DedicatedLeaseGate<'_> {
    fn gate_of(&self, member: InstanceId) -> ClaimGate {
        if member == self.member && self.gates.pause_hands_back(member) {
            ClaimGate::RoutineHeld
        } else {
            ClaimGate::Open
        }
    }

    fn autostart_ends_at_grant(&self, member: InstanceId) -> bool {
        self.gates.autostart_ends_at_grant(member)
    }
}

/// Workflow #369 Q-6, Q-7: a Runtime-internal claim. It is queued with no deadline and never
/// requests a preemption; a grant gives it `lease_ttl_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimRequest {
    pub request_id: RequestId,
    pub instance_id: InstanceId,
    pub holder_id: HolderId,
    pub connection_id: ConnectionId,
    pub kind: ClaimKind,
    pub priority: LeasePriority,
    pub lease_ttl_ms: u64,
}

/// Workflow #437 G1: one entry the queue's grant may give a free device
/// ([`SeedScheduler::grant_candidates`]): its request, the member it serves and its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedCandidate {
    pub request_id: RequestId,
    pub instance_id: InstanceId,
    pub kind: ClaimKind,
}

/// The deadline of an internal claim: never (`scheduler.queued` forbids only 0).
pub const CLAIM_NO_DEADLINE_MONOTONIC_MS: u64 = u64::MAX;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasedLease {
    pub token: LeaseToken,
    pub reason: LeaseReleaseReason,
}

pub enum LeasePreparation {
    Existing(LeaseToken),
    New(PreparedLease),
}

impl LeasePreparation {
    pub fn token(&self) -> &LeaseToken {
        match self {
            Self::Existing(token) => token,
            Self::New(prepared) => prepared.token(),
        }
    }

    pub const fn is_existing(&self) -> bool {
        matches!(self, Self::Existing(_))
    }
}

impl fmt::Debug for LeasePreparation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Existing(_) => "LeasePreparation::Existing(<opaque-token>)",
            Self::New(_) => "LeasePreparation::New(<opaque-token>)",
        })
    }
}

pub struct PreparedLease {
    token: LeaseToken,
    connection_id: ConnectionId,
    acquire_request_id: RequestId,
    priority: LeasePriority,
    resource_close_only: bool,
    kind: ClaimKind,
    /// Workflow #369 Q-4: a grant of the queued entry `acquire_request_id` on a free instance.
    from_queue: bool,
    /// Workflow #437 MAPP-1c: a session close ahead of the device's queue and through its
    /// takeover cooldown ([`SeedScheduler::prepare_session_close_ahead`]).
    closes_ahead: bool,
    /// Workflow #513 B1-3a: the close lease of the removal that retired its device
    /// ([`SeedScheduler::prepare_retiring_close`]), the one lease a retired device is granted.
    retiring: bool,
}

#[derive(Clone, Copy)]
struct LeaseAcquisitionPolicy {
    priority: LeasePriority,
    lease_ttl_ms: u64,
    kind: ClaimKind,
}

impl PreparedLease {
    pub const fn token(&self) -> &LeaseToken {
        &self.token
    }

    pub const fn kind(&self) -> ClaimKind {
        self.kind
    }

    pub const fn request_id(&self) -> RequestId {
        self.acquire_request_id
    }
}

impl fmt::Debug for PreparedLease {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PreparedLease(<opaque-token>)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchedulerError {
    InvalidConfig,
    InvalidConnection,
    IdentifierIssuance,
    ExpiryOverflow,
    Busy {
        holder_id: HolderId,
        lease_id: LeaseId,
        expires_at_monotonic_ms: u64,
    },
    Cooldown {
        retry_after_ms: u64,
    },
    StaleOwnerEpoch,
    LeaseMismatch,
    InstanceMismatch,
    HolderMismatch,
    ConnectionMismatch,
    LeaseExpired,
    LeaseNotExpired,
    LeaseMissing,
    QueueFull,
    QueueExpired,
    QueueMissing,
    QueueConnectionMismatch,
    QueueRequestMismatch,
    QueueTimeoutInvalid,
    QueueSequenceOverflow,
    StepSequenceOverflow,
    TransferNotSafe,
    DestructiveStateMismatch,
    ResourceCloseOnly,
    /// Workflow #369 Q-3 (5): an immediate try on a free instance where an eligible entry
    /// waits; nobody jumps it. `position` is that entry's 1-based queue position.
    QueueAhead {
        kind: ClaimKind,
        position: u32,
    },
    /// Workflow #369 Q-3 (4) (S6c): an immediate try, on a free instance, of a queued routine
    /// claim the routine gate holds back (a scheduling pause holds its instance or the global
    /// gate); it is never granted at once and waits as a gated entry. Refused `lease_busy`, as a
    /// try that would jump an eligible entry is.
    GateHeld,
    /// Workflow #513 B1-3a: a request of an instance its removal retired
    /// ([`SeedScheduler::retire_quiet_device`]): nothing of it is queued, prepared or granted
    /// any more, and no state of it is built again. Refused `instance_unknown`, as a request
    /// naming an instance the Runtime does not hold is.
    DeviceRetired,
}

impl SchedulerError {
    pub const fn code(&self) -> Code {
        match self {
            Self::InvalidConfig => SchedulerCode::InvalidSchedulerConfig.code(),
            Self::InvalidConnection => SchedulerCode::InvalidConnectionId.code(),
            Self::IdentifierIssuance => SchedulerCode::IdentifierIssuanceFailed.code(),
            Self::ExpiryOverflow => SchedulerCode::LeaseExpiryOverflow.code(),
            Self::Busy { .. } | Self::QueueAhead { .. } | Self::GateHeld => {
                RuntimeErrorCode::LeaseBusy.code()
            }
            Self::Cooldown { .. } => RuntimeErrorCode::LeaseCooldown.code(),
            Self::StaleOwnerEpoch => RuntimeErrorCode::StaleOwnerEpoch.code(),
            Self::LeaseMismatch => RuntimeErrorCode::LeaseMismatch.code(),
            Self::InstanceMismatch => RuntimeErrorCode::InstanceMismatch.code(),
            Self::HolderMismatch => RuntimeErrorCode::HolderMismatch.code(),
            Self::ConnectionMismatch => RuntimeErrorCode::ConnectionMismatch.code(),
            Self::LeaseExpired => RuntimeErrorCode::LeaseExpired.code(),
            Self::LeaseNotExpired => SchedulerCode::LeaseNotExpired.code(),
            Self::LeaseMissing => RuntimeErrorCode::LeaseMissing.code(),
            Self::QueueFull => SchedulerCode::LeaseQueueFull.code(),
            Self::QueueExpired => SharedCode::LeaseQueueExpired.code(),
            Self::QueueMissing => SchedulerCode::LeaseQueueMissing.code(),
            Self::QueueConnectionMismatch => SharedCode::LeaseQueueConnectionMismatch.code(),
            Self::QueueRequestMismatch => SchedulerCode::LeaseQueueRequestMismatch.code(),
            Self::QueueTimeoutInvalid => SchedulerCode::LeaseQueueTimeoutInvalid.code(),
            Self::QueueSequenceOverflow => SchedulerCode::LeaseQueueSequenceOverflow.code(),
            Self::StepSequenceOverflow => SchedulerCode::LeaseStepSequenceOverflow.code(),
            Self::TransferNotSafe => SchedulerCode::LeaseTransferNotSafe.code(),
            Self::DestructiveStateMismatch => SchedulerCode::DestructiveStateMismatch.code(),
            Self::ResourceCloseOnly => SchedulerCode::ResourceCloseOnly.code(),
            Self::DeviceRetired => RuntimeErrorCode::InstanceUnknown.code(),
        }
    }

    pub const fn is_fatal(&self) -> bool {
        matches!(
            self,
            Self::InvalidConfig
                | Self::InvalidConnection
                | Self::IdentifierIssuance
                | Self::ExpiryOverflow
                | Self::QueueSequenceOverflow
                | Self::StepSequenceOverflow
        )
    }

    pub const fn projection(&self) -> RuntimeErrorProjection {
        match self {
            Self::InvalidConfig
            | Self::InvalidConnection
            | Self::IdentifierIssuance
            | Self::ExpiryOverflow => {
                RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeHalted, true)
            }
            Self::Busy {
                holder_id,
                lease_id,
                ..
            } => RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false)
                .with_holder(*holder_id, *lease_id),
            Self::QueueAhead { .. } | Self::GateHeld => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false)
            }
            Self::Cooldown { retry_after_ms } => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseCooldown, false)
                    .with_retry_after(*retry_after_ms)
            }
            Self::StaleOwnerEpoch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::StaleOwnerEpoch, false)
            }
            Self::LeaseMismatch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseMismatch, false)
            }
            Self::InstanceMismatch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::InstanceMismatch, false)
            }
            Self::HolderMismatch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::HolderMismatch, false)
            }
            Self::ConnectionMismatch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::ConnectionMismatch, false)
            }
            Self::LeaseExpired => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseExpired, false)
            }
            Self::LeaseNotExpired => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseMismatch, false)
            }
            Self::LeaseMissing => {
                RuntimeErrorProjection::new(RuntimeErrorCode::LeaseMissing, false)
            }
            Self::QueueFull => RuntimeErrorProjection::new(RuntimeErrorCode::QueueFull, false),
            Self::QueueExpired => {
                RuntimeErrorProjection::new(RuntimeErrorCode::QueueExpired, false)
            }
            Self::QueueMissing => {
                RuntimeErrorProjection::new(RuntimeErrorCode::QueueMissing, false)
            }
            Self::QueueConnectionMismatch | Self::QueueRequestMismatch => {
                RuntimeErrorProjection::new(RuntimeErrorCode::QueueConnectionMismatch, false)
            }
            Self::QueueTimeoutInvalid => {
                RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
            }
            Self::QueueSequenceOverflow | Self::StepSequenceOverflow => {
                RuntimeErrorProjection::new(RuntimeErrorCode::RuntimeHalted, true)
            }
            Self::TransferNotSafe | Self::DestructiveStateMismatch | Self::ResourceCloseOnly => {
                RuntimeErrorProjection::new(RuntimeErrorCode::TransferNotSafe, false)
            }
            Self::DeviceRetired => {
                RuntimeErrorProjection::new(RuntimeErrorCode::InstanceUnknown, false)
            }
        }
    }
}

impl fmt::Display for SchedulerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "scheduler error {}", self.code())
    }
}

impl Error for SchedulerError {}

#[derive(Clone, PartialEq, Eq)]
struct LeaseEntry {
    token: LeaseToken,
    connection_id: ConnectionId,
    resource_close_only: bool,
    acquire_request_id: RequestId,
    last_renew: Option<RenewRecord>,
    priority: LeasePriority,
    destructive_step: Option<(std::num::NonZeroU64, FencedWritePurpose)>,
    preempt_requested: bool,
    kind: ClaimKind,
    /// Workflow #501 S4 fix round 1: the holder lends the device to an external step's program
    /// ([`SeedScheduler::set_lease_lent`]); a pre-emption of the lease waits for the lend's end as
    /// it waits for a destructive step's.
    lent: bool,
    /// Workflow #437 MAPP-1c: the close lease of a keyless observation's session of a member of
    /// a device group of several ([`SeedScheduler::prepare_session_close_ahead`]).
    closes_ahead: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct QueueEntry {
    request_id: RequestId,
    /// Workflow #437 MAPP-1: the member the entry serves, kept in memory. Its device's state
    /// holds the queue, so the map key no longer gives it; for an instance alone on its device it
    /// is that key.
    instance_id: InstanceId,
    holder_id: HolderId,
    connection_id: ConnectionId,
    priority: LeasePriority,
    deadline_monotonic_ms: u64,
    arrival_sequence: u64,
    kind: ClaimKind,
    /// Q-5: the TTL a grant or transfer gives this entry.
    lease_ttl_ms: u64,
    /// Q-7, C3: only a client `QueueLease` requests a preemption.
    may_preempt: bool,
}

impl QueueEntry {
    /// Q-3 (4): not expired, and not an entry its member's gate holds back (a routine entry
    /// behind a closed gate; Workflow #386 SR-4a3: a startup package or an autostart blackout
    /// silence holds).
    fn eligible(&self, gate: &dyn MemberGates, now_monotonic_ms: u64) -> bool {
        self.deadline_monotonic_ms > now_monotonic_ms
            && !gate.gate_of(self.instance_id).holds(self.kind)
    }

    /// #480 PG-1: an autostart entry whose claim the caller says ends at its grant without a
    /// Start ([`MemberGates::autostart_ends_at_grant`]).
    fn ends_at_grant(&self, gate: &dyn MemberGates) -> bool {
        self.kind == ClaimKind::Autostart && gate.autostart_ends_at_grant(self.instance_id)
    }

    /// Workflow #369 §5.1 (review M-2): an entry that refuses a pause's hand-back or a dedicated
    /// lease: one `gate` lets through, but the holding ladder's own continuation and (#480 PG-1)
    /// an autostart entry that ends at its grant.
    fn refuses_hand_back(&self, gate: &dyn MemberGates, now_monotonic_ms: u64) -> bool {
        self.eligible(gate, now_monotonic_ms)
            && !self.kind.holder_owned()
            && !self.ends_at_grant(gate)
    }

    /// C3, Q-7, Workflow #437 MAPP-1: whether this entry asks the holder `lease` for a
    /// preemption: a client entry of higher priority that serves the holder's own member. In a
    /// group of several a client entry never asks a holder that serves another member.
    fn asks_preemption_of(&self, lease: &LeaseEntry) -> bool {
        self.may_preempt
            && self.priority > lease.priority
            && self.instance_id == lease.token.instance_id()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct RenewRecord {
    request_id: RequestId,
    submitted_token: LeaseToken,
    renewed_token: LeaseToken,
}

#[derive(Clone)]
struct ReleaseRecord {
    request_id: RequestId,
    submitted_token: LeaseToken,
    connection_id: ConnectionId,
    released: ReleasedLease,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueLeaseRequest {
    pub request_id: RequestId,
    pub instance_id: InstanceId,
    pub holder_id: HolderId,
    pub connection_id: ConnectionId,
    pub priority: LeasePriority,
    pub timeout_ms: u64,
    /// The TTL of this request's own lease, however it is granted; `None`: the configured one.
    pub lease_ttl_ms: Option<u64>,
}

impl QueueLeaseRequest {
    pub const fn new(
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        priority: LeasePriority,
        timeout_ms: u64,
    ) -> Self {
        Self {
            request_id,
            instance_id,
            holder_id,
            connection_id,
            priority,
            timeout_ms,
            lease_ttl_ms: None,
        }
    }

    /// The request with a lease of `lease_ttl_ms` instead of the configured TTL, bounded as
    /// [`SeedScheduler::prepare_acquire_with_ttl`]'s is.
    pub const fn with_lease_ttl_ms(mut self, lease_ttl_ms: u64) -> Self {
        self.lease_ttl_ms = Some(lease_ttl_ms);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedLease {
    request_id: RequestId,
    instance_id: InstanceId,
    holder_id: HolderId,
    connection_id: ConnectionId,
    priority: LeasePriority,
    position: u32,
    deadline_monotonic_ms: u64,
    preempt_requested: bool,
    kind: ClaimKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveLease {
    token: LeaseToken,
    connection_id: ConnectionId,
    priority: LeasePriority,
    destructive_step_active: bool,
    preempt_requested: bool,
    kind: ClaimKind,
}

impl ActiveLease {
    pub const fn token(&self) -> &LeaseToken {
        &self.token
    }

    pub const fn kind(&self) -> ClaimKind {
        self.kind
    }

    pub const fn connection_id(&self) -> ConnectionId {
        self.connection_id
    }

    pub const fn priority(&self) -> LeasePriority {
        self.priority
    }

    pub const fn destructive_step_active(&self) -> bool {
        self.destructive_step_active
    }

    pub const fn preempt_requested(&self) -> bool {
        self.preempt_requested
    }
}

impl QueuedLease {
    pub const fn request_id(&self) -> RequestId {
        self.request_id
    }

    pub const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub const fn holder_id(&self) -> HolderId {
        self.holder_id
    }

    pub const fn connection_id(&self) -> ConnectionId {
        self.connection_id
    }

    pub const fn priority(&self) -> LeasePriority {
        self.priority
    }

    pub const fn position(&self) -> u32 {
        self.position
    }

    pub const fn deadline_monotonic_ms(&self) -> u64 {
        self.deadline_monotonic_ms
    }

    pub const fn preempt_requested(&self) -> bool {
        self.preempt_requested
    }

    pub const fn kind(&self) -> ClaimKind {
        self.kind
    }

    pub fn status(&self) -> SchedulerResult<LeaseQueueStatus> {
        LeaseQueueStatus::new(
            self.request_id,
            self.instance_id,
            self.priority,
            self.position,
            self.deadline_monotonic_ms,
            self.preempt_requested,
        )
        .map_err(|_| SchedulerError::InvalidConfig)
    }
}

pub enum QueueAdmissionDecision {
    Lease(LeasePreparation),
    Queued(QueuedLease),
}

impl fmt::Debug for QueueAdmissionDecision {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Lease(_) => "QueueAdmissionDecision::Lease(<opaque>)",
            Self::Queued(_) => "QueueAdmissionDecision::Queued(<opaque>)",
        })
    }
}

#[derive(Debug)]
pub struct QueueAdmissionOutcome {
    decision: QueueAdmissionDecision,
    expired: Vec<QueuedLease>,
}

impl QueueAdmissionOutcome {
    pub fn decision(&self) -> &QueueAdmissionDecision {
        &self.decision
    }

    pub fn into_decision(self) -> QueueAdmissionDecision {
        self.decision
    }

    pub fn expired(&self) -> &[QueuedLease] {
        &self.expired
    }

    pub fn into_parts(self) -> (QueueAdmissionDecision, Vec<QueuedLease>) {
        (self.decision, self.expired)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueuePoll {
    Granted(LeaseToken),
    Pending(QueuedLease),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CancelledQueuedLease {
    queued: QueuedLease,
}

impl CancelledQueuedLease {
    pub const fn queued(&self) -> &QueuedLease {
        &self.queued
    }
}

pub enum TransferPreparation {
    NoCandidate,
    Deferred,
    Ready(Box<PreparedLeaseTransfer>),
}

impl fmt::Debug for TransferPreparation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NoCandidate => "TransferPreparation::NoCandidate",
            Self::Deferred => "TransferPreparation::Deferred",
            Self::Ready(_) => "TransferPreparation::Ready(<opaque>)",
        })
    }
}

pub struct PreparedLeaseTransfer {
    from: LeaseEntry,
    queued: QueueEntry,
    to_token: LeaseToken,
    reason: LeaseTransferReason,
    release_request_id: Option<RequestId>,
    /// Workflow #369 H-1: the receiver was never queued; the transfer leaves the queue as it is.
    hand_off: bool,
}

impl PreparedLeaseTransfer {
    /// The receiving claim's kind.
    pub const fn to_kind(&self) -> ClaimKind {
        self.queued.kind
    }

    pub const fn is_hand_off(&self) -> bool {
        self.hand_off
    }

    pub const fn from_token(&self) -> &LeaseToken {
        &self.from.token
    }

    pub const fn to_token(&self) -> &LeaseToken {
        &self.to_token
    }

    pub const fn queued_request_id(&self) -> RequestId {
        self.queued.request_id
    }

    pub const fn from_connection_id(&self) -> ConnectionId {
        self.from.connection_id
    }

    pub const fn to_connection_id(&self) -> ConnectionId {
        self.queued.connection_id
    }

    pub const fn reason(&self) -> LeaseTransferReason {
        self.reason
    }

    pub const fn priority(&self) -> LeasePriority {
        self.queued.priority
    }

    pub const fn release_request_id(&self) -> Option<RequestId> {
        self.release_request_id
    }
}

impl fmt::Debug for PreparedLeaseTransfer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PreparedLeaseTransfer(<opaque>)")
    }
}

/// The state of one device: one lease, one last release, one takeover cooldown and one queue
/// (Workflow #437 MAPP-1: keyed by the device key, so the one state per device is the exclusion
/// of its members; an instance alone on its device keys its own id, as before).
#[derive(Default)]
struct InstanceState {
    lease: Option<LeaseEntry>,
    last_release: Option<ReleaseRecord>,
    cooldown_until_monotonic_ms: u64,
    queue: Vec<QueueEntry>,
}

pub struct SeedScheduler {
    owner_epoch: OwnerEpoch,
    config: SchedulerConfig,
    lease_issuer: IdentifierIssuer,
    /// Per device key (Workflow #437 MAPP-1); see [`InstanceState`].
    instances: BTreeMap<InstanceId, InstanceState>,
    /// Each lease's device key.
    lease_locations: BTreeMap<LeaseId, InstanceId>,
    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "Derived, never stored"): the member
    /// → device key map the configuration gave at the start, in memory only. An instance it does
    /// not name keys its own id. Workflow #513 (a handset's applications changed while the Runtime
    /// runs): a member that joins a device comes in ([`Self::join_device`]) and one that leaves goes
    /// out ([`Self::forget_idle_device`]), each while nothing here is of it; no other member's key
    /// ever changes, so no state is ever keyed anew.
    device_keys: BTreeMap<InstanceId, InstanceId>,
    /// Workflow #513 B1-3a: the instances whose removal closed their door
    /// ([`Self::retire_quiet_device`]): every request of one is refused `DeviceRetired` and builds
    /// no state of its device, the removal's own close lease aside; the other members of a device
    /// it shared ask for it as before. In memory only, as every state here.
    retired: BTreeSet<InstanceId>,
    next_arrival_sequence: u64,
    next_step_id: u64,
}

impl fmt::Debug for SeedScheduler {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SeedScheduler")
            .field("owner_epoch", &self.owner_epoch)
            .field("config", &self.config)
            .field("instance_count", &self.instances.len())
            .field("active_lease_count", &self.lease_locations.len())
            .finish()
    }
}

impl SeedScheduler {
    pub fn new(
        owner_epoch: OwnerEpoch,
        config: SchedulerConfig,
        takeover_instances: impl IntoIterator<Item = InstanceId>,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Self> {
        Self::new_for_devices(
            owner_epoch,
            config,
            BTreeMap::new(),
            takeover_instances,
            now_monotonic_ms,
        )
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device", "Derived, never stored"): the scheduler of devices `device_keys` groups (member →
    /// device key; an instance it does not name keys its own id). Each device has one state: one
    /// lease, one queue, one takeover cooldown and one last release. A takeover instance gives its
    /// device the takeover cooldown, so the whole group of a listed member gets it.
    pub fn new_for_devices(
        owner_epoch: OwnerEpoch,
        config: SchedulerConfig,
        device_keys: BTreeMap<InstanceId, InstanceId>,
        takeover_instances: impl IntoIterator<Item = InstanceId>,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Self> {
        let config = config.validate()?;
        let cooldown_until = now_monotonic_ms
            .checked_add(config.takeover_cooldown_ms)
            .ok_or(SchedulerError::ExpiryOverflow)?;
        let device = |instance_id: InstanceId| {
            device_keys
                .get(&instance_id)
                .copied()
                .unwrap_or(instance_id)
        };
        let mut instances = BTreeMap::new();
        for instance_id in takeover_instances {
            instances
                .entry(device(instance_id))
                .or_insert(InstanceState {
                    cooldown_until_monotonic_ms: cooldown_until,
                    ..InstanceState::default()
                });
        }
        Ok(Self {
            owner_epoch,
            config,
            lease_issuer: IdentifierIssuer::new()
                .map_err(|_| SchedulerError::IdentifierIssuance)?,
            instances,
            lease_locations: BTreeMap::new(),
            device_keys,
            retired: BTreeSet::new(),
            next_arrival_sequence: 1,
            next_step_id: 1,
        })
    }

    /// Workflow #437 MAPP-1: the device key of `instance_id`, its own id when the map names it
    /// not. Every entry point that takes an instance id resolves it here first.
    fn device(&self, instance_id: InstanceId) -> InstanceId {
        self.device_keys
            .get(&instance_id)
            .copied()
            .unwrap_or(instance_id)
    }

    /// Workflow #437 MAPP-1: the device key of `instance_id`, as the scheduler keys its state:
    /// the smallest instance id of its group, its own id when it is alone on its device.
    pub fn device_key(&self, instance_id: InstanceId) -> InstanceId {
        self.device(instance_id)
    }

    pub const fn owner_epoch(&self) -> OwnerEpoch {
        self.owner_epoch
    }

    pub const fn config(&self) -> SchedulerConfig {
        self.config
    }

    pub fn acquire(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeaseToken> {
        let preparation = self.prepare_acquire(
            request_id,
            instance_id,
            holder_id,
            connection_id,
            now_monotonic_ms,
        )?;
        self.commit_acquire(preparation, now_monotonic_ms)
    }

    /// A client lease's immediate try with the gate open; the Runtime's own grants use
    /// [`Self::prepare_claim_acquire`].
    pub fn prepare_acquire(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        let lease_ttl_ms = self.config.lease_ttl_ms;
        self.prepare_acquire_with_policy(
            request_id,
            instance_id,
            holder_id,
            connection_id,
            LeaseAcquisitionPolicy {
                priority: LeasePriority::Normal,
                lease_ttl_ms,
                kind: ClaimKind::ClientLease,
            },
            &ClaimGate::Open,
            now_monotonic_ms,
        )
    }

    pub fn prepare_acquire_with_ttl(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        lease_ttl_ms: u64,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        self.validate_claim_ttl(lease_ttl_ms)?;
        self.prepare_acquire_with_policy(
            request_id,
            instance_id,
            holder_id,
            connection_id,
            LeaseAcquisitionPolicy {
                priority: LeasePriority::Normal,
                lease_ttl_ms,
                kind: ClaimKind::ClientLease,
            },
            &ClaimGate::Open,
            now_monotonic_ms,
        )
    }

    /// Workflow #369 Q-3 (5), Q-6: an immediate try of `claim` on its instance. It is granted
    /// only on a free instance where no eligible entry waits (`QueueAhead` otherwise). Q-3 (4)
    /// (S6c): a routine claim that waits in the queue is never granted at once while `gate` holds
    /// it back (`GateHeld`); it waits queued. Workflow #437 MAPP-1: on its member's device, each
    /// queued entry judged by its own member's gate.
    pub fn prepare_claim_acquire(
        &mut self,
        claim: ClaimRequest,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        self.validate_claim_ttl(claim.lease_ttl_ms)?;
        self.prepare_acquire_with_policy(
            claim.request_id,
            claim.instance_id,
            claim.holder_id,
            claim.connection_id,
            LeaseAcquisitionPolicy {
                priority: claim.priority,
                lease_ttl_ms: claim.lease_ttl_ms,
                kind: claim.kind,
            },
            &gate,
            now_monotonic_ms,
        )
    }

    /// Prepares an exclusive current lease that permits resource retirement only.
    pub fn prepare_resource_close(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        self.prepare_dedicated_lease(
            request_id,
            instance_id,
            holder_id,
            connection_id,
            ClaimKind::ResourceClose,
            ClaimGate::Open,
            now_monotonic_ms,
        )
    }

    /// [`Self::prepare_resource_close`] for a dedicated lease of `kind` (Workflow #369 Q-2).
    /// Workflow #369 §5.1 (review M-2): only an entry that `gate` lets through refuses it
    /// (`TransferNotSafe`); a routine entry the pause holds back waits for the device. #480 PG-1:
    /// an autostart entry whose member `gate` says its claim ends at its grant neither refuses it
    /// nor is an entry ahead of it (`QueueAhead`): it is granted after the lease, in its place.
    /// #480 PG-2b: when `gate` says the lease is `instance_id`'s own pause handing its device back
    /// ([`PauseHandBack`]), an entry of `instance_id` that pause holds back is not ahead of it
    /// either; it keeps its place and is granted after the resume.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_dedicated_lease(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        kind: ClaimKind,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        // A member removed from a device others share: its own refusal, before what waits there.
        self.refuse_retired(instance_id)?;
        if self.refusing_count_of(instance_id, &gate, now_monotonic_ms) > 0 {
            return Err(SchedulerError::TransferNotSafe);
        }
        let lease_ttl_ms = self.config.lease_ttl_ms;
        let mut preparation = self.prepare_acquire_with_policy(
            request_id,
            instance_id,
            holder_id,
            connection_id,
            LeaseAcquisitionPolicy {
                priority: LeasePriority::Normal,
                lease_ttl_ms,
                kind,
            },
            &DedicatedLeaseGate {
                gates: &gate,
                member: instance_id,
            },
            now_monotonic_ms,
        )?;
        match &mut preparation {
            LeasePreparation::New(prepared) => prepared.resource_close_only = true,
            LeasePreparation::Existing(_) => return Err(SchedulerError::ResourceCloseOnly),
        }
        Ok(preparation)
    }

    /// Workflow #437 MAPP-1c (`contracts/device-group.md`, "Device-level actions", rows 7 and
    /// 15): the resource-close-only lease of `instance_id` (kind `ResourceClose`, the scheduler's
    /// lease TTL) that closes the session a keyless observation of a member of a device group of
    /// several opened, before that observation lets the device go. It is prepared only on a free
    /// device (a holder refuses it, `Busy`, or `LeaseExpired` while a lapsed one is not ended
    /// yet), whatever waits in the device's queue and while the device's takeover cooldown runs:
    /// it takes no entry out of the queue, so the entry that waited first is granted after the
    /// close in its place; it ends no cooldown; it carries no write authority
    /// ([`Self::validate_write`] refuses it, `ResourceCloseOnly`); and while the cooldown runs it
    /// hands the device to no one ([`Self::prepare_transfer_gated`]).
    pub fn prepare_session_close_ahead(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        self.refuse_retired(instance_id)?;
        {
            let device = self.device(instance_id);
            let state = self.instances.entry(device).or_default();
            if let Some(lease) = &state.lease {
                if lease.token.expires_at_monotonic_ms() <= now_monotonic_ms {
                    return Err(SchedulerError::LeaseExpired);
                }
                return Err(SchedulerError::Busy {
                    holder_id: lease.token.holder_id(),
                    lease_id: lease.token.lease_id(),
                    expires_at_monotonic_ms: lease.token.expires_at_monotonic_ms(),
                });
            }
        }
        let expires_at_monotonic_ms =
            self.expiry_from_ttl(now_monotonic_ms, self.config.lease_ttl_ms)?;
        let lease_id = *self
            .lease_issuer
            .mint_lease_id()
            .map_err(|_| SchedulerError::IdentifierIssuance)?
            .transport();
        let token = LeaseToken::new(
            self.owner_epoch,
            lease_id,
            instance_id,
            holder_id,
            expires_at_monotonic_ms,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        Ok(LeasePreparation::New(PreparedLease {
            token,
            connection_id,
            acquire_request_id: request_id,
            priority: LeasePriority::Normal,
            resource_close_only: true,
            kind: ClaimKind::ResourceClose,
            from_queue: false,
            closes_ahead: true,
            retiring: false,
        }))
    }

    /// Workflow #437 MAPP-1: on the device of `instance_id`, whose one lease any member's holder
    /// keeps; the token names `instance_id`, the member.
    #[allow(clippy::too_many_arguments)]
    fn prepare_acquire_with_policy(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        policy: LeaseAcquisitionPolicy,
        gate: &dyn MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        self.refuse_retired(instance_id)?;
        {
            let device = self.device(instance_id);
            let state = self.instances.entry(device).or_default();
            if state.cooldown_until_monotonic_ms > now_monotonic_ms {
                return Err(SchedulerError::Cooldown {
                    retry_after_ms: state.cooldown_until_monotonic_ms - now_monotonic_ms,
                });
            }
            state.cooldown_until_monotonic_ms = 0;
            if let Some(lease) = &state.lease {
                if lease.token.expires_at_monotonic_ms() <= now_monotonic_ms {
                    return Err(SchedulerError::LeaseExpired);
                }
                if lease.acquire_request_id == request_id
                    && lease.connection_id == connection_id
                    && lease.token.holder_id() == holder_id
                {
                    return Ok(LeasePreparation::Existing(lease.token.clone()));
                }
                return Err(SchedulerError::Busy {
                    holder_id: lease.token.holder_id(),
                    lease_id: lease.token.lease_id(),
                    expires_at_monotonic_ms: lease.token.expires_at_monotonic_ms(),
                });
            }
            if let Some(ahead) = first_ahead(state, gate, now_monotonic_ms) {
                return Err(queue_ahead(state, ahead));
            }
            // Workflow #369 Q-3 (4) (S6c): while a pause holds the gate, a routine claim that
            // waits in the queue (a ladder, a startup package) waits as a gated entry from the
            // first moment, even on a free instance (since emu-watch the autostart claim is no
            // routine claim and a pause never holds it). A policy dispatch is never
            // queued: its pause deferral is the admission's own, before the scheduler is asked.
            // Workflow #386 SR-4a3: so does a startup package or an autostart claim blackout
            // silence holds back.
            if gate.gate_of(instance_id).holds(policy.kind)
                && policy.kind != ClaimKind::PolicyDispatch
            {
                return Err(SchedulerError::GateHeld);
            }
        }
        let expires_at_monotonic_ms =
            self.expiry_from_ttl(now_monotonic_ms, policy.lease_ttl_ms)?;
        let lease_id = *self
            .lease_issuer
            .mint_lease_id()
            .map_err(|_| SchedulerError::IdentifierIssuance)?
            .transport();
        let token = LeaseToken::new(
            self.owner_epoch,
            lease_id,
            instance_id,
            holder_id,
            expires_at_monotonic_ms,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        Ok(LeasePreparation::New(PreparedLease {
            token,
            connection_id,
            acquire_request_id: request_id,
            priority: policy.priority,
            resource_close_only: false,
            kind: policy.kind,
            from_queue: false,
            closes_ahead: false,
            retiring: false,
        }))
    }

    pub fn commit_acquire(
        &mut self,
        preparation: LeasePreparation,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeaseToken> {
        let LeasePreparation::New(prepared) = preparation else {
            let LeasePreparation::Existing(token) = preparation else {
                unreachable!();
            };
            return Ok(token);
        };
        self.validate_epoch(&prepared.token)?;
        if prepared.token.expires_at_monotonic_ms() <= now_monotonic_ms {
            return Err(SchedulerError::LeaseExpired);
        }
        let device = self.device(prepared.token.instance_id());
        // Workflow #513 B1-3a: a preparation made before its instance was retired is not granted
        // after it; the removal's own close lease is.
        if self.retired.contains(&prepared.token.instance_id()) && !prepared.retiring {
            return Err(SchedulerError::DeviceRetired);
        }
        let state = self
            .instances
            .get_mut(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        // Workflow #437 MAPP-1c: a session close ahead is granted through the takeover cooldown
        // (`prepare_session_close_ahead`); every other grant waits it out, as before.
        if !prepared.closes_ahead && state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return Err(SchedulerError::Cooldown {
                retry_after_ms: state.cooldown_until_monotonic_ms - now_monotonic_ms,
            });
        }
        if let Some(lease) = &state.lease {
            return Err(SchedulerError::Busy {
                holder_id: lease.token.holder_id(),
                lease_id: lease.token.lease_id(),
                expires_at_monotonic_ms: lease.token.expires_at_monotonic_ms(),
            });
        }
        if prepared.from_queue {
            let position = state
                .queue
                .iter()
                .position(|entry| entry.request_id == prepared.acquire_request_id)
                .ok_or(SchedulerError::QueueMissing)?;
            state.queue.remove(position);
        }
        let lease_id = prepared.token.lease_id();
        let token = prepared.token;
        state.lease = Some(LeaseEntry {
            token: token.clone(),
            connection_id: prepared.connection_id,
            resource_close_only: prepared.resource_close_only,
            acquire_request_id: prepared.acquire_request_id,
            last_renew: None,
            priority: prepared.priority,
            destructive_step: None,
            preempt_requested: false,
            kind: prepared.kind,
            lent: false,
            closes_ahead: prepared.closes_ahead,
        });
        refresh_preempt_requested(state);
        state.last_release = None;
        self.lease_locations.insert(lease_id, device);
        Ok(token)
    }

    /// A client `QueueLease` with the gate open and an immediate grant allowed.
    pub fn request_queued(
        &mut self,
        request: QueueLeaseRequest,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<QueueAdmissionOutcome> {
        self.request_queued_gated(request, ClaimGate::Open, true, now_monotonic_ms)
    }

    /// A client `QueueLease` (Workflow #369 Q-3, Q-6): a free instance grants at once only when
    /// `immediate_allowed` (the caller holds the instance's admission) and no eligible entry
    /// waits; otherwise the request queues behind the entries ahead of it. Workflow #437 MAPP-1:
    /// in its member's device's one queue, where it asks no preemption of a holder that serves
    /// another member. A request with a TTL of its own is granted that one, at once or from the
    /// queue, whoever hands the device on.
    pub fn request_queued_gated(
        &mut self,
        request: QueueLeaseRequest,
        gate: impl MemberGates,
        immediate_allowed: bool,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<QueueAdmissionOutcome> {
        let QueueLeaseRequest {
            request_id,
            instance_id,
            holder_id,
            connection_id,
            priority,
            timeout_ms,
            lease_ttl_ms,
        } = request;
        if timeout_ms == 0 || timeout_ms > self.config.maximum_queue_timeout_ms {
            return Err(SchedulerError::QueueTimeoutInvalid);
        }
        let lease_ttl_ms = match lease_ttl_ms {
            Some(own) => {
                self.validate_claim_ttl(own)?;
                own
            }
            None => self.config.lease_ttl_ms,
        };
        self.refuse_retired(instance_id)?;
        if let Some(decision) =
            self.replay_queue_request(request_id, instance_id, holder_id, connection_id, priority)?
        {
            if matches!(
                &decision,
                QueueAdmissionDecision::Queued(queued)
                    if queued.deadline_monotonic_ms() <= now_monotonic_ms
            ) {
                self.remove_queued_request(request_id)?;
                return Err(SchedulerError::QueueExpired);
            }
            return Ok(QueueAdmissionOutcome {
                decision,
                expired: Vec::new(),
            });
        }
        let expired = self.take_expired_for_instance(instance_id, now_monotonic_ms)?;
        let (has_active_lease, cooldown_until, entry_ahead) = {
            let device = self.device(instance_id);
            let state = self.instances.entry(device).or_default();
            (
                state.lease.is_some(),
                state.cooldown_until_monotonic_ms,
                first_eligible(state, &gate, now_monotonic_ms).is_some(),
            )
        };
        if !has_active_lease {
            if cooldown_until > now_monotonic_ms {
                return Err(SchedulerError::Cooldown {
                    retry_after_ms: cooldown_until - now_monotonic_ms,
                });
            }
            // Workflow #437 G1: a member whose device is held for another member
            // (`ClaimGate::DeviceHeld`) waits queued, in its place, from the first moment.
            if immediate_allowed
                && !entry_ahead
                && !gate.gate_of(instance_id).holds(ClaimKind::ClientLease)
            {
                let preparation = self.prepare_acquire_with_policy(
                    request_id,
                    instance_id,
                    holder_id,
                    connection_id,
                    LeaseAcquisitionPolicy {
                        priority,
                        lease_ttl_ms,
                        kind: ClaimKind::ClientLease,
                    },
                    &gate,
                    now_monotonic_ms,
                )?;
                return Ok(QueueAdmissionOutcome {
                    decision: QueueAdmissionDecision::Lease(preparation),
                    expired,
                });
            }
        }
        let deadline_monotonic_ms = now_monotonic_ms
            .checked_add(timeout_ms)
            .ok_or(SchedulerError::ExpiryOverflow)?;
        let queued = self.insert_queue_entry(QueueEntry {
            request_id,
            instance_id,
            holder_id,
            connection_id,
            priority,
            deadline_monotonic_ms,
            arrival_sequence: 0,
            kind: ClaimKind::ClientLease,
            lease_ttl_ms,
            may_preempt: true,
        })?;
        Ok(QueueAdmissionOutcome {
            decision: QueueAdmissionDecision::Queued(queued),
            expired,
        })
    }

    /// Workflow #369 Q-6, Q-7: queues a Runtime-internal claim with no deadline. It never
    /// requests a preemption, whatever its priority. A ladder continuation is queued only by
    /// the current holder of its instance.
    pub fn enqueue_claim(
        &mut self,
        claim: ClaimRequest,
        _now_monotonic_ms: u64,
    ) -> SchedulerResult<QueuedLease> {
        self.validate_claim_ttl(claim.lease_ttl_ms)?;
        self.refuse_retired(claim.instance_id)?;
        if self.instances.values().any(|state| {
            state
                .lease
                .as_ref()
                .is_some_and(|lease| lease.acquire_request_id == claim.request_id)
                || state
                    .queue
                    .iter()
                    .any(|entry| entry.request_id == claim.request_id)
        }) {
            return Err(SchedulerError::QueueRequestMismatch);
        }
        if claim.kind.holder_owned() {
            let holder = self
                .instances
                .get(&self.device(claim.instance_id))
                .and_then(|state| state.lease.as_ref())
                .ok_or(SchedulerError::LeaseMissing)?;
            if holder.token.holder_id() != claim.holder_id {
                return Err(SchedulerError::HolderMismatch);
            }
        }
        self.insert_queue_entry(QueueEntry {
            request_id: claim.request_id,
            instance_id: claim.instance_id,
            holder_id: claim.holder_id,
            connection_id: claim.connection_id,
            priority: claim.priority,
            deadline_monotonic_ms: CLAIM_NO_DEADLINE_MONOTONIC_MS,
            arrival_sequence: 0,
            kind: claim.kind,
            lease_ttl_ms: claim.lease_ttl_ms,
            may_preempt: false,
        })
    }

    /// Queues `entry` on the device of the member it serves (Workflow #437 MAPP-1: one queue per
    /// device, its depth bound per device).
    fn insert_queue_entry(&mut self, mut entry: QueueEntry) -> SchedulerResult<QueuedLease> {
        self.refuse_retired(entry.instance_id)?;
        let arrival_sequence = self.next_arrival_sequence;
        let next_arrival_sequence = self
            .next_arrival_sequence
            .checked_add(1)
            .ok_or(SchedulerError::QueueSequenceOverflow)?;
        let device = self.device(entry.instance_id);
        let state = self.instances.entry(device).or_default();
        if state.queue.len() >= self.config.max_queue_depth_per_instance {
            return Err(SchedulerError::QueueFull);
        }
        self.next_arrival_sequence = next_arrival_sequence;
        entry.arrival_sequence = arrival_sequence;
        let request_id = entry.request_id;
        state.queue.push(entry);
        sort_queue(&mut state.queue);
        refresh_preempt_requested(state);
        queued_by_request(state, request_id)
    }

    /// Workflow #369 Q-4: the kind of the entry the pump would grant on `instance_id` now: the
    /// instance is free and out of takeover cooldown, and an eligible entry waits. Workflow #437
    /// MAPP-1: on its device, whichever member the entry serves.
    pub fn grant_candidate(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> Option<ClaimKind> {
        let state = self.instances.get(&self.device(instance_id))?;
        if state.lease.is_some() || state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return None;
        }
        first_eligible(state, &gate, now_monotonic_ms).map(|position| state.queue[position].kind)
    }

    /// Workflow #387 D1c: the request of the entry [`Self::grant_candidate`] names, so that the
    /// host can hold a ladder claim back until performance control releases its instance.
    pub fn grant_candidate_request(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> Option<RequestId> {
        let state = self.instances.get(&self.device(instance_id))?;
        if state.lease.is_some() || state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return None;
        }
        first_eligible(state, &gate, now_monotonic_ms)
            .map(|position| state.queue[position].request_id)
    }

    /// Workflow #369 Q-4: prepares the pump's grant of the first eligible entry on a free
    /// instance, with that entry's TTL. `None` when there is nothing to grant. Workflow #437
    /// MAPP-1: on its device; the token names the member the entry serves.
    pub fn prepare_queued_grant(
        &mut self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Option<PreparedLease>> {
        let Some(state) = self.instances.get(&self.device(instance_id)) else {
            return Ok(None);
        };
        if state.lease.is_some() || state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return Ok(None);
        }
        let Some(position) = first_eligible(state, &gate, now_monotonic_ms) else {
            return Ok(None);
        };
        let entry = state.queue[position].clone();
        self.prepare_grant_of_entry(entry, now_monotonic_ms)
            .map(Some)
    }

    /// Workflow #437 G1 (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device"): the entries the queue's grant may give a free device now, out of its takeover
    /// cooldown, in the queue's order (priority, then arrival), each by its own member's gate:
    /// the host passes over an entry its own member's performance directive or ladder wait holds
    /// and grants the first it lets through. Empty when the device is held or in its cooldown.
    pub fn grant_candidates(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> Vec<QueuedCandidate> {
        let Some(state) = self.instances.get(&self.device(instance_id)) else {
            return Vec::new();
        };
        if state.lease.is_some() || state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return Vec::new();
        }
        state
            .queue
            .iter()
            .filter(|entry| entry.eligible(&gate, now_monotonic_ms))
            .map(|entry| QueuedCandidate {
                request_id: entry.request_id,
                instance_id: entry.instance_id,
                kind: entry.kind,
            })
            .collect()
    }

    /// Workflow #437 G1: [`Self::prepare_queued_grant`] of the entry of `request_id`, the one the
    /// host chose from [`Self::grant_candidates`] under the same gates and clock reading: prepared
    /// only while the device is free and out of its takeover cooldown and that entry still waits,
    /// eligible; `None` otherwise. The token names the member the entry serves.
    pub fn prepare_queued_grant_of(
        &mut self,
        instance_id: InstanceId,
        request_id: RequestId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Option<PreparedLease>> {
        let Some(state) = self.instances.get(&self.device(instance_id)) else {
            return Ok(None);
        };
        if state.lease.is_some() || state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return Ok(None);
        }
        let Some(entry) = state
            .queue
            .iter()
            .find(|entry| entry.request_id == request_id && entry.eligible(&gate, now_monotonic_ms))
            .cloned()
        else {
            return Ok(None);
        };
        self.prepare_grant_of_entry(entry, now_monotonic_ms)
            .map(Some)
    }

    /// The queue's grant of `entry`, with that entry's TTL.
    fn prepare_grant_of_entry(
        &mut self,
        entry: QueueEntry,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<PreparedLease> {
        let expires_at_monotonic_ms = self.expiry_from_ttl(now_monotonic_ms, entry.lease_ttl_ms)?;
        let lease_id = *self
            .lease_issuer
            .mint_lease_id()
            .map_err(|_| SchedulerError::IdentifierIssuance)?
            .transport();
        let token = LeaseToken::new(
            self.owner_epoch,
            lease_id,
            entry.instance_id,
            entry.holder_id,
            expires_at_monotonic_ms,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        Ok(PreparedLease {
            token,
            connection_id: entry.connection_id,
            acquire_request_id: entry.request_id,
            priority: entry.priority,
            resource_close_only: false,
            kind: entry.kind,
            from_queue: true,
            closes_ahead: false,
            retiring: false,
        })
    }

    /// Workflow #369 Q-2: the queued entries of `instance_id` in grant order. Workflow #437
    /// MAPP-1: of its device, each naming the member it serves.
    pub fn queued_on(&self, instance_id: InstanceId) -> SchedulerResult<Vec<QueuedLease>> {
        let Some(state) = self.instances.get(&self.device(instance_id)) else {
            return Ok(Vec::new());
        };
        (0..state.queue.len())
            .map(|position| queued_at_position(state, position))
            .collect()
    }

    /// Workflow #369 Q-3 (4): how many entries on `instance_id` the gate lets through now.
    /// Workflow #437 MAPP-1: on its device, each by its own member's gate.
    pub fn eligible_count(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> usize {
        self.instances
            .get(&self.device(instance_id))
            .map_or(0, |state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| entry.eligible(&gate, now_monotonic_ms))
                    .count()
            })
    }

    /// Workflow #369 §5.1 (review M-2): the entries on `instance_id` that refuse a pause release
    /// or a dedicated lease: those `gate` lets through, except the holding ladder's own
    /// continuation (its ladder is the holder that the release already waits for) and (#480
    /// PG-1) an autostart entry whose member `gate` says its claim ends at its grant
    /// ([`MemberGates::autostart_ends_at_grant`]). Workflow #437 MAPP-1: on its device, whichever
    /// member each serves (a dedicated lease takes the device); a pause of one member counts its
    /// own with [`Self::member_refusing_count`].
    pub fn refusing_count(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> usize {
        self.refusing_count_of(instance_id, &gate, now_monotonic_ms)
    }

    fn refusing_count_of(
        &self,
        instance_id: InstanceId,
        gate: &dyn MemberGates,
        now_monotonic_ms: u64,
    ) -> usize {
        self.instances
            .get(&self.device(instance_id))
            .map_or(0, |state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| entry.refuses_hand_back(gate, now_monotonic_ms))
                    .count()
            })
    }

    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device"): [`Self::refusing_count`] of the entries that serve `instance_id` itself. A
    /// scheduling pause of one member waits only for that member's own work, so the claims of
    /// the device's other members never refuse its release. For an instance alone on its device
    /// it is `refusing_count`.
    pub fn member_refusing_count(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> usize {
        self.instances
            .get(&self.device(instance_id))
            .map_or(0, |state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| {
                        entry.instance_id == instance_id
                            && entry.refuses_hand_back(&gate, now_monotonic_ms)
                    })
                    .count()
            })
    }

    /// Workflow #369 §3.5, #411 A3: how many entries wait on every instance together (install
    /// and shutdown idle), less the entries the pause gate holds: a routine entry
    /// (`gated_by_pause`) on an instance whose routine gate a scheduling pause holds, as
    /// `held_by_pause` reads it (the caller reads the pauses before it takes the scheduler, as
    /// it reads `ClaimGate`). Such an entry does no work and waits for a resume. Every other
    /// entry counts: an operator or client entry (past its deadline or not), a holder-owned
    /// continuation, and a routine entry that a #403 resource fence holds or nothing holds.
    pub fn waiting_total(&self, held_by_pause: impl Fn(InstanceId) -> bool) -> usize {
        self.waiting_total_gated(|instance_id| {
            if held_by_pause(instance_id) {
                ClaimGate::RoutineHeld
            } else {
                ClaimGate::Open
            }
        })
    }

    /// [`Self::waiting_total`] with each instance's gate as `gate_of` reads it: an entry the
    /// gate holds does no work and does not count. Workflow #386 SR-4a3: neither does a startup
    /// package or an autostart claim blackout silence holds (it waits for the blackout's end,
    /// and a shutdown disconnects it as it disconnects a paused one).
    pub fn waiting_total_gated(&self, gate_of: impl Fn(InstanceId) -> ClaimGate) -> usize {
        // Workflow #437 MAPP-1: each entry by the gate of the member it serves.
        self.instances
            .values()
            .map(|state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| !gate_of(entry.instance_id).holds(entry.kind))
                    .count()
            })
            .sum()
    }

    /// Workflow #369 §5.3: whether a ladder holds `instance_id` or waits for it: the holder is
    /// a ladder (or its continuation's grant), or a ladder claim or continuation is queued.
    /// Workflow #437 MAPP-1: on its device, whichever member's ladder it is.
    pub fn ladder_active(&self, instance_id: InstanceId) -> bool {
        let is_ladder =
            |kind: ClaimKind| matches!(kind, ClaimKind::Ladder | ClaimKind::LadderContinuation);
        self.instances
            .get(&self.device(instance_id))
            .is_some_and(|state| {
                state
                    .lease
                    .as_ref()
                    .is_some_and(|lease| is_ladder(lease.kind))
                    || state.queue.iter().any(|entry| is_ladder(entry.kind))
            })
    }

    /// Workflow #369 H-6: the queued entries of `kind` on `instance_id`, in grant order.
    /// Workflow #437 MAPP-1: on its device.
    pub fn queued_of_kind(&self, instance_id: InstanceId, kind: ClaimKind) -> Vec<RequestId> {
        self.instances
            .get(&self.device(instance_id))
            .map_or_else(Vec::new, |state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| entry.kind == kind)
                    .map(|entry| entry.request_id)
                    .collect()
            })
    }

    /// [`Self::queued_of_kind`] of one member: the queued entries of `kind` on `instance_id`'s
    /// device that serve `instance_id` itself (the entry's own member), in grant order. The entries
    /// of the device's other members are left out; for an instance alone on its device it is
    /// [`Self::queued_of_kind`].
    pub fn member_queued_of_kind(
        &self,
        instance_id: InstanceId,
        kind: ClaimKind,
    ) -> Vec<RequestId> {
        self.instances
            .get(&self.device(instance_id))
            .map_or_else(Vec::new, |state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| entry.kind == kind && entry.instance_id == instance_id)
                    .map(|entry| entry.request_id)
                    .collect()
            })
    }

    pub fn poll_queued(
        &mut self,
        request_id: RequestId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<QueuePoll> {
        for state in self.instances.values() {
            if let Some(lease) = &state.lease
                && lease.acquire_request_id == request_id
            {
                if lease.connection_id != connection_id {
                    return Err(SchedulerError::QueueConnectionMismatch);
                }
                return Ok(QueuePoll::Granted(lease.token.clone()));
            }
        }
        let location = self
            .instances
            .iter()
            .find_map(|(instance_id, state)| {
                state
                    .queue
                    .iter()
                    .position(|entry| entry.request_id == request_id)
                    .map(|position| (*instance_id, position))
            })
            .ok_or(SchedulerError::QueueMissing)?;
        let (instance_id, position) = location;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::QueueMissing)?;
        if state.queue[position].connection_id != connection_id {
            return Err(SchedulerError::QueueConnectionMismatch);
        }
        if state.queue[position].deadline_monotonic_ms <= now_monotonic_ms {
            state.queue.remove(position);
            refresh_preempt_requested(state);
            return Err(SchedulerError::QueueExpired);
        }
        Ok(QueuePoll::Pending(queued_at_position(state, position)?))
    }

    /// Workflow #535 (`contracts/live-view.md`, "Window control"): the wait of the queued entry of
    /// `request_id` lasts until `deadline_monotonic_ms` where that is later than its own deadline;
    /// it is never made shorter. Its place, its priority and its TTL stay, and a client's own
    /// request stays bounded by `maximum_queue_timeout_ms`: only the host asks this, for a window
    /// behind a run whose end it knows. A wait that is over stays over (`QueueExpired`).
    pub fn extend_queued(
        &mut self,
        request_id: RequestId,
        connection_id: ConnectionId,
        deadline_monotonic_ms: u64,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<QueuedLease> {
        let (state, position) = self
            .instances
            .values_mut()
            .find_map(|state| {
                let position = state
                    .queue
                    .iter()
                    .position(|entry| entry.request_id == request_id)?;
                Some((state, position))
            })
            .ok_or(SchedulerError::QueueMissing)?;
        let entry = &mut state.queue[position];
        if entry.connection_id != connection_id {
            return Err(SchedulerError::QueueConnectionMismatch);
        }
        if entry.deadline_monotonic_ms <= now_monotonic_ms {
            return Err(SchedulerError::QueueExpired);
        }
        entry.deadline_monotonic_ms = entry.deadline_monotonic_ms.max(deadline_monotonic_ms);
        queued_at_position(state, position)
    }

    pub fn cancel_queued(
        &mut self,
        request_id: RequestId,
        connection_id: ConnectionId,
    ) -> SchedulerResult<CancelledQueuedLease> {
        let location = self
            .instances
            .iter()
            .find_map(|(instance_id, state)| {
                state
                    .queue
                    .iter()
                    .position(|entry| entry.request_id == request_id)
                    .map(|position| (*instance_id, position))
            })
            .ok_or(SchedulerError::QueueMissing)?;
        let (instance_id, position) = location;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::QueueMissing)?;
        if state.queue[position].connection_id != connection_id {
            return Err(SchedulerError::QueueConnectionMismatch);
        }
        let queued = queued_at_position(state, position)?;
        state.queue.remove(position);
        refresh_preempt_requested(state);
        Ok(CancelledQueuedLease { queued })
    }

    pub fn take_expired_queued(
        &mut self,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Vec<QueuedLease>> {
        let instance_ids = self.instances.keys().copied().collect::<Vec<_>>();
        let mut expired = Vec::new();
        for instance_id in instance_ids {
            expired.extend(self.take_expired_for_instance(instance_id, now_monotonic_ms)?);
        }
        Ok(expired)
    }

    pub fn remove_queued_for_connection(
        &mut self,
        connection_id: ConnectionId,
    ) -> SchedulerResult<Vec<CancelledQueuedLease>> {
        let mut removed = Vec::new();
        for state in self.instances.values_mut() {
            let mut position = 0;
            while position < state.queue.len() {
                if state.queue[position].connection_id == connection_id {
                    removed.push(CancelledQueuedLease {
                        queued: queued_at_position(state, position)?,
                    });
                    state.queue.remove(position);
                } else {
                    position += 1;
                }
            }
            refresh_preempt_requested(state);
        }
        Ok(removed)
    }

    /// The instances whose queued entries `connection_id` holds; Workflow #437 MAPP-1: the
    /// members those entries serve, each once, in instance id order.
    pub fn queued_instance_ids_for_connection(
        &self,
        connection_id: ConnectionId,
    ) -> Vec<InstanceId> {
        self.instances
            .values()
            .flat_map(|state| {
                state
                    .queue
                    .iter()
                    .filter(|entry| entry.connection_id == connection_id)
                    .map(|entry| entry.instance_id)
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The queued entries of `instance_id` that `connection_id` holds, removed. Workflow #437
    /// MAPP-1: only those that serve `instance_id` itself, on its device.
    pub fn remove_queued_for_connection_on_instance(
        &mut self,
        instance_id: InstanceId,
        connection_id: ConnectionId,
    ) -> SchedulerResult<Vec<CancelledQueuedLease>> {
        let device = self.device(instance_id);
        let Some(state) = self.instances.get_mut(&device) else {
            return Ok(Vec::new());
        };
        let mut removed = Vec::new();
        let mut position = 0;
        while position < state.queue.len() {
            if state.queue[position].connection_id == connection_id
                && state.queue[position].instance_id == instance_id
            {
                removed.push(CancelledQueuedLease {
                    queued: queued_at_position(state, position)?,
                });
                state.queue.remove(position);
            } else {
                position += 1;
            }
        }
        refresh_preempt_requested(state);
        Ok(removed)
    }

    /// Every queued entry of `instance_id`, removed. Workflow #437 MAPP-1: only those that serve
    /// `instance_id` itself; the device's other members keep theirs.
    pub fn remove_queued_for_instance(
        &mut self,
        instance_id: InstanceId,
    ) -> SchedulerResult<Vec<CancelledQueuedLease>> {
        let device = self.device(instance_id);
        let Some(state) = self.instances.get_mut(&device) else {
            return Ok(Vec::new());
        };
        let mut removed = Vec::with_capacity(state.queue.len());
        let mut position = 0;
        while position < state.queue.len() {
            if state.queue[position].instance_id == instance_id {
                removed.push(CancelledQueuedLease {
                    queued: queued_at_position(state, position)?,
                });
                state.queue.remove(position);
            } else {
                position += 1;
            }
        }
        refresh_preempt_requested(state);
        Ok(removed)
    }

    pub fn begin_destructive_step(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<FencedWrite> {
        self.validate_write(token, connection_id, now_monotonic_ms)?;
        let device = self.device(token.instance_id());
        let state = self
            .instances
            .get_mut(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_mut().ok_or(SchedulerError::LeaseMissing)?;
        if lease.destructive_step.is_some() {
            return Err(SchedulerError::DestructiveStateMismatch);
        }
        if lease.preempt_requested {
            return Err(SchedulerError::TransferNotSafe);
        }
        let next = self
            .next_step_id
            .checked_add(1)
            .ok_or(SchedulerError::StepSequenceOverflow)?;
        let step_id = std::num::NonZeroU64::new(self.next_step_id)
            .ok_or(SchedulerError::StepSequenceOverflow)?;
        let purpose = FencedWritePurpose::Business;
        let witness = issue_fenced_write(token.clone(), connection_id.0, step_id, purpose);
        self.next_step_id = next;
        lease.destructive_step = Some((step_id, purpose));
        Ok(witness)
    }

    /// Keeps the current owner's resources fenced while closing before a transfer.
    pub fn begin_resource_close(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<FencedWrite> {
        self.validate_current_lease(token, connection_id, now_monotonic_ms)?;
        let device = self.device(token.instance_id());
        let state = self
            .instances
            .get_mut(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_mut().ok_or(SchedulerError::LeaseMissing)?;
        if lease.destructive_step.is_some() {
            return Err(SchedulerError::DestructiveStateMismatch);
        }
        let next = self
            .next_step_id
            .checked_add(1)
            .ok_or(SchedulerError::StepSequenceOverflow)?;
        let step_id = std::num::NonZeroU64::new(self.next_step_id)
            .ok_or(SchedulerError::StepSequenceOverflow)?;
        let purpose = FencedWritePurpose::ResourceClose;
        let witness = issue_fenced_write(token.clone(), connection_id.0, step_id, purpose);
        self.next_step_id = next;
        lease.destructive_step = Some((step_id, purpose));
        Ok(witness)
    }

    /// Workflow #501 S4 fix round 1: marks the lease of `token` as lent to an external step's
    /// program (`lent`), or no longer. While it is lent, a pre-emption of it is deferred
    /// ([`TransferPreparation::Deferred`]) as during a destructive step; every other end of the
    /// lease is not. A lease that is gone or another's is refused as a write of it is
    /// (`LeaseMissing`, `LeaseMismatch`), and nothing changes.
    pub fn set_lease_lent(&mut self, token: &LeaseToken, lent: bool) -> SchedulerResult<()> {
        self.validate_epoch(token)?;
        let device = self.locate_token_instance(token)?;
        let lease = self
            .instances
            .get_mut(&device)
            .and_then(|state| state.lease.as_mut())
            .ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *token {
            return Err(SchedulerError::LeaseMismatch);
        }
        lease.lent = lent;
        Ok(())
    }

    pub fn finish_destructive_step(
        &mut self,
        witness: FencedWrite,
        connection_id: ConnectionId,
    ) -> SchedulerResult<()> {
        let token = witness.token();
        self.validate_epoch(token)?;
        let instance_id = self.locate_token_instance(token)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_mut().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *token
            || lease.connection_id != connection_id
            || witness.connection_id() != connection_id.0
        {
            return Err(SchedulerError::ConnectionMismatch);
        }
        if lease.destructive_step != Some((witness.step_id(), witness.purpose())) {
            return Err(SchedulerError::DestructiveStateMismatch);
        }
        lease.destructive_step = None;
        Ok(())
    }

    /// A transfer with the gate open; the Runtime's lease ends use
    /// [`Self::prepare_transfer_gated`].
    pub fn prepare_transfer(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseTransferReason,
        release_request_id: Option<RequestId>,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        self.prepare_transfer_gated(
            token,
            connection_id,
            reason,
            release_request_id,
            ClaimGate::Open,
            now_monotonic_ms,
        )
    }

    /// Workflow #369 Q-3, Q-4: hands the lease on to the first eligible entry (a holder-owned
    /// continuation first; expired and gated entries are skipped and stay as they are), with
    /// that entry's TTL. A preemption only goes to a client entry of higher priority. Workflow
    /// #437 MAPP-1: the first eligible entry of the device, whichever member it serves, each by
    /// its own member's gate; a preemption only to an entry of the holder's own member.
    pub fn prepare_transfer_gated(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseTransferReason,
        release_request_id: Option<RequestId>,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        if (reason == LeaseTransferReason::ExplicitRelease) != release_request_id.is_some() {
            return Err(SchedulerError::QueueRequestMismatch);
        }
        let lease = self.transferable_lease(token, connection_id)?;
        if lease.destructive_step.is_some() {
            return Ok(TransferPreparation::Deferred);
        }
        // Workflow #501 S4 fix round 1: while the holder lends the device to an external step's
        // program, which drives it with no destructive step of the holder's, a pre-emption waits
        // as it waits for a destructive step: the device is never handed on under the program.
        if reason == LeaseTransferReason::Preempted && lease.lent {
            return Ok(TransferPreparation::Deferred);
        }
        let state = self
            .instances
            .get(&self.device(token.instance_id()))
            .ok_or(SchedulerError::LeaseMissing)?;
        // Workflow #437 MAPP-1c: a session close ahead held through the device's takeover
        // cooldown (`prepare_session_close_ahead`) hands the device to no one while the cooldown
        // runs; its end only releases it. No other lease exists during a cooldown.
        if lease.closes_ahead && state.cooldown_until_monotonic_ms > now_monotonic_ms {
            return Ok(TransferPreparation::NoCandidate);
        }
        let Some(position) = first_eligible(state, &gate, now_monotonic_ms) else {
            return Ok(TransferPreparation::NoCandidate);
        };
        let queued = state.queue[position].clone();
        if reason == LeaseTransferReason::Preempted && !queued.asks_preemption_of(&lease) {
            return Ok(TransferPreparation::NoCandidate);
        }
        self.prepared_transfer(
            lease,
            queued,
            reason,
            release_request_id,
            false,
            now_monotonic_ms,
        )
    }

    /// Workflow #369 H-1: turns the lease end of `token` into a transfer to `claim`, which
    /// bypasses the queue (the queue stays as it is). A routine claim honours the gate: behind a
    /// closed gate there is no hand-off (`NoCandidate`).
    pub fn prepare_hand_off(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseTransferReason,
        claim: ClaimRequest,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        if reason == LeaseTransferReason::ExplicitRelease {
            return Err(SchedulerError::QueueRequestMismatch);
        }
        self.prepare_claim_hand_off(
            token,
            connection_id,
            reason,
            None,
            claim,
            &gate,
            now_monotonic_ms,
        )
    }

    /// Workflow #369 H-4, Q-3 (1) (S6b): [`Self::prepare_hand_off`] at the explicit release
    /// `release_request_id` of `token`: an operator's emulator control hands its key to the
    /// startup package's claim as it releases it, and the holder of a key on which a
    /// preparation failed hands it to the ladder that failure admitted (H-1, P1). Behind a
    /// closed gate there is no hand-off (`NoCandidate`), and the release is an ordinary one.
    pub fn prepare_release_hand_off(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        release_request_id: RequestId,
        claim: ClaimRequest,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        self.prepare_claim_hand_off(
            token,
            connection_id,
            LeaseTransferReason::ExplicitRelease,
            Some(release_request_id),
            claim,
            &gate,
            now_monotonic_ms,
        )
    }

    /// Workflow #437 MAPP-1: a hand-off stays on the holder's own member (the claim names the
    /// token's instance), judged by that member's gate.
    #[allow(clippy::too_many_arguments)]
    fn prepare_claim_hand_off(
        &mut self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseTransferReason,
        release_request_id: Option<RequestId>,
        claim: ClaimRequest,
        gate: &dyn MemberGates,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        self.validate_claim_ttl(claim.lease_ttl_ms)?;
        if claim.instance_id != token.instance_id() {
            return Err(SchedulerError::InstanceMismatch);
        }
        let lease = self.transferable_lease(token, connection_id)?;
        if lease.destructive_step.is_some() {
            return Ok(TransferPreparation::Deferred);
        }
        if gate.gate_of(claim.instance_id).holds(claim.kind) {
            return Ok(TransferPreparation::NoCandidate);
        }
        if self.instances.values().any(|state| {
            state
                .lease
                .as_ref()
                .is_some_and(|held| held.acquire_request_id == claim.request_id)
                || state
                    .queue
                    .iter()
                    .any(|entry| entry.request_id == claim.request_id)
        }) {
            return Err(SchedulerError::QueueRequestMismatch);
        }
        let queued = QueueEntry {
            request_id: claim.request_id,
            instance_id: claim.instance_id,
            holder_id: claim.holder_id,
            connection_id: claim.connection_id,
            priority: claim.priority,
            deadline_monotonic_ms: CLAIM_NO_DEADLINE_MONOTONIC_MS,
            arrival_sequence: 0,
            kind: claim.kind,
            lease_ttl_ms: claim.lease_ttl_ms,
            may_preempt: false,
        };
        self.prepared_transfer(
            lease,
            queued,
            reason,
            release_request_id,
            true,
            now_monotonic_ms,
        )
    }

    fn transferable_lease(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> SchedulerResult<LeaseEntry> {
        self.validate_epoch(token)?;
        let device = self.locate_token_instance(token)?;
        let state = self
            .instances
            .get(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *token {
            return Err(SchedulerError::LeaseMismatch);
        }
        if lease.connection_id != connection_id {
            return Err(SchedulerError::ConnectionMismatch);
        }
        Ok(lease.clone())
    }

    fn prepared_transfer(
        &mut self,
        from: LeaseEntry,
        queued: QueueEntry,
        reason: LeaseTransferReason,
        release_request_id: Option<RequestId>,
        hand_off: bool,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<TransferPreparation> {
        let expires_at_monotonic_ms =
            self.expiry_from_ttl(now_monotonic_ms, queued.lease_ttl_ms)?;
        let lease_id = *self
            .lease_issuer
            .mint_lease_id()
            .map_err(|_| SchedulerError::IdentifierIssuance)?
            .transport();
        // Workflow #437 MAPP-1: the receiving entry's member, which on a device with several
        // members need not be the holder's.
        let to_token = LeaseToken::new(
            self.owner_epoch,
            lease_id,
            queued.instance_id,
            queued.holder_id,
            expires_at_monotonic_ms,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        Ok(TransferPreparation::Ready(Box::new(
            PreparedLeaseTransfer {
                from,
                queued,
                to_token,
                reason,
                release_request_id,
                hand_off,
            },
        )))
    }

    pub fn commit_transfer(
        &mut self,
        prepared: Box<PreparedLeaseTransfer>,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeaseToken> {
        let prepared = *prepared;
        self.validate_epoch(&prepared.from.token)?;
        self.validate_epoch(&prepared.to_token)?;
        if prepared.to_token.expires_at_monotonic_ms() <= now_monotonic_ms {
            return Err(SchedulerError::LeaseExpired);
        }
        let device = self.device(prepared.from.token.instance_id());
        let state = self
            .instances
            .get_mut(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        if state.lease.as_ref() != Some(&prepared.from) {
            return Err(SchedulerError::LeaseMismatch);
        }
        let queued = if prepared.hand_off {
            if state
                .queue
                .iter()
                .any(|entry| entry.request_id == prepared.queued.request_id)
            {
                return Err(SchedulerError::QueueRequestMismatch);
            }
            prepared.queued
        } else {
            let position = state
                .queue
                .iter()
                .position(|entry| *entry == prepared.queued)
                .ok_or(SchedulerError::QueueRequestMismatch)?;
            state.queue.remove(position)
        };
        let released = ReleasedLease {
            token: prepared.from.token.clone(),
            reason: transfer_release_reason(prepared.reason),
        };
        state.last_release = prepared.release_request_id.map(|request_id| ReleaseRecord {
            request_id,
            submitted_token: prepared.from.token.clone(),
            connection_id: prepared.from.connection_id,
            released,
        });
        let token = prepared.to_token;
        state.lease = Some(LeaseEntry {
            token: token.clone(),
            connection_id: queued.connection_id,
            resource_close_only: false,
            acquire_request_id: queued.request_id,
            last_renew: None,
            priority: queued.priority,
            destructive_step: None,
            preempt_requested: false,
            // Workflow #369 H-3: a granted continuation is its ladder's hold again.
            kind: if queued.kind == ClaimKind::LadderContinuation {
                ClaimKind::Ladder
            } else {
                queued.kind
            },
            lent: false,
            closes_ahead: false,
        });
        refresh_preempt_requested(state);
        self.lease_locations.remove(&prepared.from.token.lease_id());
        self.lease_locations.insert(token.lease_id(), device);
        Ok(token)
    }

    /// Workflow #369 Q-5: renews a Runtime-held lease to `lease_ttl_ms` from now (bounded as
    /// [`Self::prepare_acquire_with_ttl`] is). The lease id stays; the token is replaced. A
    /// hold that is gone answers `LeaseMissing`, a lapsed one `LeaseExpired`.
    pub fn renew_with_ttl(
        &mut self,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
        lease_ttl_ms: u64,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeaseToken> {
        self.validate_claim_ttl(lease_ttl_ms)?;
        self.validate_epoch(submitted_token)?;
        let expires_at = self.expiry_from_ttl(now_monotonic_ms, lease_ttl_ms)?;
        let owner_epoch = self.owner_epoch;
        let device = self.device(submitted_token.instance_id());
        let lease = self
            .instances
            .get_mut(&device)
            .and_then(|state| state.lease.as_mut())
            .filter(|lease| lease.token.lease_id() == submitted_token.lease_id())
            .ok_or(SchedulerError::LeaseMissing)?;
        validate_active_lease(lease, submitted_token, connection_id, now_monotonic_ms)?;
        let renewed = LeaseToken::new(
            owner_epoch,
            lease.token.lease_id(),
            submitted_token.instance_id(),
            lease.token.holder_id(),
            expires_at,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        lease.token = renewed.clone();
        Ok(renewed)
    }

    /// Workflow #369 §5.2: an install drain cancels every waiting entry of `instance_id` except
    /// the holder-owned continuation. Workflow #437 MAPP-1: the entries that serve `instance_id`
    /// itself, on its device.
    pub fn remove_queued_for_drain(
        &mut self,
        instance_id: InstanceId,
    ) -> SchedulerResult<Vec<CancelledQueuedLease>> {
        let device = self.device(instance_id);
        let Some(state) = self.instances.get_mut(&device) else {
            return Ok(Vec::new());
        };
        let mut removed = Vec::new();
        let mut position = 0;
        while position < state.queue.len() {
            if state.queue[position].kind.holder_owned()
                || state.queue[position].instance_id != instance_id
            {
                position += 1;
            } else {
                removed.push(CancelledQueuedLease {
                    queued: queued_at_position(state, position)?,
                });
                state.queue.remove(position);
            }
        }
        refresh_preempt_requested(state);
        Ok(removed)
    }

    pub fn renew(
        &mut self,
        request_id: RequestId,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeaseToken> {
        if let Some(renewed) = self.replayed_renew(request_id, submitted_token, connection_id)? {
            return Ok(renewed);
        }
        self.validate_epoch(submitted_token)?;
        let device = self.locate_token_instance(submitted_token)?;
        let expires_at = self.expiry_from_ttl(now_monotonic_ms, self.config.lease_ttl_ms)?;
        let state = self
            .instances
            .get_mut(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_mut().ok_or(SchedulerError::LeaseMissing)?;
        validate_active_lease(lease, submitted_token, connection_id, now_monotonic_ms)?;
        // Workflow #437 MAPP-1: the token keeps the member's id, not its device's key.
        let renewed = LeaseToken::new(
            self.owner_epoch,
            lease.token.lease_id(),
            lease.token.instance_id(),
            lease.token.holder_id(),
            expires_at,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        lease.last_renew = Some(RenewRecord {
            request_id,
            submitted_token: submitted_token.clone(),
            renewed_token: renewed.clone(),
        });
        lease.token = renewed.clone();
        Ok(renewed)
    }

    /// Recovers the most recent matching renew result without mutating lease state.
    pub fn replayed_renew(
        &self,
        request_id: RequestId,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> SchedulerResult<Option<LeaseToken>> {
        self.validate_epoch(submitted_token)?;
        let Some(lease) = self
            .instances
            .get(&self.device(submitted_token.instance_id()))
            .and_then(|state| state.lease.as_ref())
        else {
            return Ok(None);
        };
        let Some(record) = lease
            .last_renew
            .as_ref()
            .filter(|record| record.request_id == request_id)
        else {
            return Ok(None);
        };
        if record.submitted_token != *submitted_token {
            return Err(SchedulerError::LeaseMismatch);
        }
        if lease.connection_id != connection_id {
            return Err(SchedulerError::ConnectionMismatch);
        }
        Ok(Some(record.renewed_token.clone()))
    }

    pub fn release(
        &mut self,
        request_id: RequestId,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<ReleasedLease> {
        if let Some(released) = self.replayed_release(request_id, submitted_token, connection_id)? {
            return Ok(released);
        }
        self.validate_epoch(submitted_token)?;
        let instance_id = self.locate_token_instance(submitted_token)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        validate_active_lease(lease, submitted_token, connection_id, now_monotonic_ms)?;
        let released = ReleasedLease {
            token: lease.token.clone(),
            reason: LeaseReleaseReason::Explicit,
        };
        state.lease = None;
        state.last_release = Some(ReleaseRecord {
            request_id,
            submitted_token: submitted_token.clone(),
            connection_id,
            released: released.clone(),
        });
        self.lease_locations.remove(&submitted_token.lease_id());
        Ok(released)
    }

    /// Recovers the most recent matching release result without mutating lease state.
    pub fn replayed_release(
        &self,
        request_id: RequestId,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> SchedulerResult<Option<ReleasedLease>> {
        self.validate_epoch(submitted_token)?;
        let Some(record) = self
            .instances
            .get(&self.device(submitted_token.instance_id()))
            .and_then(|state| state.last_release.as_ref())
            .filter(|record| record.request_id == request_id)
        else {
            return Ok(None);
        };
        if record.submitted_token != *submitted_token {
            return Err(SchedulerError::LeaseMismatch);
        }
        if record.connection_id != connection_id {
            return Err(SchedulerError::ConnectionMismatch);
        }
        Ok(Some(record.released.clone()))
    }

    pub fn validate_write(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<()> {
        let lease = self.validate_current_lease(token, connection_id, now_monotonic_ms)?;
        if lease.resource_close_only {
            return Err(SchedulerError::ResourceCloseOnly);
        }
        Ok(())
    }

    /// Rechecks the existing in-progress boundary without granting a new operation.
    pub fn validate_destructive_step(
        &self,
        witness: &FencedWrite,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<()> {
        let lease =
            self.validate_current_lease(witness.token(), connection_id, now_monotonic_ms)?;
        if witness.connection_id() != connection_id.0
            || lease.destructive_step != Some((witness.step_id(), witness.purpose()))
        {
            return Err(SchedulerError::DestructiveStateMismatch);
        }
        Ok(())
    }

    fn validate_current_lease(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<&LeaseEntry> {
        self.validate_epoch(token)?;
        // Workflow #437 MAPP-1c: the takeover cooldown refuses every token but that of the
        // device's session close ahead (`prepare_session_close_ahead`), which it admits for its
        // close only (`validate_write` still refuses it).
        let closes_ahead = |state: &InstanceState| {
            state
                .lease
                .as_ref()
                .is_some_and(|lease| lease.closes_ahead && lease.token == *token)
        };
        if let Some(state) = self.instances.get(&self.device(token.instance_id()))
            && state.cooldown_until_monotonic_ms > now_monotonic_ms
            && !closes_ahead(state)
        {
            return Err(SchedulerError::Cooldown {
                retry_after_ms: state.cooldown_until_monotonic_ms - now_monotonic_ms,
            });
        }
        let device = self.locate_token_instance(token)?;
        let state = self
            .instances
            .get(&device)
            .ok_or(SchedulerError::LeaseMissing)?;
        if state.cooldown_until_monotonic_ms > now_monotonic_ms && !closes_ahead(state) {
            return Err(SchedulerError::Cooldown {
                retry_after_ms: state.cooldown_until_monotonic_ms - now_monotonic_ms,
            });
        }
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        validate_active_lease(lease, token, connection_id, now_monotonic_ms)?;
        Ok(lease)
    }

    pub fn due_tokens(&self, now_monotonic_ms: u64) -> Vec<LeaseToken> {
        self.instances
            .values()
            .filter_map(|state| {
                state
                    .lease
                    .as_ref()
                    .filter(|lease| lease.token.expires_at_monotonic_ms() <= now_monotonic_ms)
                    .map(|lease| lease.token.clone())
            })
            .collect()
    }

    pub fn tokens_for_connection(&self, connection_id: ConnectionId) -> Vec<LeaseToken> {
        self.instances
            .values()
            .filter_map(|state| {
                state
                    .lease
                    .as_ref()
                    .filter(|lease| lease.connection_id == connection_id)
                    .map(|lease| lease.token.clone())
            })
            .collect()
    }

    pub fn connection_for_token(&self, token: &LeaseToken) -> SchedulerResult<ConnectionId> {
        self.validate_epoch(token)?;
        let instance_id = self.locate_token_instance(token)?;
        let state = self
            .instances
            .get(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *token {
            return Err(SchedulerError::LeaseMismatch);
        }
        Ok(lease.connection_id)
    }

    pub fn expire_token(
        &mut self,
        submitted_token: &LeaseToken,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<ReleasedLease> {
        self.validate_epoch(submitted_token)?;
        let instance_id = self.locate_token_instance(submitted_token)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *submitted_token {
            return Err(SchedulerError::LeaseMismatch);
        }
        if lease.token.expires_at_monotonic_ms() > now_monotonic_ms {
            return Err(SchedulerError::LeaseNotExpired);
        }
        let lease = state.lease.take().ok_or(SchedulerError::LeaseMissing)?;
        self.lease_locations.remove(&lease.token.lease_id());
        state.last_release = None;
        Ok(ReleasedLease {
            token: lease.token,
            reason: LeaseReleaseReason::Expired,
        })
    }

    /// A lease end the Runtime owns. An explicit release (`release`, which keeps its replay) and
    /// an expiry (`expire_token`) have their own entries and are refused here. ISO-5a (#419,
    /// ISO-M row B20): a preempted lease whose transfer business capacity refused ends here
    /// (`Preempted`), as every other owned end does.
    pub fn release_owned(
        &mut self,
        submitted_token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
    ) -> SchedulerResult<ReleasedLease> {
        if matches!(
            reason,
            LeaseReleaseReason::Explicit | LeaseReleaseReason::Expired
        ) {
            return Err(SchedulerError::LeaseMismatch);
        }
        self.validate_epoch(submitted_token)?;
        let instance_id = self.locate_token_instance(submitted_token)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *submitted_token {
            return Err(SchedulerError::LeaseMismatch);
        }
        if lease.connection_id != connection_id {
            return Err(SchedulerError::ConnectionMismatch);
        }
        let lease = state.lease.take().ok_or(SchedulerError::LeaseMissing)?;
        self.lease_locations.remove(&lease.token.lease_id());
        state.last_release = None;
        Ok(ReleasedLease {
            token: lease.token,
            reason,
        })
    }

    pub fn rollback_lease(&mut self, token: &LeaseToken) -> SchedulerResult<()> {
        self.validate_epoch(token)?;
        let instance_id = self.locate_token_instance(token)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::LeaseMissing)?;
        let lease = state.lease.as_ref().ok_or(SchedulerError::LeaseMissing)?;
        if lease.token != *token {
            return Err(SchedulerError::LeaseMismatch);
        }
        state.lease = None;
        state.last_release = None;
        self.lease_locations.remove(&token.lease_id());
        Ok(())
    }

    pub fn active_tokens(&self) -> Vec<LeaseToken> {
        self.instances
            .values()
            .filter_map(|state| state.lease.as_ref().map(|lease| lease.token.clone()))
            .collect()
    }

    /// The lease that holds `instance_id`'s device. Workflow #437 MAPP-1: whichever member its
    /// token names; an answer about one member compares the token's instance.
    pub fn active_lease(&self, instance_id: InstanceId) -> Option<ActiveLease> {
        self.instances
            .get(&self.device(instance_id))
            .and_then(|state| state.lease.as_ref())
            .map(|lease| ActiveLease {
                token: lease.token.clone(),
                connection_id: lease.connection_id,
                priority: lease.priority,
                destructive_step_active: lease.destructive_step.is_some(),
                preempt_requested: lease.preempt_requested,
                kind: lease.kind,
            })
    }

    /// The entries waiting on `instance_id`'s device (Workflow #437 MAPP-1), whichever member
    /// each serves.
    pub fn queued_count(&self, instance_id: InstanceId) -> usize {
        self.instances
            .get(&self.device(instance_id))
            .map_or(0, |state| state.queue.len())
    }

    /// Whether `instance_id`'s device is in its takeover cooldown (Workflow #437 MAPP-1: one
    /// per device).
    pub fn cooldown_active(&self, instance_id: InstanceId, now_monotonic_ms: u64) -> bool {
        self.instances
            .get(&self.device(instance_id))
            .is_some_and(|state| state.cooldown_until_monotonic_ms > now_monotonic_ms)
    }

    /// Workflow #369 W-1: the kind of the first entry the gate lets through on `instance_id`,
    /// whether or not the instance is held. Workflow #437 MAPP-1: on its device, each entry by
    /// its own member's gate.
    pub fn first_eligible_kind(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> Option<ClaimKind> {
        let state = self.instances.get(&self.device(instance_id))?;
        first_eligible(state, &gate, now_monotonic_ms).map(|position| state.queue[position].kind)
    }

    /// Workflow #437 MAPP-1b (`contracts/device-group.md`, "One queue, one worker, one lease per
    /// device"): [`Self::first_eligible_kind`] with the member the entry serves, so that an answer
    /// about one member of a device group can tell its own waiting claim from another member's.
    pub fn first_eligible_claim(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
    ) -> Option<(InstanceId, ClaimKind)> {
        let state = self.instances.get(&self.device(instance_id))?;
        first_eligible(state, &gate, now_monotonic_ms).map(|position| {
            let entry = &state.queue[position];
            (entry.instance_id, entry.kind)
        })
    }

    /// Workflow #369 W-1: how long the instance's takeover cooldown still runs, if it does.
    /// Workflow #437 MAPP-1: its device's.
    pub fn cooldown_remaining_ms(
        &self,
        instance_id: InstanceId,
        now_monotonic_ms: u64,
    ) -> Option<u64> {
        self.instances
            .get(&self.device(instance_id))
            .and_then(|state| {
                state
                    .cooldown_until_monotonic_ms
                    .checked_sub(now_monotonic_ms)
            })
            .filter(|remaining_ms| *remaining_ms > 0)
    }

    /// The instances a lease holds. Workflow #437 MAPP-1: the member each device's token names.
    pub fn active_instance_ids(&self) -> Vec<InstanceId> {
        self.instances
            .values()
            .filter_map(|state| state.lease.as_ref().map(|lease| lease.token.instance_id()))
            .collect()
    }

    /// The instances the owner journal lists: held by a lease or in their takeover cooldown.
    /// Workflow #437 MAPP-1 (`contracts/device-group.md`, "Derived, never stored"): member ids,
    /// one per device: the holding member, else the device key (a member's id); the next start
    /// maps each to its group by the configuration in effect. For an instance alone on its
    /// device the ids are as before.
    pub fn protected_instance_ids(&self, now_monotonic_ms: u64) -> Vec<InstanceId> {
        self.instances
            .iter()
            .filter_map(|(device, state)| match &state.lease {
                Some(lease) => Some(lease.token.instance_id()),
                None => (state.cooldown_until_monotonic_ms > now_monotonic_ms).then_some(*device),
            })
            .collect()
    }

    pub fn clear_elapsed_cooldowns(&mut self, now_monotonic_ms: u64) -> bool {
        let mut changed = false;
        for state in self.instances.values_mut() {
            if state.cooldown_until_monotonic_ms != 0
                && state.cooldown_until_monotonic_ms <= now_monotonic_ms
            {
                state.cooldown_until_monotonic_ms = 0;
                changed = true;
            }
        }
        changed
    }

    /// Workflow #513 B1-3a (an instance removed while the Runtime runs): forgets the device
    /// `device_key` of an instance alone on its device, as a start of a configuration without it
    /// never builds its state: its state (last release, takeover cooldown) when it holds no lease
    /// and no queued entry, and its own entry of the member map when it keys itself. Nothing else
    /// changes; no other device key is touched. Returns whether a state was forgotten (`false`
    /// also when the device holds a lease or an entry, which keeps its state). An instance keyed to
    /// another member's device (a handset's application that leaves the others on it) goes out of the
    /// member map alone: the device's state is the others'.
    pub fn forget_idle_device(&mut self, device_key: InstanceId) -> bool {
        if self.device(device_key) != device_key {
            self.device_keys.remove(&device_key);
            return false;
        }
        let idle = self
            .instances
            .get(&device_key)
            .is_some_and(|state| state.lease.is_none() && state.queue.is_empty());
        if idle {
            self.instances.remove(&device_key);
        }
        if self
            .device_keys
            .get(&device_key)
            .is_some_and(|key| *key == device_key)
        {
            self.device_keys.remove(&device_key);
        }
        idle
    }

    /// Workflow #513 B1-3a: `DeviceRetired` for a request of an instance
    /// [`Self::retire_quiet_device`] retired, before anything of its device is read or built.
    fn refuse_retired(&self, instance_id: InstanceId) -> SchedulerResult<()> {
        if self.retired.contains(&instance_id) {
            return Err(SchedulerError::DeviceRetired);
        }
        Ok(())
    }

    /// Workflow #513 B1-3a (an instance removed while the Runtime runs): the scheduler's half of
    /// the removal's last refusal, its quiet and its door in one step. `instance_id`, a paused
    /// instance (its host judged that first), is retired when it and its device are quiet: no lease
    /// of the device, another member's included (a member leaves only a device nobody holds); no
    /// queued entry of the instance but routine ones, which its pause holds
    /// back ([`ClaimKind::gated_by_pause`]: a ladder, a startup package; the coordinator's ruling
    /// 83), while any other entry (a person's or a client's request, a holder's continuation, the
    /// Runtime's own operator or internal claim) keeps it not quiet; and, when `needs_close` (the
    /// removal closes a session on it), out of its takeover cooldown, whose close lease would be
    /// refused. The routine entries are taken out of the queue, in grant order, and answered for
    /// the host to end them; from then on every request of the instance is refused
    /// `DeviceRetired` and builds no state of its device, but the removal's own close lease
    /// ([`Self::prepare_retiring_close`]); the entries of the device's other members keep their
    /// places. `None`: the device is not quiet and is left as it was.
    pub fn retire_quiet_device(
        &mut self,
        instance_id: InstanceId,
        needs_close: bool,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Option<Vec<CancelledQueuedLease>>> {
        let in_use = self
            .instances
            .get(&self.device(instance_id))
            .is_some_and(|state| {
                state.lease.is_some()
                    || (needs_close && state.cooldown_until_monotonic_ms > now_monotonic_ms)
            });
        if in_use || !self.instance_is_quiet(instance_id) {
            return Ok(None);
        }
        let dropped = self.remove_queued_for_instance(instance_id)?;
        self.retired.insert(instance_id);
        Ok(Some(dropped))
    }

    /// Workflow #513 B1-4 (an instance's entry changed while the Runtime runs): whether nothing of
    /// `instance_id`, a paused instance (its host judged that first), holds its device or waits for
    /// it: no lease of it and no queued entry of it but the routine ones its pause holds back
    /// ([`ClaimKind::gated_by_pause`]: a ladder, a startup package). Fix round 1: the one quiet of a
    /// removal ([`Self::retire_quiet_device`], which takes those entries out) and of a change, which
    /// leaves them waiting: while the pause holds none of them is granted, so waiting for them to go
    /// would never end. Another member's lease or entry on the same device does not count. Nothing
    /// is changed.
    pub fn instance_is_quiet(&self, instance_id: InstanceId) -> bool {
        self.instances
            .get(&self.device(instance_id))
            .is_none_or(|state| {
                state
                    .lease
                    .as_ref()
                    .is_none_or(|lease| lease.token.instance_id() != instance_id)
                    && state.queue.iter().all(|entry| {
                        entry.instance_id != instance_id || entry.kind.gated_by_pause()
                    })
            })
    }

    /// Workflow #513 B1-3a: the resource-close-only lease of the removal that retired
    /// `instance_id` ([`Self::retire_quiet_device`]), the one lease such an instance is granted: it
    /// closes the instance's session before the instance leaves. An instance not retired is
    /// `InstanceMismatch`; a holder of its device (none can come after the retirement while the host
    /// holds the device's admission guard) is `Busy`.
    pub fn prepare_retiring_close(
        &mut self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<LeasePreparation> {
        if !self.retired.contains(&instance_id) {
            return Err(SchedulerError::InstanceMismatch);
        }
        let device = self.device(instance_id);
        let state = self.instances.entry(device).or_default();
        if let Some(lease) = &state.lease {
            return Err(SchedulerError::Busy {
                holder_id: lease.token.holder_id(),
                lease_id: lease.token.lease_id(),
                expires_at_monotonic_ms: lease.token.expires_at_monotonic_ms(),
            });
        }
        let expires_at_monotonic_ms =
            self.expiry_from_ttl(now_monotonic_ms, self.config.lease_ttl_ms)?;
        let lease_id = *self
            .lease_issuer
            .mint_lease_id()
            .map_err(|_| SchedulerError::IdentifierIssuance)?
            .transport();
        let token = LeaseToken::new(
            self.owner_epoch,
            lease_id,
            instance_id,
            holder_id,
            expires_at_monotonic_ms,
        )
        .map_err(|_| SchedulerError::InvalidConfig)?;
        Ok(LeasePreparation::New(PreparedLease {
            token,
            connection_id,
            acquire_request_id: request_id,
            priority: LeasePriority::Normal,
            resource_close_only: true,
            kind: ClaimKind::ResourceClose,
            from_queue: false,
            closes_ahead: false,
            retiring: true,
        }))
    }

    /// Workflow #513 B1-3a: `instance_id` taken out of the retired ones, for an instance of that id
    /// added while the Runtime runs (a start of its file holds no mark).
    pub fn reopen_device(&mut self, instance_id: InstanceId) {
        self.retired.remove(&instance_id);
    }

    /// Workflow #513 (`contracts/device-group.md`, "Handsets of one Android device"): `instance_id`,
    /// added while the Runtime runs, joins the device `device_key`, a member that keys its own
    /// device, as the map of a start of the applied file has it: from here on its requests queue
    /// there. The device's state and every other member's key stay as they are. Nothing for an
    /// instance alone on its device, which keys its own id. A `device_key` that keys no device of its
    /// own, and an `instance_id` the scheduler holds a state of (it would be left behind under a key
    /// nothing asks for any more), are `InstanceMismatch`, nothing changed.
    pub fn join_device(
        &mut self,
        instance_id: InstanceId,
        device_key: InstanceId,
    ) -> SchedulerResult<()> {
        if device_key == instance_id {
            return Ok(());
        }
        if self.device(device_key) != device_key || self.instances.contains_key(&instance_id) {
            return Err(SchedulerError::InstanceMismatch);
        }
        self.device_keys.insert(instance_id, device_key);
        Ok(())
    }

    /// Workflow #513 (since 0.12.197): each instance on the device of another member, with that
    /// device's key; one that keys its own device is not named. A change of who shares a device while
    /// the Runtime runs leaves the map a start of the applied file has.
    pub fn shared_devices(&self) -> BTreeMap<InstanceId, InstanceId> {
        self.device_keys
            .iter()
            .filter(|(member, device)| member != device)
            .map(|(member, device)| (*member, *device))
            .collect()
    }

    /// Workflow #513 B1-3a: whether the scheduler holds a state of the device `device_key` (its
    /// lease, last release, cooldown or queue).
    pub fn holds_device(&self, device_key: InstanceId) -> bool {
        self.instances.contains_key(&device_key)
    }

    fn replay_queue_request(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        holder_id: HolderId,
        connection_id: ConnectionId,
        priority: LeasePriority,
    ) -> SchedulerResult<Option<QueueAdmissionDecision>> {
        // Workflow #437 MAPP-1: a replay names the member its lease or entry serves.
        for state in self.instances.values() {
            if let Some(lease) = &state.lease
                && lease.acquire_request_id == request_id
            {
                if lease.token.instance_id() != instance_id
                    || lease.token.holder_id() != holder_id
                    || lease.priority != priority
                {
                    return Err(SchedulerError::QueueRequestMismatch);
                }
                if lease.connection_id != connection_id {
                    return Err(SchedulerError::QueueConnectionMismatch);
                }
                return Ok(Some(QueueAdmissionDecision::Lease(
                    LeasePreparation::Existing(lease.token.clone()),
                )));
            }
            if let Some((position, queued)) = state
                .queue
                .iter()
                .enumerate()
                .find(|(_, queued)| queued.request_id == request_id)
            {
                if queued.instance_id != instance_id
                    || queued.holder_id != holder_id
                    || queued.priority != priority
                {
                    return Err(SchedulerError::QueueRequestMismatch);
                }
                if queued.connection_id != connection_id {
                    return Err(SchedulerError::QueueConnectionMismatch);
                }
                return Ok(Some(QueueAdmissionDecision::Queued(queued_at_position(
                    state, position,
                )?)));
            }
        }
        Ok(None)
    }

    /// The expired entries of `instance_id`'s device, removed (Workflow #437 MAPP-1: whichever
    /// member each serves; each names its member).
    pub fn take_expired_for_instance(
        &mut self,
        instance_id: InstanceId,
        now_monotonic_ms: u64,
    ) -> SchedulerResult<Vec<QueuedLease>> {
        let device = self.device(instance_id);
        let Some(state) = self.instances.get_mut(&device) else {
            return Ok(Vec::new());
        };
        let mut expired = Vec::new();
        let mut position = 0;
        while position < state.queue.len() {
            if state.queue[position].deadline_monotonic_ms <= now_monotonic_ms {
                expired.push(queued_at_position(state, position)?);
                state.queue.remove(position);
            } else {
                position += 1;
            }
        }
        refresh_preempt_requested(state);
        Ok(expired)
    }

    fn remove_queued_request(&mut self, request_id: RequestId) -> SchedulerResult<()> {
        let (instance_id, position) = self
            .instances
            .iter()
            .find_map(|(instance_id, state)| {
                state
                    .queue
                    .iter()
                    .position(|entry| entry.request_id == request_id)
                    .map(|position| (*instance_id, position))
            })
            .ok_or(SchedulerError::QueueMissing)?;
        let state = self
            .instances
            .get_mut(&instance_id)
            .ok_or(SchedulerError::QueueMissing)?;
        state.queue.remove(position);
        refresh_preempt_requested(state);
        Ok(())
    }

    /// The bound of a requested TTL: above the heartbeat interval and at most the longest
    /// response deadline plus one heartbeat interval (1 805 s by default).
    fn validate_claim_ttl(&self, lease_ttl_ms: u64) -> SchedulerResult<()> {
        let maximum_lease_ttl_ms = ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS
            .checked_add(self.config.maximum_client_heartbeat_interval_ms)
            .ok_or(SchedulerError::ExpiryOverflow)?;
        if lease_ttl_ms <= self.config.maximum_client_heartbeat_interval_ms
            || lease_ttl_ms > maximum_lease_ttl_ms
        {
            return Err(SchedulerError::InvalidConfig);
        }
        Ok(())
    }

    fn expiry_from_ttl(&self, now_monotonic_ms: u64, lease_ttl_ms: u64) -> SchedulerResult<u64> {
        now_monotonic_ms
            .checked_add(lease_ttl_ms)
            .ok_or(SchedulerError::ExpiryOverflow)
    }

    fn validate_epoch(&self, token: &LeaseToken) -> SchedulerResult<()> {
        if token.owner_epoch() != self.owner_epoch {
            return Err(SchedulerError::StaleOwnerEpoch);
        }
        Ok(())
    }

    /// The device key of the lease `token` names (Workflow #437 MAPP-1: `lease_locations` maps
    /// a lease to its device key, and the token names the member).
    fn locate_token_instance(&self, token: &LeaseToken) -> SchedulerResult<InstanceId> {
        let device = self.device(token.instance_id());
        let located = self
            .lease_locations
            .get(&token.lease_id())
            .copied()
            .ok_or_else(|| {
                let state = self.instances.get(&device);
                if state.is_some_and(|state| state.cooldown_until_monotonic_ms > 0) {
                    SchedulerError::LeaseMissing
                } else {
                    SchedulerError::LeaseMismatch
                }
            })?;
        if located != device {
            return Err(SchedulerError::InstanceMismatch);
        }
        Ok(located)
    }
}

/// Workflow #369 Q-3: the holder-owned continuation first, then High before Normal, then
/// arrival order.
fn sort_queue(queue: &mut [QueueEntry]) {
    queue.sort_by(|left, right| {
        right
            .kind
            .holder_owned()
            .cmp(&left.kind.holder_owned())
            .then_with(|| right.priority.cmp(&left.priority))
            .then_with(|| left.arrival_sequence.cmp(&right.arrival_sequence))
    });
}

/// The first entry the gate lets through now (Q-3 (4)); Workflow #437 MAPP-1: each entry by its
/// own member's gate.
fn first_eligible(
    state: &InstanceState,
    gate: &dyn MemberGates,
    now_monotonic_ms: u64,
) -> Option<usize> {
    state
        .queue
        .iter()
        .position(|entry| entry.eligible(gate, now_monotonic_ms))
}

/// Q-3 (5): the entry an immediate try would jump: the first eligible one, but (#480 PG-1) an
/// autostart entry whose claim the caller says ends at its grant
/// ([`MemberGates::autostart_ends_at_grant`]; a dedicated lease's, else none).
fn first_ahead(
    state: &InstanceState,
    gate: &dyn MemberGates,
    now_monotonic_ms: u64,
) -> Option<usize> {
    state
        .queue
        .iter()
        .position(|entry| entry.eligible(gate, now_monotonic_ms) && !entry.ends_at_grant(gate))
}

/// Q-3 (5): the refusal of an immediate try that would jump the entry at `position`.
fn queue_ahead(state: &InstanceState, position: usize) -> SchedulerError {
    SchedulerError::QueueAhead {
        kind: state.queue[position].kind,
        position: u32::try_from(position)
            .ok()
            .and_then(|position| position.checked_add(1))
            .unwrap_or(u32::MAX),
    }
}

/// C3, Q-7: only a client entry at the head of the queue requests a preemption; Workflow #437
/// MAPP-1: of a holder that serves the entry's own member.
fn refresh_preempt_requested(state: &mut InstanceState) {
    let preempt_requested = state
        .lease
        .as_ref()
        .zip(state.queue.first())
        .is_some_and(|(lease, queued)| queued.asks_preemption_of(lease));
    if let Some(lease) = state.lease.as_mut() {
        lease.preempt_requested = preempt_requested;
    }
}

fn queued_by_request(state: &InstanceState, request_id: RequestId) -> SchedulerResult<QueuedLease> {
    let position = state
        .queue
        .iter()
        .position(|entry| entry.request_id == request_id)
        .ok_or(SchedulerError::QueueMissing)?;
    queued_at_position(state, position)
}

/// The entry at `position` of a device's queue, naming the member it serves (Workflow #437
/// MAPP-1).
fn queued_at_position(state: &InstanceState, position: usize) -> SchedulerResult<QueuedLease> {
    let entry = state
        .queue
        .get(position)
        .ok_or(SchedulerError::QueueMissing)?;
    let position = u32::try_from(position)
        .ok()
        .and_then(|position| position.checked_add(1))
        .ok_or(SchedulerError::QueueSequenceOverflow)?;
    let preempt_requested = state
        .lease
        .as_ref()
        .is_some_and(|lease| entry.asks_preemption_of(lease));
    Ok(QueuedLease {
        request_id: entry.request_id,
        instance_id: entry.instance_id,
        holder_id: entry.holder_id,
        connection_id: entry.connection_id,
        priority: entry.priority,
        position,
        deadline_monotonic_ms: entry.deadline_monotonic_ms,
        preempt_requested,
        kind: entry.kind,
    })
}

const fn transfer_release_reason(reason: LeaseTransferReason) -> LeaseReleaseReason {
    match reason {
        LeaseTransferReason::Preempted => LeaseReleaseReason::Preempted,
        LeaseTransferReason::ExplicitRelease => LeaseReleaseReason::Explicit,
        LeaseTransferReason::Disconnect => LeaseReleaseReason::Disconnect,
        LeaseTransferReason::Expired => LeaseReleaseReason::Expired,
        LeaseTransferReason::BackendFailure => LeaseReleaseReason::BackendFailure,
        LeaseTransferReason::HostShutdown => LeaseReleaseReason::HostShutdown,
    }
}

fn validate_active_lease(
    lease: &LeaseEntry,
    submitted_token: &LeaseToken,
    connection_id: ConnectionId,
    now_monotonic_ms: u64,
) -> SchedulerResult<()> {
    if lease.token.instance_id() != submitted_token.instance_id() {
        return Err(SchedulerError::InstanceMismatch);
    }
    if lease.token.lease_id() != submitted_token.lease_id() {
        return Err(SchedulerError::LeaseMismatch);
    }
    if lease.token.holder_id() != submitted_token.holder_id() {
        return Err(SchedulerError::HolderMismatch);
    }
    if lease.connection_id != connection_id {
        return Err(SchedulerError::ConnectionMismatch);
    }
    if lease.token.expires_at_monotonic_ms() <= now_monotonic_ms {
        return Err(SchedulerError::LeaseExpired);
    }
    if lease.token != *submitted_token {
        return Err(SchedulerError::LeaseMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
