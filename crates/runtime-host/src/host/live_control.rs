// SPDX-License-Identifier: AGPL-3.0-only

//! A window takes the device through a normal queued client lease. An eligible entry
//! already holds new policy dispatches back; no scheduling pause is set or resumed.
//! Its private request and holder are minted here, never supplied by the console.
//!
//! Since 0.12.205 (Workflow #535): it waits behind a run as long as that run can keep the
//! device ([`Control::follow_run`]). A person's refresh or gesture renews the grant, the same lease,
//! to the window's hold time from then once less than half of it is left
//! ([`HostShared::renew_window_lease`]), so it ends half a hold time to a whole one after the last;
//! a poll, the view's own renewal and a gesture on a stale picture renew nothing. Refreshes alone
//! renew it for a time of their own and no longer. It takes the device beside the Runtime's own
//! pause under which a battle handed over runs out, which stays as it is; what the looks at that
//! battle counted before is forgotten (`forget_run_out_counts`).
//!
//! Since 0.12.206 those times, and how old a picture may be, are the configuration's
//! (`live_view.control.*`, [`LiveViewControlSettings`]), as the window read them when it opened: the
//! scheduler grants the window's request for the hold time, at once or from the queue, so that the
//! first `held` writes no renewal of its own.
//!
//! Since 0.12.206 there are two kinds of it, told apart by the action that began it
//! ([`Control::on_video`]), and neither takes the other's actions: one acts on pictures it asks for
//! (`refresh`, `input`), for which the window's video stops, the other on the video itself (`press`,
//! `presence`; `live_video.rs`), which goes on. They share all that is about having the device: the
//! queue, the lease, its renewal, its checks and its return.
//!
//! Only the owning connection changes the claim. A writer ending a view, or a binding
//! change, revokes permission with one atomic store. The connection notices even while
//! idle, after any in-flight input has settled. Its disconnect path already cleans both
//! its queued requests and its tokens. Neither the registry nor a frame lock is held
//! while entering the scheduler, the ledger, the view or a device.

use super::live_input::ControlFrame;
use super::live_video::WindowScreen;
use super::live_view::unix_ms_at;
use super::*;
use crate::codes::LiveViewCode;
use actingcommand_contract::{
    HolderId, IssuedCausationId, LeasePriority, LiveViewControlAction, LiveViewControlAnswer,
    LiveViewControlCapabilities,
};
use actingcommand_runtime_config::LiveViewControlSettings;
use actingcommand_scheduler::ActiveLease;
use std::io;
use std::net::TcpStream;
use std::sync::Weak;

const CONTROL: ContractLocation = ContractLocation::LiveViewControl;

pub(super) fn control_refusal(code: LiveViewCode) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(code, CONTROL, RuntimeErrorCode::InvalidRequest),
        RuntimeReceiptState::Denied,
        None,
    )
}

fn invalid() -> RequestFailure {
    control_refusal(LiveViewCode::ControlInvalid)
}

fn busy() -> RequestFailure {
    control_refusal(LiveViewCode::ControlBusy)
}

fn stale() -> RequestFailure {
    control_refusal(LiveViewCode::ControlFrameStale)
}

/// A private queue or release failure has its own request id. The command
/// receives its own rejection under their common causation, never a copy
/// of the private request's terminal.
fn private_failure(mut failure: RequestFailure) -> RequestFailure {
    if !failure.poison_runtime {
        failure.terminal = None;
    }
    failure
}

pub(super) fn completed(answer: LiveViewControlAnswer) -> OperationSuccess {
    OperationSuccess {
        state: RuntimeReceiptState::Completed,
        terminal: None,
        result: RuntimeResult::LiveViewControlled { answer },
        failure_outcome: None,
    }
}

/// The view and the host share this intent. The scheduler alone owns the queue and
/// the lease; a grant is always read back there, including one won during cancellation.
pub(super) struct Control {
    id: RequestId,
    connection: ConnectionId,
    view_id: u64,
    instance: InstanceId,
    alias: String,
    device: InstanceId,
    members: Vec<InstanceId>,
    queue_id: RequestId,
    cause: IssuedCausationId,
    holder: HolderId,
    settings: LiveViewControlSettings,
    revoked: AtomicBool,
    in_use: AtomicBool,
    view_expiry: AtomicU64,
    deadline: AtomicU64,
    held: AtomicBool,
    /// When the window took the device, then when its last gesture on a current picture came, on the
    /// Runtime's monotonic clock: `refreshes_alone_ms` and `presence_alone_ms` count from here. Set
    /// before `held`.
    gesture_at: AtomicU64,
    /// Of a control on the window's video, and of no other: the device's screen, once it was read.
    video: Option<Mutex<Option<WindowScreen>>>,
    target_confirmed: AtomicBool,
    /// The connection an iPhone was plugged in under at this takeover's first look at it.
    cable: OnceLock<u32>,
    peer: Mutex<InputPeer>,
    frame: Mutex<Option<ControlFrame>>,
    // After an idle expiry the owner can still learn why it lost control. At most
    // one such answer per device, replaced at the next takeover.
    ended: OnceLock<LiveViewCode>,
}

/// Only the connection thread owns the socket, and only during the dispatch of
/// one input. A late worker cannot keep the connection alive after dispatch.
#[derive(Default)]
enum InputPeer {
    #[default]
    Missing,
    Socket(Weak<TcpStream>),
    #[cfg(test)]
    Direct,
}

struct Invocation<'a>(&'a Control);

impl Drop for Invocation<'_> {
    fn drop(&mut self) {
        self.0.in_use.store(false, Ordering::Release);
    }
}

enum Claim {
    Waiting(u64),
    Granted(LeaseToken),
    Ended(LiveViewCode),
}

/// Work a window waits behind: a run, which ends by itself. Never someone else's control,
/// a reconnect, a recovery or a resource close.
const fn is_run(kind: ClaimKind) -> bool {
    matches!(
        kind,
        ClaimKind::PolicyDispatch | ClaimKind::DirectTaskRun | ClaimKind::StartupPackage
    )
}

impl Control {
    pub(super) const fn id(&self) -> RequestId {
        self.id
    }

    pub(super) const fn connection_id(&self) -> ConnectionId {
        self.connection
    }

    pub(super) const fn view_id(&self) -> u64 {
        self.view_id
    }

    pub(super) const fn instance_id(&self) -> InstanceId {
        self.instance
    }

    pub(super) fn members(&self) -> &[InstanceId] {
        &self.members
    }

    pub(super) fn alias(&self) -> &str {
        &self.alias
    }

    pub(super) const fn settings(&self) -> &LiveViewControlSettings {
        &self.settings
    }

    pub(super) const fn device(&self) -> InstanceId {
        self.device
    }

    /// Whether the window acts on its live video itself.
    const fn on_video(&self) -> bool {
        self.video.is_some()
    }

    pub(super) fn screen(&self) -> RuntimeHostResult<Option<WindowScreen>> {
        match &self.video {
            Some(screen) => Ok(lock(screen, CONTROL)?.clone()),
            None => Ok(None),
        }
    }

    pub(super) fn set_screen(&self, now: Option<WindowScreen>) -> RuntimeHostResult<()> {
        if let Some(screen) = &self.video {
            *lock(screen, CONTROL)? = now;
        }
        Ok(())
    }

    /// The first use of the device is over.
    pub(super) fn confirm_target(&self) {
        self.target_confirmed.store(true, Ordering::Release);
    }

    pub(super) fn set_view_expiry(&self, expires_at_unix_ms: u64) {
        self.view_expiry
            .store(expires_at_unix_ms, Ordering::Release);
    }

    pub(super) fn view_expiry(&self) -> u64 {
        self.view_expiry.load(Ordering::Acquire)
    }

    pub(super) fn cable(&self) -> Option<u32> {
        self.cable.get().copied()
    }

    /// Only the first look sets it: one operation at a time uses a control.
    pub(super) fn pin_cable(&self, number: u32) {
        self.cable.get_or_init(|| number);
    }

    pub(super) fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    pub(super) fn revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    /// There is only one outstanding operation on a control connection. Seeing
    /// another byte cannot prove that EOF is not queued behind it. Never consume it.
    fn peer_eof(&self) -> io::Result<bool> {
        let peer = self
            .peer
            .try_lock()
            .map_err(|_| io::Error::other("control peer busy"))?;
        let socket = match &*peer {
            InputPeer::Socket(peer) => peer.upgrade(),
            InputPeer::Missing => None,
            #[cfg(test)]
            InputPeer::Direct => return Ok(false),
        }
        .ok_or(io::ErrorKind::NotConnected)?;
        match socket.peek(&mut [0; 1]) {
            Ok(0) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(false),
            Ok(_) => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected pending control frame",
            )),
            Err(error) => Err(error),
        }
    }

    /// A final check before the first contact, never on a move or the lift.
    pub(super) fn check_peer(&self) -> io::Result<()> {
        let failure = match self.peer_eof() {
            Ok(false) => return Ok(()),
            Ok(true) => io::ErrorKind::UnexpectedEof.into(),
            Err(error) => error,
        };
        self.revoke();
        Err(failure)
    }

    fn enter(&self) -> Result<Invocation<'_>, RequestFailure> {
        self.in_use
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| busy())?;
        Ok(Invocation(self))
    }

    /// Called under the scheduler lock. Do not wait behind someone else's control,
    /// reconnect, recovery, or resource close. The existing run may finish normally.
    pub(super) fn check_admission(
        &self,
        scheduler: &SeedScheduler,
        now: u64,
    ) -> Result<(), RequestFailure> {
        if self.revoked() {
            return Err(invalid());
        }
        if scheduler
            .active_lease(self.instance)
            .is_some_and(|lease| !is_run(lease.kind()))
            || scheduler
                .queued_on(self.instance)
                .map_err(|error| RuntimeHostError::scheduler(CONTROL, &error))?
                .iter()
                .any(|entry| entry.deadline_monotonic_ms() > now && !is_run(entry.kind()))
        {
            return Err(busy());
        }
        Ok(())
    }

    /// `queued`, this window's entry, kept in the queue as long as the run that holds the device
    /// can keep it: to the end of its lease and the time a run has to end after its deadline
    /// (`run_end_grace_ms`), when the sweep takes the device from it at the latest. A run renews
    /// its lease as it switches applications and as it ends, and one queued before may follow it,
    /// so every look at the claim asks again. The entry's own wait is the least, and nothing but
    /// a run moves its deadline. Called under the device's queue-order lock.
    pub(super) fn follow_run(
        &self,
        scheduler: &mut SeedScheduler,
        queued: QueuedLease,
        now: u64,
        run_end_grace_ms: u64,
    ) -> RuntimeHostResult<QueuedLease> {
        let Some(until) = scheduler
            .active_lease(self.instance)
            .filter(|lease| is_run(lease.kind()))
            .map(|lease| {
                lease
                    .token()
                    .expires_at_monotonic_ms()
                    .saturating_add(run_end_grace_ms)
            })
            .filter(|until| *until > queued.deadline_monotonic_ms())
        else {
            return Ok(queued);
        };
        scheduler
            .extend_queued(queued.request_id(), self.connection, until, now)
            .map_err(|error| RuntimeHostError::scheduler(CONTROL, &error))
    }

    fn owns(&self, lease: &ActiveLease) -> bool {
        lease.connection_id() == self.connection
            && lease.kind() == ClaimKind::ClientLease
            && lease.token().instance_id() == self.instance
            && lease.token().holder_id() == self.holder
    }

    fn claim(&self, host: &HostShared) -> RuntimeHostResult<Claim> {
        let run_end_grace_ms = host.run_end_grace_ms()?;
        // A pump commits the scheduler change before the ledger answers. The
        // device's order lock covers both, including transfer to a waiting claim.
        let order = host
            .queue_order_lock(self.instance)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order, HostLocation::LockInstanceQueueOrder)?;
        let mut scheduler = lock(&host.scheduler, CONTROL)?;
        let now = host.monotonic_ms()?;
        if let Some(lease) = scheduler
            .active_lease(self.instance)
            .filter(|lease| self.owns(lease))
        {
            let token = lease.token();
            let deadline = token.expires_at_monotonic_ms();
            self.deadline.store(deadline, Ordering::Release);
            return Ok(if now >= deadline {
                Claim::Ended(LiveViewCode::ControlExpired)
            } else if lease.preempt_requested() || token.owner_epoch() != host.owner_epoch {
                Claim::Ended(LiveViewCode::ControlLost)
            } else {
                Claim::Granted(token.clone())
            });
        }
        let deadline = self.deadline.load(Ordering::Acquire);
        if now >= deadline {
            return Ok(Claim::Ended(LiveViewCode::ControlExpired));
        }
        let waiting = if self.held.load(Ordering::Acquire) {
            None
        } else {
            scheduler
                .queued_on(self.instance)
                .map_err(|error| RuntimeHostError::scheduler(CONTROL, &error))?
                .into_iter()
                .find(|entry| {
                    entry.request_id() == self.queue_id
                        && entry.connection_id() == self.connection
                        && entry.instance_id() == self.instance
                        && entry.holder_id() == self.holder
                        && entry.deadline_monotonic_ms() == deadline
                })
        };
        let Some(entry) = waiting else {
            return Ok(Claim::Ended(LiveViewCode::ControlLost));
        };
        let deadline = self
            .follow_run(&mut scheduler, entry, now, run_end_grace_ms)?
            .deadline_monotonic_ms();
        self.deadline.store(deadline, Ordering::Release);
        Ok(Claim::Waiting(deadline))
    }
}

impl HostShared {
    /// Commands and refusals use the ordinary request links; captures, inputs and
    /// scheduler transitions keep their own original records and terminal events.
    pub(super) fn live_view_control(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        connection: ConnectionId,
        alias: &str,
        view_id: u64,
        action: LiveViewControlAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        let instance = lock(&self.registered_instances, CONTROL)?
            .values()
            .find(|registered| registered.instance_alias == alias)
            .map(RegisteredInstance::instance_id);
        let links = self.append_scoped_client_command_intent(
            original,
            request,
            instance,
            EventAction::RuntimeAction,
            None,
        )?;
        let (links, outcome) = match action.control_id() {
            None => {
                let cause = self
                    .events
                    .issuer()
                    .mint_causation_id()
                    .map_err(|_| runtime_identifier_error())?;
                let on_video = matches!(action, LiveViewControlAction::TakeOverVideo {});
                let window = (alias, view_id, on_video);
                (
                    links.with_causation_id(cause),
                    self.take_window_control(request, connection, window, cause),
                )
            }
            Some(id) => {
                let found = lock(&self.live_controls, CONTROL)?
                    .values()
                    .find(|control| {
                        control.id == id
                            && control.view_id == view_id
                            && control.connection == connection
                            && control.alias == alias
                    })
                    .cloned();
                match found {
                    Some(control) => (
                        links.with_causation_id(control.cause),
                        self.use_window_control(request, &control, action),
                    ),
                    None => (links, Err(invalid())),
                }
            }
        };
        match outcome {
            Ok(mut success) => {
                // InputCommitted must keep its own input terminal. Only a control answer can
                // use command.validated; a missing input terminal fails receipt validation.
                if matches!(success.result, RuntimeResult::LiveViewControlled { .. })
                    && success.terminal.is_none()
                {
                    let event = self
                        .append_event(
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
                        )
                        .map_err(|failure| {
                            // A failed command record must not leave an accepted grant
                            // or a fresh basis usable. The owner performs the return
                            // after this request, or at disconnect on a failed reply.
                            let controls = match lock(&self.live_controls, CONTROL) {
                                Ok(controls) => controls,
                                Err(error) => return failure.replace_with_poison(error),
                            };
                            if let Some(owner) = controls.values().find(|entry| {
                                entry.connection == connection && entry.view_id == view_id
                            }) {
                                owner.revoke();
                            }
                            failure
                        })?;
                    success.terminal = Some(terminal(&event));
                }
                Ok(success)
            }
            Err(mut failure) if failure.terminal.is_none() && !failure.poison_runtime => {
                let event = self.append_event(
                    EventSeverity::Error,
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                    links.clone(),
                    CommandPayloadDraft::rejected_with_outcome(
                        EventAction::RuntimeAction,
                        DiagnosticCode::CommandRejected,
                        if failure.state == RuntimeReceiptState::Denied {
                            EffectDisposition::NotPerformed
                        } else {
                            EffectDisposition::Indeterminate
                        },
                        failure.error.outcome(),
                        AuditInput::new(),
                    ),
                )?;
                self.record_required_failure(&failure.error, &event, links)?;
                failure.terminal = Some(terminal(&event));
                Err(failure)
            }
            Err(failure) => Err(failure),
        }
    }

    fn control_request(
        &self,
        operation: RuntimeOperation,
        cause: IssuedCausationId,
    ) -> RuntimeHostResult<RuntimeRequest> {
        let issuer = self.events.issuer();
        RuntimeRequest::new(
            issuer
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?,
            issuer
                .mint_correlation_id()
                .map_err(|_| runtime_identifier_error())?,
            Some(cause),
            EventActor::Agent,
            EventSource::Adapter,
            self.runtime_clock_sample()?.unix_ms,
            operation,
        )
        .map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::SyntheticRequestInvalid,
                CONTROL,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
    }

    fn take_window_control(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        connection: ConnectionId,
        (alias, view_id, on_video): (&str, u64, bool),
        cause: IssuedCausationId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let (instance, expires) = self
            .control_window(connection, view_id, alias)?
            .ok_or_else(|| control_refusal(LiveViewCode::ControlUnavailable))?;
        let settings = self.window_control_settings(connection, view_id)?;
        self.require_physical_instance_id(instance)?;
        self.window_capabilities(alias, on_video)?;
        let device = self.device_key(instance);
        let holder = *self
            .events
            .issuer()
            .mint_holder_id()
            .map_err(|_| runtime_identifier_error())?
            .transport();
        let wait = lock(&self.scheduler, CONTROL)?
            .config()
            .maximum_queue_timeout_ms;
        let policy = LeaseQueuePolicy::new(LeasePriority::Normal, wait)
            .map_err(|_| policy_contract_error(CONTROL))?;
        let queued = self.control_request(
            RuntimeOperation::QueueLease {
                instance_alias: alias.to_owned(),
                holder_id: holder,
                policy,
            },
            cause,
        )?;
        let control = Arc::new(Control {
            id: request.request_id(),
            connection,
            view_id,
            instance,
            alias: alias.to_owned(),
            device,
            members: self.device_members(instance),
            queue_id: queued.request_id(),
            cause,
            holder,
            settings,
            revoked: AtomicBool::new(false),
            in_use: AtomicBool::new(false),
            view_expiry: AtomicU64::new(expires),
            deadline: AtomicU64::new(0),
            held: AtomicBool::new(false),
            gesture_at: AtomicU64::new(0),
            video: on_video.then(Mutex::default),
            target_confirmed: AtomicBool::new(false),
            cable: OnceLock::new(),
            peer: Mutex::default(),
            frame: Mutex::default(),
            ended: OnceLock::new(),
        });
        let _invocation = control.enter()?;
        {
            let mut controls = lock(&self.live_controls, CONTROL)?;
            if controls
                .get(&device)
                .is_some_and(|other| other.ended.get().is_none())
            {
                return Err(busy());
            }
            controls.insert(device, Arc::clone(&control));
        }
        let result = (|| {
            self.attach_control(connection, view_id, Arc::clone(&control))?;
            self.control_site(&control)?;
            let validated = queued
                .validate()
                .map_err(|_| policy_contract_error(CONTROL))?;
            let result = self
                .queue_lease(
                    (&queued, &validated),
                    alias,
                    holder,
                    policy,
                    connection,
                    Some(&control),
                )
                .map_err(private_failure)?;
            let deadline = match result.result {
                RuntimeResult::LeaseGranted { token } => token.expires_at_monotonic_ms(),
                RuntimeResult::LeaseQueued { status } => status.deadline_monotonic_ms(),
                _ => return Err(receipt_error().into()),
            };
            control.deadline.store(deadline, Ordering::Release);
            self.window_claim_answer(request, &control)
        })();
        match result {
            Ok(answer) => Ok(answer),
            Err(failure) => Err(self.fail_window_control(&control, failure)),
        }
    }
}

impl HostShared {
    /// A control can be attached before it queues, or still returning its old target after
    /// the lease ended. Neither interval is available for another registration of the device's
    /// applications (`HostShared::seal_registrations`).
    pub(super) fn pending_phone_control(&self, instance: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(&self.live_controls, CONTROL)?
            .get(&instance)
            .is_some_and(|control| {
                control.ended.get().is_none() || control.in_use.load(Ordering::Acquire)
            }))
    }

    /// Called in the link transition, before a later report can restore the
    /// device. Only the control registry's leaf lock and atomic revocation here:
    /// no registry resolution, view, scheduler, or device access.
    pub(super) fn revoke_live_control_member(&self, member: InstanceId) -> RuntimeHostResult<()> {
        for control in lock(&self.live_controls, CONTROL)?.values() {
            if control.members().contains(&member) {
                control.revoke();
            }
        }
        Ok(())
    }

    /// This checks the window's pin, not merely a mutable alias. A pre-existing
    /// released pause has no owner to transfer to this window: leave it untouched. So has the
    /// Runtime's own of a battle that runs out (`leaves_device_to_window`). Of a control on the video
    /// `live_view_control_unavailable` says that it is over, so it is from then on, even where a press
    /// met what was in the way for a moment only.
    fn control_site(&self, control: &Control) -> Result<(), RequestFailure> {
        if !self.control_site_available(control)? {
            if control.on_video() {
                control.revoke();
            }
            return Err(control_refusal(LiveViewCode::ControlUnavailable));
        }
        Ok(())
    }

    /// A blocked group is distinct from an invalid window. Keep that distinction until
    /// the connection has decided whether to remember an unattended return.
    fn control_site_available(&self, control: &Control) -> Result<bool, RequestFailure> {
        if control.revoked() || self.fatal.is_shutdown_requested() {
            return Err(invalid());
        }
        let Some((instance, _)) =
            self.control_window(control.connection, control.view_id, &control.alias)?
        else {
            return Ok(false);
        };
        if instance != control.instance || self.device_key(instance) != control.device {
            return Err(invalid());
        }
        let members = self.members_on_device(instance)?;
        if self.device_members(instance).as_slice() != control.members()
            || !members
                .iter()
                .map(|(id, _)| *id)
                .eq(control.members().iter().copied())
            || !members
                .iter()
                .any(|(id, alias)| *id == instance && alias == &control.alias)
        {
            return Err(invalid());
        }
        if lock(&self.expired_lease_closes, CONTROL)?
            .values()
            .any(|owed| members.iter().any(|(id, _)| owed.contains(id)))
        {
            return Ok(false);
        }
        {
            let pauses = lock(&self.scheduling_pause, CONTROL)?;
            for (_, alias) in &members {
                if pauses.player_holds(alias)
                    || pauses.awaits_client_reset(alias)
                    || !pauses.leaves_device_to_window(alias)
                {
                    return Ok(false);
                }
            }
        }
        // A control on the video takes no picture of the device: a capture that failed its check, as
        // another work's look can leave it under the control, says nothing of the touch. An
        // emulator's pair has one check for both, which counts for either kind.
        let pictures = !control.on_video();
        for (member, _) in members {
            if self.resource_fenced(member)?
                || self.instance_lent(member)?
                || !self.control_link_ready(member)?
                || self.device_state_hold(member)?.is_some()
                || self.resume_reconnect_deferred(member)?
                || !self.performance_released(member)?
                || self
                    .recovery_entry_unavailable(member, pictures, true)?
                    .is_some()
            {
                return Ok(false);
            }
        }
        if control.revoked() || self.runtime_clock_sample()?.unix_ms >= control.view_expiry() {
            return Err(invalid());
        }
        Ok(true)
    }

    // A policy worker may still be settling even though the lease already passed on.
    fn control_settled(&self, instance: InstanceId) -> RuntimeHostResult<bool> {
        let members = self.device_members(instance);
        if self.policy_run_of_members(&members)?.is_some() {
            return Ok(false);
        }
        Ok(!lock(&self.contained_runs, CONTROL)?
            .values()
            .any(|run| members.contains(&run.instance_id)))
    }

    fn window_capabilities(
        &self,
        alias: &str,
        on_video: bool,
    ) -> Result<LiveViewControlCapabilities, RequestFailure> {
        if on_video {
            self.live_video_capabilities(alias)
        } else {
            self.live_input_capabilities(alias)
        }
    }

    /// The window of `control`, which has the device, goes over to it. Pictures take the place of its
    /// video, whose own control leaves it as it is and needs the device's screen first. `false`: that
    /// could not be read just now, and the window comes back for it.
    fn ready_control_window(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
    ) -> Result<bool, RequestFailure> {
        if !control.on_video() {
            self.hold_control_window(control.connection, control.view_id, control.id)?;
            return Ok(true);
        }
        // A control that has the device reads the screen again on a press, and not on a poll.
        if !control.held.load(Ordering::Acquire) {
            self.require_business_capacity(request.event_links(
                Some(control.instance),
                Some(token.lease_id()),
                None,
            ))?;
            if self.read_window_screen(request, control, token)?.is_none() {
                return Ok(false);
            }
        }
        // Its frames are kept from here on, the one that stands in the window first.
        self.watch_control_window(control.connection, control.view_id, control.id)?;
        Ok(true)
    }

    fn window_claim_answer(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.control_site(control)?;
        let deadline = match control.claim(self)? {
            Claim::Ended(reason) => return Err(control_refusal(reason)),
            Claim::Waiting(deadline) => deadline,
            Claim::Granted(token) => {
                let deadline = token.expires_at_monotonic_ms();
                if self.control_settled(control.instance)? {
                    let capabilities =
                        self.window_capabilities(&control.alias, control.on_video())?;
                    if !self.ready_control_window(request, control, &token)? {
                        return self.waiting_answer(control, deadline);
                    }
                    self.check_live_control(control, &token)?;
                    if !control.held.load(Ordering::Acquire) {
                        // Here and not as the device is given back: a lease that ran out and a
                        // closed connection end it without this module, and a look may come first.
                        // None runs while the window has the device, so what the next one finds is
                        // the same.
                        self.forget_run_out_counts(control.instance)?;
                        control
                            .gesture_at
                            .store(self.monotonic_ms()?, Ordering::Release);
                        control.held.store(true, Ordering::Release);
                    }
                    return Ok(completed(LiveViewControlAnswer::Held {
                        view_id: control.view_id,
                        control_id: control.id,
                        expires_at_unix_ms: unix_ms_at(deadline, self.runtime_clock_sample()?),
                        capabilities,
                    }));
                }
                deadline
            }
        };
        self.waiting_answer(control, deadline)
    }

    fn waiting_answer(
        &self,
        control: &Control,
        deadline: u64,
    ) -> Result<OperationSuccess, RequestFailure> {
        Ok(completed(LiveViewControlAnswer::Waiting {
            view_id: control.view_id,
            control_id: control.id,
            expires_at_unix_ms: unix_ms_at(deadline, self.runtime_clock_sample()?),
        }))
    }

    /// Also called from the capture and input paths under their admission guard.
    /// Never take that guard here, or a control lock across any other lock.
    pub(super) fn check_live_control(
        &self,
        control: &Control,
        token: &LeaseToken,
    ) -> Result<(), RequestFailure> {
        self.control_site(control)?;
        if !self.control_settled(control.instance)? {
            return Err(busy());
        }
        match control.claim(self)? {
            Claim::Granted(current) if current == *token && !control.revoked() => Ok(()),
            Claim::Ended(reason) => Err(control_refusal(reason)),
            _ => Err(control_refusal(LiveViewCode::ControlLost)),
        }
    }

    fn use_window_control(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Arc<Control>,
        action: LiveViewControlAction,
    ) -> Result<OperationSuccess, RequestFailure> {
        let _invocation = control.enter()?;
        if let Some(reason) = control.ended.get() {
            return Err(control_refusal(*reason));
        }
        if matches!(action, LiveViewControlAction::Release { .. }) {
            let revoked = control.revoked.swap(true, Ordering::AcqRel);
            let claim = control.claim(self)?;
            self.return_window_control(control, None)?;
            if revoked {
                return Err(invalid());
            }
            if let Claim::Ended(reason) = claim {
                return Err(control_refusal(reason));
            }
            return Ok(completed(LiveViewControlAnswer::Released {
                view_id: control.view_id,
                control_id: control.id,
            }));
        }
        if matches!(action, LiveViewControlAction::Poll { .. }) {
            return self
                .window_claim_answer(request, control)
                .map_err(|failure| self.fail_window_control(control, failure));
        }
        // An action of the other kind of control is none of this one, and changes nothing of it.
        if control.on_video()
            != matches!(
                action,
                LiveViewControlAction::Press { .. } | LiveViewControlAction::Presence { .. }
            )
        {
            return Err(invalid());
        }
        // Even a failed refresh, stale input or out-of-bounds gesture consumes
        // the former basis. No input can fall back to it.
        let prior = lock(&control.frame, CONTROL)?.take();
        let mut token = match control.claim(self)? {
            Claim::Granted(token) if control.held.load(Ordering::Acquire) => token,
            Claim::Waiting(_) | Claim::Granted(_) => {
                self.control_site(control)
                    .map_err(|failure| self.fail_window_control(control, failure))?;
                return Err(busy());
            }
            Claim::Ended(reason) => {
                return Err(self.fail_window_control(control, control_refusal(reason)));
            }
        };
        self.check_live_control(control, &token)
            .map_err(|failure| self.fail_window_control(control, failure))?;
        let result = match action {
            LiveViewControlAction::Refresh { .. } => {
                // A console may refresh on a timer with nobody at the window, which the Runtime
                // cannot tell from a person; a gesture is one. After this time a refresh still gives
                // its picture while the grant lasts.
                let alone_ms = self
                    .monotonic_ms()?
                    .saturating_sub(control.gesture_at.load(Ordering::Acquire));
                if alone_ms < control.settings.refreshes_alone_ms {
                    token = self.renew_window_lease(control, token)?;
                }
                self.refresh_window_control(request, control, &token)
            }
            LiveViewControlAction::Input {
                frame_id,
                frame_seq,
                geometry_seq,
                gesture,
                ..
            } => {
                // A gesture on a picture no longer usable is refused before the renewal: what
                // cannot act on the device does not keep it.
                let now = self.runtime_clock_sample()?;
                let frame = prior
                    .filter(|frame| {
                        frame.frame_id == frame_id
                            && frame.frame_seq == frame_seq
                            && frame.geometry_seq == geometry_seq
                            && frame.fresh(now)
                    })
                    .ok_or_else(stale)?;
                control
                    .gesture_at
                    .store(now.monotonic_ms, Ordering::Release);
                token = self.renew_window_lease(control, token)?;
                self.send_control_input(
                    request,
                    &token,
                    control.connection,
                    frame,
                    gesture,
                    control,
                )
            }
            LiveViewControlAction::Press {
                frame_seq,
                geometry_seq,
                gesture,
                ..
            } => {
                let numbers = (frame_seq, geometry_seq);
                match self.aim_window_press(request, control, &token, numbers, gesture) {
                    Ok(aimed) => {
                        control
                            .gesture_at
                            .store(self.monotonic_ms()?, Ordering::Release);
                        token = self.renew_window_lease(control, token)?;
                        self.send_window_press(request, control, &token, aimed)
                    }
                    Err(refused) => Err(refused),
                }
            }
            LiveViewControlAction::Presence { .. } => {
                // Somebody is at the window and does not press. That keeps the device for a time of
                // its own, counted from the last press, and no longer.
                let until = token.expires_at_monotonic_ms();
                let alone_ms = self
                    .monotonic_ms()?
                    .saturating_sub(control.gesture_at.load(Ordering::Acquire));
                if alone_ms < control.settings.presence_alone_ms {
                    token = self.renew_window_lease(control, token)?;
                }
                let deadline = token.expires_at_monotonic_ms();
                Ok(completed(LiveViewControlAnswer::Present {
                    view_id: control.view_id,
                    control_id: control.id,
                    expires_at_unix_ms: unix_ms_at(deadline, self.runtime_clock_sample()?),
                    renewed: deadline != until,
                }))
            }
            _ => return Err(invalid()),
        };
        match result {
            // Preserve a committed input's exact terminal even if the lease has
            // since been handed on. The owner retires a revoked key out of band.
            Ok(success) => Ok(success),
            // A denied operation consumed the frame but sent nothing. Keep control only
            // while the same grant and window are still eligible for a fresh capture.
            Err(failure)
                if failure.state == RuntimeReceiptState::Denied
                    && !failure.poison_runtime
                    && !control.revoked() =>
            {
                match self.check_live_control(control, &token) {
                    Ok(()) => Err(failure),
                    Err(lost) => {
                        let failure = failure.with_cleanup_failure(*lost.error);
                        Err(self.fail_window_control(control, failure))
                    }
                }
            }
            Err(failure) => Err(self.fail_window_control(control, failure)),
        }
    }

    /// A person's refresh, within `refreshes_alone_ms`, presence, within `presence_alone_ms`, or
    /// gesture keeps the grant: the same lease,
    /// renewed to the window's hold time from now once less than half of it is left, so that one
    /// act after another writes no record each. The renewal replaces the token, so it comes before the
    /// operation uses one; the control has no other step under way then ([`Control::enter`]). Only
    /// the lease this window holds can be renewed. Where the scheduler refuses, the grant has just
    /// ended: nothing was captured or sent, and the control is given back with its end as the answer.
    fn renew_window_lease(
        &self,
        control: &Arc<Control>,
        token: LeaseToken,
    ) -> Result<LeaseToken, RequestFailure> {
        let hold_ms = control.settings.hold_ms;
        let left_ms = token
            .expires_at_monotonic_ms()
            .saturating_sub(self.monotonic_ms()?);
        if left_ms >= hold_ms / 2 {
            return Ok(token);
        }
        let renewal = self.control_request(
            RuntimeOperation::RenewLease {
                token: token.clone(),
            },
            control.cause,
        )?;
        let validated = renewal
            .validate()
            .map_err(|_| policy_contract_error(CONTROL))?;
        let refused = match self.renew_held_lease(&validated, &token, control.connection, hold_ms) {
            Ok(renewed) => return Ok(renewed),
            Err(failure) if failure.poison_runtime => return Err(private_failure(failure)),
            Err(failure) => failure,
        };
        let reason = match control.claim(self)? {
            Claim::Ended(reason) => reason,
            Claim::Waiting(_) | Claim::Granted(_) => LiveViewCode::ControlLost,
        };
        let ended = RequestFailure::request(
            RuntimeHostError::request(reason, CONTROL, RuntimeErrorCode::InvalidRequest)
                .with_caused_by(refused.error.outcome()),
            RuntimeReceiptState::Denied,
            None,
        );
        Err(self.fail_window_control(control, ended))
    }

    /// Called after acquiring admission, before the capture opens any backend.
    /// A phone kept unprepared solely by a member's permanent pause must start
    /// this window's use afresh. Neither another member's session nor the
    /// scheduler's preparation state is touched. A failed close aborts the refresh.
    pub(super) fn prepare_live_control_capture(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Control,
        token: &LeaseToken,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<(), RequestFailure> {
        use super::device_link::ControlReadiness;

        if control.target_confirmed.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut needs_fresh_session = false;
        for &member in control.members() {
            match self.control_readiness(member)? {
                ControlReadiness::Prepared => {}
                ControlReadiness::PausedOnly => needs_fresh_session = true,
                ControlReadiness::Blocked => {
                    return Err(control_refusal(LiveViewCode::ControlUnavailable));
                }
            }
        }
        if needs_fresh_session {
            self.check_live_control(control, token)?;
            let links = request.event_links(Some(control.instance), Some(token.lease_id()), None);
            if let Err(failure) =
                self.close_for_live_capture(token, control.connection, &links, admission)
            {
                control.revoke();
                return Err(failure);
            }
            self.check_live_control(control, token)?;
        }
        Ok(())
    }

    fn refresh_window_control(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        control: &Arc<Control>,
        token: &LeaseToken,
    ) -> Result<OperationSuccess, RequestFailure> {
        // A discovery number and port can be reused while the window waits in
        // the queue. Check on the grant's first actual access, outside all locks
        // (in particular before the capture takes the admission guard). The
        // caller checked the pin and key; check them again after the live read.
        if !control.target_confirmed.load(Ordering::Acquire) {
            let confirmed = self.confirm_window_target(control.instance, &control.alias)?;
            self.check_live_control(control, token)?;
            if !confirmed {
                control.revoke();
                return Err(control_refusal(LiveViewCode::ControlUnavailable));
            }
        }
        self.confirm_window_phone(request, control, token)?;
        let frame = self.capture_control_frame(request, token, control.connection, control)?;
        self.check_live_control(control, token)?;
        if self.runtime_clock_sample()?.unix_ms >= frame.expires_at_unix_ms {
            return Err(stale());
        }
        let answer = LiveViewControlAnswer::Refreshed {
            view_id: control.view_id,
            control_id: control.id,
            frame_id: frame.frame_id,
            frame_seq: frame.frame_seq,
            geometry_seq: frame.geometry_seq,
            expires_at_unix_ms: frame.expires_at_unix_ms,
        };
        *lock(&control.frame, CONTROL)? = Some(frame);
        control.target_confirmed.store(true, Ordering::Release);
        Ok(completed(answer))
    }
}

impl HostShared {
    fn fail_window_control(
        &self,
        control: &Arc<Control>,
        failure: RequestFailure,
    ) -> RequestFailure {
        match self.return_window_control(control, None) {
            Ok(()) => failure,
            Err(cleanup) if cleanup.poison_runtime => failure.replace_with_poison(*cleanup.error),
            Err(cleanup) => failure.with_cleanup_failure(*cleanup.error),
        }
    }

    /// Drop write permission first. Never hold a view, scheduler or queue-order lock
    /// while releasing: an ordinary release may close a session or hand on the device.
    fn return_window_control(
        &self,
        control: &Arc<Control>,
        remember: Option<LiveViewCode>,
    ) -> Result<(), RequestFailure> {
        control.revoke();
        let prior = lock(&control.frame, CONTROL)?.take();
        drop(prior);
        let released = self.release_window_claim(control);
        self.detach_control(control.connection, control.view_id, control.id);
        if control.on_video() {
            // No press is under way any more: this is the only step of the control.
            self.end_press_pictures(control.device)?;
        }
        let mut controls = lock(&self.live_controls, CONTROL)?;
        if let Some(reason) = remember.filter(|_| released.is_ok()) {
            control.ended.set(reason).map_err(|_| invalid())?;
        } else if controls
            .get(&control.device)
            .is_some_and(|entry| Arc::ptr_eq(entry, control))
        {
            controls.remove(&control.device);
        }
        released
    }

    fn release_window_claim(&self, control: &Control) -> Result<(), RequestFailure> {
        if self.fatal.is_shutdown_requested() {
            // The disconnect cleanup uses HostShutdown, which cancels rather
            // than handing a key to work that cannot start during shutdown.
            return Ok(());
        }
        self.cancel_window_wait(control.instance, control.queue_id, control.connection)?;
        let Some(lease) = lock(&self.scheduler, CONTROL)?
            .active_lease(control.instance)
            .filter(|lease| control.owns(lease))
        else {
            return Ok(());
        };
        if lease.destructive_step_active() {
            return Err(control_refusal(LiveViewCode::ControlUnavailable));
        }
        let token = lease.token();
        if token.expires_at_monotonic_ms() <= self.monotonic_ms()? {
            // Exactly the expiry path, including an owed close. An in-flight
            // expiry that already owns the guard is the sweep's to finish.
            if !self.cleanup_expired_token(token, control.connection, true)?
                && lock(&self.scheduler, CONTROL)?
                    .active_lease(control.instance)
                    .is_some_and(|current| control.owns(&current))
            {
                return Err(control_refusal(LiveViewCode::ControlExpired));
            }
            return Ok(());
        }
        let release = self.control_request(
            RuntimeOperation::ReleaseLease {
                token: token.clone(),
            },
            control.cause,
        )?;
        let validated = release
            .validate()
            .map_err(|_| policy_contract_error(CONTROL))?;
        self.release_lease(
            &validated,
            release.request_id(),
            token,
            control.connection,
            None,
        )
        .map_err(private_failure)?;
        Ok(())
    }

    /// Explicit close, on the connection that opened the window. A close that raced
    /// an end may have found the view gone; the claim still belongs to that connection.
    pub(super) fn return_closed_window(
        &self,
        connection: ConnectionId,
        view_id: u64,
    ) -> Result<(), RequestFailure> {
        let found = lock(&self.live_controls, CONTROL)?
            .values()
            .find(|control| control.connection == connection && control.view_id == view_id)
            .cloned();
        if let Some(control) = found {
            let _invocation = control.enter()?;
            if control.ended.get().is_none() {
                self.return_window_control(&control, None)?;
            } else {
                lock(&self.live_controls, CONTROL)?
                    .retain(|_, other| !Arc::ptr_eq(other, &control));
            }
        }
        Ok(())
    }

    /// The connection's normal end already cleans all its queue entries, then all
    /// its tokens, including any grant that won the race. Never release those twice.
    /// What its presses still have to be pictured of is taken now.
    pub(super) fn forget_live_controls(&self, connection: ConnectionId) -> RuntimeHostResult<()> {
        let mut pressed = Vec::new();
        lock(&self.live_controls, CONTROL)?.retain(|_, control| {
            if control.connection == connection {
                control.revoke();
                if control.on_video() {
                    pressed.push(control.device);
                }
                false
            } else {
                true
            }
        });
        for device in pressed {
            self.end_press_pictures(device)?;
        }
        Ok(())
    }
}

/// The existing socket loop is also the owner of unattended returns. No extra
/// thread, queue waiter, or lock in its idle poll. Ordinary connections keep
/// an empty list and never query the scheduler on this account.
pub(super) struct ControlWatch {
    active: Vec<Arc<Control>>,
    checked: Instant,
}

impl ControlWatch {
    pub(super) fn new() -> Self {
        Self {
            active: Vec::new(),
            checked: Instant::now(),
        }
    }

    /// The connection loop has finished reading the request. It does not touch
    /// this socket again until dispatch returns. A clone shares its socket mode;
    /// restore that mode before the receipt, even when dispatch failed. Unwind
    /// ends the connection and drops the only strong reference to the clone.
    pub(super) fn dispatch(
        &self,
        request: &RuntimeRequest,
        connection: ConnectionId,
        stream: &TcpStream,
        submit: impl FnOnce() -> RuntimeHostResult<RuntimeReceipt>,
    ) -> RuntimeHostResult<RuntimeReceipt> {
        let RuntimeOperation::LiveViewControl {
            instance_alias,
            view_id,
            action:
                LiveViewControlAction::Input { control_id, .. }
                | LiveViewControlAction::Press { control_id, .. },
        } = request.operation()
        else {
            return submit();
        };
        let Some(control) = self.active.iter().find(|control| {
            control.connection == connection
                && control.view_id == *view_id
                && control.id == *control_id
                && &control.alias == instance_alias
        }) else {
            // The handler writes its normal rejection of an unknown window or grant.
            return submit();
        };
        let socket_error = |error: io::Error| {
            control.revoke();
            RuntimeHostError::request(
                HostCode::RuntimeSocketModeFailed,
                HostLocation::RuntimeLocalIpc,
                RuntimeErrorCode::ProtocolInvalid,
            )
            .with_native_detail(error.to_string())
        };
        let socket = Arc::new(stream.try_clone().map_err(socket_error)?);
        socket.set_nonblocking(true).map_err(socket_error)?;
        *lock(&control.peer, CONTROL)? = InputPeer::Socket(Arc::downgrade(&socket));
        let receipt = submit();
        // Clearing the weak reference also joins any nonblocking peek in progress.
        *lock(&control.peer, CONTROL)? = InputPeer::Missing;
        match (receipt, socket.set_nonblocking(false).map_err(socket_error)) {
            (result, Ok(())) => result,
            (Ok(_), Err(error)) => Err(error),
            (Err(first), Err(error)) => Err(first.with_related_failure("cleanup", &error)),
        }
    }

    pub(super) fn track(
        &mut self,
        host: &HostShared,
        connection: ConnectionId,
    ) -> RuntimeHostResult<()> {
        self.active = lock(&host.live_controls, CONTROL)?
            .values()
            .filter(|control| control.connection == connection && control.ended.get().is_none())
            .cloned()
            .collect();
        Ok(())
    }

    pub(super) fn due(&self) -> bool {
        !self.active.is_empty()
            && (self.active.iter().any(|control| control.revoked())
                || self.checked.elapsed() >= Duration::from_millis(250))
    }

    pub(super) fn check(
        &mut self,
        host: &HostShared,
        connection: ConnectionId,
    ) -> RuntimeHostResult<()> {
        let _work = host.work_guard()?;
        for control in &self.active {
            let reason = if control.revoked() {
                None
            } else {
                match control.claim(host)? {
                    Claim::Ended(reason) => Some(reason),
                    _ => match host.control_site_available(control) {
                        Ok(true) => continue,
                        Ok(false) => Some(LiveViewCode::ControlUnavailable),
                        Err(failure)
                            if failure.state == RuntimeReceiptState::Denied
                                && !failure.poison_runtime =>
                        {
                            None
                        }
                        Err(failure) => return Err(*failure.error),
                    },
                }
            };
            let _invocation = control.enter().map_err(|failure| *failure.error)?;
            host.return_window_control(control, reason)
                .map_err(|failure| *failure.error)?;
        }
        self.checked = Instant::now();
        self.track(host, connection)
    }
}

#[cfg(test)]
impl HostShared {
    /// Only the in-process request fixture has no TCP peer. The TCP fixtures go
    /// through the real socket loop, and a missing binding there still refuses.
    pub(super) fn direct_control_for_test(
        &self,
        connection: ConnectionId,
        id: RequestId,
    ) -> RuntimeHostResult<()> {
        let found = lock(&self.live_controls, CONTROL)?
            .values()
            .find(|control| control.connection == connection && control.id == id)
            .cloned();
        if let Some(control) = found {
            *lock(&control.peer, CONTROL)? = InputPeer::Direct;
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
impl RuntimeHost {
    /// Observe receipt of the peer's FIN while the existing input-open fixture
    /// is held. This read never consumes a byte or revokes the window.
    pub(crate) fn control_peer_eof_for_test(&self, view_id: u64) -> RuntimeHostResult<bool> {
        let shared = self.shared_ref(CONTROL)?;
        let found = lock(&shared.live_controls, CONTROL)?
            .values()
            .find(|control| control.view_id == view_id)
            .cloned()
            .ok_or_else(|| protocol_error(CONTROL))?;
        found
            .peer_eof()
            .map_err(|error| protocol_error(CONTROL).with_native_detail(error.to_string()))
    }
}
