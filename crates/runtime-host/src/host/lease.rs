// SPDX-License-Identifier: AGPL-3.0-only

use super::host_claims::{HostClaimWork, HostKey};
use super::recovery_ladder::{LadderTrigger, PendingRecoveryLadder};
use super::resource_close::LeaseDeviceEnd;
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::codes::{ContractLocation, RuntimeErrorCode, SharedCode};
use actingcommand_contract::outcome::Location;
use actingcommand_scheduler::{ClaimClass, MemberGates, QueuedCandidate};

#[cfg(test)]
#[derive(Clone)]
pub(super) struct LeaseExpiryTestCheckpoint {
    token: LeaseToken,
    terminal: TerminalEvent,
}

#[cfg(test)]
pub(super) fn lease_token_identity_match_count(left: &LeaseToken, right: &LeaseToken) -> usize {
    [
        left.owner_epoch() == right.owner_epoch(),
        left.lease_id() == right.lease_id(),
        left.instance_id() == right.instance_id(),
        left.holder_id() == right.holder_id(),
        left.expires_at_monotonic_ms() == right.expires_at_monotonic_ms(),
    ]
    .into_iter()
    .filter(|matches| *matches)
    .count()
}

#[derive(Clone, Copy)]
pub(super) struct RuntimeLeaseAcquisition<'request, 'payload> {
    pub(super) request: &'request ValidatedRuntimeRequest<'payload>,
    pub(super) request_id: RequestId,
    pub(super) instance_alias: &'request str,
    /// Since 0.12.205: the registration a client's request named its instance by as it began, when it
    /// did something else (read a package) before it asks for the lease. `None`: it names the
    /// instance only as it asks, or the Runtime asks on its own, for the device the instance has now
    /// (`HostShared::check_registration`).
    pub(super) named: Option<&'request RegisteredInstance>,
    pub(super) holder_id: actingcommand_contract::HolderId,
    pub(super) connection_id: ConnectionId,
    pub(super) run_links: Option<RuntimeRunLinks>,
    pub(super) lease_ttl_ms: Option<u64>,
    /// Workflow #369 Q-2: who holds the lease once granted.
    pub(super) kind: ClaimKind,
}

#[derive(Clone)]
pub(super) struct QueuedRequestContext {
    request: RuntimeRequest,
    instance: RegisteredInstance,
    connection_id: ConnectionId,
    // Workflow #369 Q-6: where a Runtime-internal claim learns its grant; a client polls.
    grant: Option<Arc<ClaimGrantSlot>>,
}

#[derive(Clone, Copy)]
struct QueueTerminalRecord {
    connection_id: ConnectionId,
    terminal: TerminalEvent,
    outcome: QueueTerminalOutcome,
}

#[derive(Clone, Copy)]
enum QueueTerminalOutcome {
    /// `timeout_ms` is the queued request's wait cap (Workflow #378 A4: the refusal
    /// `lease_queue_expired` names it).
    Expired {
        timeout_ms: Option<u64>,
    },
    Cancelled {
        instance_id: InstanceId,
    },
}

/// The wait cap of a client's queued lease request (its `QueueLease` policy's `timeout_ms`);
/// a Runtime-internal claim waits in the queue without one.
fn queued_wait_cap_ms(context: &QueuedRequestContext) -> Option<u64> {
    match context.request.operation() {
        RuntimeOperation::QueueLease { policy, .. } => Some(policy.timeout_ms()),
        _ => None,
    }
}

/// A queue wait refused at its cap (Workflow #378 A4): `lease_queue_expired` names the cap as
/// `timeout_ms` (optional in its catalog entry since A3; a Runtime-internal claim has none).
fn naming_queue_cap(error: RuntimeHostError, timeout_ms: Option<u64>) -> RuntimeHostError {
    match timeout_ms {
        Some(timeout_ms) => error.with_outcome_values(|outcome| outcome.timeout_ms(timeout_ms)),
        None => error,
    }
}

/// Bounded process-local replay cache; durable terminal history remains in the ledger.
#[derive(Default)]
pub(super) struct QueueTerminalStore {
    entries: BTreeMap<RequestId, QueueTerminalRecord>,
    order: VecDeque<RequestId>,
}

impl QueueTerminalStore {
    fn insert(&mut self, request_id: RequestId, record: QueueTerminalRecord) {
        if self.entries.insert(request_id, record).is_none() {
            self.order.push_back(request_id);
        }
        while self.order.len() > MAX_REQUEST_CACHE_ENTRIES {
            if let Some(expired) = self.order.pop_front() {
                self.entries.remove(&expired);
            }
        }
    }
}

/// Workflow #369 Q-6: where a Runtime-internal claim learns its grant. The pump or the transfer
/// that grants the claim sets the token; that never fails, so a claimant cancels its own entry
/// before it stops waiting (W-3).
#[derive(Default)]
pub(super) struct ClaimGrantSlot {
    granted: Mutex<Option<LeaseToken>>,
    ready: Condvar,
}

impl ClaimGrantSlot {
    fn grant(&self, token: LeaseToken) -> RuntimeHostResult<()> {
        *lock(&self.granted, HostLocation::RecordClaimGrant)? = Some(token);
        self.ready.notify_all();
        Ok(())
    }

    /// The granted token, waiting at most `timeout` for it.
    pub(super) fn wait(&self, timeout: Duration) -> RuntimeHostResult<Option<LeaseToken>> {
        let granted = lock(&self.granted, HostLocation::WaitClaimGrant)?;
        let (granted, _) = self
            .ready
            .wait_timeout_while(granted, timeout, |granted| granted.is_none())
            .map_err(|_| lock_poison_error(HostLocation::WaitClaimGrant))?;
        Ok(granted.clone())
    }
}

/// Workflow #369 Q-6: an instance's admission guard that pumps the instance's queue when it is
/// dropped, so a claim queued while the guard was held is granted as soon as it can be. It
/// dereferences to the plain guard that the `_while_guarded` paths take.
pub(super) struct AdmissionGuard<'a> {
    guard: Option<MutexGuard<'a, ()>>,
    host: &'a HostShared,
    instance_id: InstanceId,
}

impl<'a> std::ops::Deref for AdmissionGuard<'a> {
    type Target = MutexGuard<'a, ()>;

    fn deref(&self) -> &Self::Target {
        match &self.guard {
            Some(guard) => guard,
            None => unreachable!("only the drop takes the admission guard"),
        }
    }
}

impl Drop for AdmissionGuard<'_> {
    fn drop(&mut self) {
        drop(self.guard.take());
        if thread::panicking() {
            return;
        }
        if let Err(error) = self.host.pump(self.instance_id) {
            self.host.mark_pump_failure(error);
        }
    }
}

/// Workflow #369 Q-2, Q-6: a Runtime-internal claim on one instance. `request` is the claim's
/// own synthetic request; its links carry the claim's waiting records (W-5).
pub(super) struct HostClaim<'a> {
    pub(super) request: &'a RuntimeRequest,
    pub(super) instance_alias: &'a str,
    pub(super) holder_id: actingcommand_contract::HolderId,
    pub(super) connection_id: ConnectionId,
    pub(super) kind: ClaimKind,
    pub(super) priority: actingcommand_contract::LeasePriority,
    pub(super) lease_ttl_ms: u64,
}

pub(super) enum HostClaimAdmission {
    Granted(LeaseToken),
    Queued {
        status: QueuedLease,
        grant: Arc<ClaimGrantSlot>,
    },
}

impl HostShared {
    /// A client `QueueLease` (Workflow #369 Q-6): the request is visible (scheduler entry,
    /// `lease.requested` + `scheduler.queued`, context) before it can be granted, and it never
    /// blocks on the admission guard before that. A free instance grants at once only when the
    /// guard is free (`try_lock`); on contention the request queues and the guard's holder pumps
    /// it when it lets the guard go.
    pub(super) fn queue_lease(
        &self,
        (original, request): (&RuntimeRequest, &ValidatedRuntimeRequest<'_>),
        instance_alias: &str,
        holder_id: actingcommand_contract::HolderId,
        policy: LeaseQueuePolicy,
        connection_id: ConnectionId,
        window: Option<&live_control::Control>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let initial = self.resolve_instance(instance_alias)?;
        #[cfg(test)]
        self.run_membership_hook_for_test(super::device_membership::MembershipPoint::LeaseAsked)?;
        let instance_id = initial.instance_id();
        let instance_guard = self.instance_guard(instance_id)?;
        let admission = self.try_lock_admission(&instance_guard, instance_id)?;
        let resolved = self.resolve_instance(instance_alias)?;
        if let Some(control) = window
            && (resolved.instance_id() != control.instance_id()
                || instance_id != control.instance_id())
        {
            return Err(live_control::control_refusal(
                crate::codes::LiveViewCode::ControlInvalid,
            ));
        }
        if resolved.instance_id() != instance_id {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeInstanceIdentityMismatch,
                    ContractLocation::QueueLease,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if let Some(admission) = &admission {
            self.expire_instance_if_due(resolved.instance_id(), Some(&**admission))?;
        }
        self.require_bound_endpoint(
            &resolved,
            self.events
                .request_links(request, Some(resolved.instance_id()), None, None),
            EventAction::LeaseAcquire,
        )?;
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(instance_id)?;
        let gate = |member: InstanceId| gates.gate_of(member);
        // Read before any lock of the queue: how long a window waits behind a run.
        let run_end_grace_ms = match window {
            Some(_) => self.run_end_grace_ms()?,
            None => 0,
        };
        let asked = QueueLeaseRequest::new(
            original.request_id(),
            resolved.instance_id(),
            holder_id,
            connection_id,
            policy.priority(),
            policy.timeout_ms(),
        );
        // A window's grant lasts what its own settings say, every other one the configured time.
        let asked = match window {
            Some(control) => asked.with_lease_ttl_ms(control.settings().hold_ms),
            None => asked,
        };
        let order_lock = self.queue_order_lock(instance_id)?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        self.check_registration(request, None, &initial)?;
        let outcome = {
            let mut scheduler = lock(&self.scheduler, ContractLocation::QueueLease)?;
            let now = self.monotonic_ms()?;
            // No other operator can take the device between this check and the window's
            // normal-priority entry. A window never preempts a run.
            if let Some(control) = window {
                control.check_admission(&scheduler, now)?;
            }
            scheduler.request_queued_gated(asked, gate, admission.is_some(), now)
        };
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                self.append_lease_requested(request, &resolved)?;
                if error == SchedulerError::QueueExpired {
                    // Workflow #378 A4: a replayed request whose wait ended names its cap.
                    return Err(self.scheduler_denied_error(
                        request,
                        Some(resolved.instance_id()),
                        None,
                        resolved.audit_endpoint(),
                        naming_queue_cap(
                            RuntimeHostError::scheduler(HostLocation::SchedulerAdmission, &error),
                            Some(policy.timeout_ms()),
                        ),
                    )?);
                }
                return Err(self.scheduler_denied(request, &resolved, None, error)?);
            }
        };
        let (decision, expired) = outcome.into_parts();
        self.record_expired_queued(expired)?;
        let queued = match decision {
            QueueAdmissionDecision::Lease(preparation) if preparation.is_existing() => {
                let token = preparation.token().clone();
                let terminal =
                    self.existing_queue_grant_terminal(original.request_id(), token.lease_id())?;
                return Ok(OperationSuccess {
                    state: RuntimeReceiptState::Admitted,
                    terminal: Some(terminal),
                    result: RuntimeResult::LeaseGranted { token },
                    failure_outcome: None,
                });
            }
            QueueAdmissionDecision::Lease(preparation) => {
                return self.grant_prepared_lease(
                    request,
                    original.request_id(),
                    &resolved,
                    preparation,
                    None,
                    CapacityUse::Business,
                );
            }
            QueueAdmissionDecision::Queued(queued) => match window {
                // Before the entry is recorded, so that its record gives the wait it has.
                Some(control) => {
                    let mut scheduler = lock(&self.scheduler, ContractLocation::QueueLease)?;
                    let now = self.monotonic_ms()?;
                    control.follow_run(&mut scheduler, queued, now, run_end_grace_ms)?
                }
                None => queued,
            },
        };
        let queued_status = |queued: &QueuedLease| {
            queued.status().map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::QueueLeaseStatus,
                    &error,
                ))
            })
        };
        if let Some(existing) = lock(&self.queued_requests, HostLocation::ReadQueuedRequest)?
            .get(&original.request_id())
            .cloned()
        {
            if existing.request != *original
                || existing.instance != resolved
                || existing.connection_id != connection_id
            {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::fatal(
                        HostCode::QueuedRequestIdentityMismatch,
                        ContractLocation::QueueLease,
                        RuntimeErrorCode::RuntimeHalted,
                    ),
                ));
            }
            let terminal =
                self.existing_request_terminal(original.request_id(), EventType::SchedulerQueued)?;
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Queued,
                terminal: Some(terminal),
                result: RuntimeResult::LeaseQueued {
                    status: queued_status(&queued)?,
                },
                failure_outcome: None,
            });
        }
        self.append_lease_requested(request, &resolved)?;
        let mut terminal_event = self.append_scheduler_queued(request, &resolved, &queued)?;
        if queued.preempt_requested() {
            terminal_event = self.append_scheduler_preempted(request, &resolved, &queued)?;
        }
        self.register_queued_context(QueuedRequestContext {
            request: original.clone(),
            instance: resolved,
            connection_id,
            grant: None,
        })?;
        drop(order);
        if !queued.preempt_requested() && admission.is_none() {
            // Q-4: the guard's holder may have let it go before the entry was visible.
            self.pump(instance_id)?;
        }
        if queued.preempt_requested() {
            // The request is visible; an idle holder is preempted now, under the guard.
            let admission = match admission {
                Some(admission) => admission,
                None => self.lock_admission(&instance_guard, instance_id)?,
            };
            if let Some((token, transferred)) = self.promote_idle_preemption(&queued, &admission)? {
                return Ok(OperationSuccess {
                    state: RuntimeReceiptState::Admitted,
                    terminal: Some(terminal(&transferred)),
                    result: RuntimeResult::LeaseGranted { token },
                    failure_outcome: None,
                });
            }
        }
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Queued,
            terminal: Some(terminal(&terminal_event)),
            result: RuntimeResult::LeaseQueued {
                status: queued_status(&queued)?,
            },
            failure_outcome: None,
        })
    }

    /// Workflow #369 Q-6: registers a queued request's context; the caller holds the instance's
    /// queue-order lock, so the request is not grantable before this returns.
    fn register_queued_context(&self, context: QueuedRequestContext) -> Result<(), RequestFailure> {
        if lock(&self.queued_requests, HostLocation::RegisterQueuedRequest)?
            .insert(context.request.request_id(), context)
            .is_some()
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::QueuedRequestCollision,
                    ContractLocation::QueueLease,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    fn wait_queue_operation_test_hook(
        &self,
        operation: QueueOperationTestKind,
        request_id: RequestId,
    ) -> Result<(), RequestFailure> {
        let hook = {
            let mut slot = lock(
                &self.queue_operation_test_hook,
                crate::codes::test_spellings::TestLocation::ReadQueueOperationTestHook,
            )?;
            slot.as_ref()
                .is_some_and(|hook| hook.operation == operation && hook.request_id == request_id)
                .then(|| slot.take())
                .flatten()
        };
        if let Some(hook) = hook {
            hook.snapshot_reached.wait();
            hook.resume.wait();
        }
        Ok(())
    }

    fn existing_queue_terminal_result(
        &self,
        queued_request_id: RequestId,
        connection_id: ConnectionId,
        operation: impl Into<Location>,
    ) -> Result<Option<OperationSuccess>, RequestFailure> {
        let operation: Location = operation.into();
        let record = lock(&self.queue_terminals, HostLocation::ReadQueueTerminal)?
            .entries
            .get(&queued_request_id)
            .copied();
        let Some(record) = record else {
            return Ok(None);
        };
        if record.connection_id != connection_id {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    SharedCode::LeaseQueueConnectionMismatch,
                    operation,
                    RuntimeErrorCode::QueueConnectionMismatch,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        match record.outcome {
            QueueTerminalOutcome::Expired { timeout_ms } => Err(RequestFailure::request(
                naming_queue_cap(
                    RuntimeHostError::request(
                        SharedCode::LeaseQueueExpired,
                        operation,
                        RuntimeErrorCode::QueueExpired,
                    ),
                    timeout_ms,
                ),
                RuntimeReceiptState::Denied,
                Some(record.terminal),
            )),
            QueueTerminalOutcome::Cancelled { instance_id } => Ok(Some(OperationSuccess {
                state: RuntimeReceiptState::Cancelled,
                terminal: Some(record.terminal),
                result: RuntimeResult::LeaseQueueCancelled {
                    request_id: queued_request_id,
                    instance_id,
                },
                failure_outcome: None,
            })),
        }
    }

    pub(super) fn poll_queued_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        queued_request_id: RequestId,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let context = lock(&self.queued_requests, HostLocation::ReadQueuedRequest)?
            .get(&queued_request_id)
            .cloned();
        #[cfg(test)]
        self.wait_queue_operation_test_hook(QueueOperationTestKind::Poll, queued_request_id)?;
        if context.is_none()
            && let Some(success) = self.existing_queue_terminal_result(
                queued_request_id,
                connection_id,
                ContractLocation::PollQueuedLease,
            )?
        {
            return Ok(success);
        }
        let order_lock = context
            .as_ref()
            .map(|context| self.queue_order_lock(context.instance.instance_id()))
            .transpose()?;
        let _order = order_lock
            .as_ref()
            .map(|order_lock| lock(order_lock, HostLocation::LockInstanceQueueOrder))
            .transpose()?;
        let poll = lock(&self.scheduler, ContractLocation::PollQueuedLease)?.poll_queued(
            queued_request_id,
            connection_id,
            self.monotonic_ms()?,
        );
        match poll {
            Ok(QueuePoll::Granted(token)) => {
                let terminal =
                    self.existing_queue_grant_terminal(queued_request_id, token.lease_id())?;
                Ok(OperationSuccess {
                    state: RuntimeReceiptState::Admitted,
                    terminal: Some(terminal),
                    result: RuntimeResult::LeaseGranted { token },
                    failure_outcome: None,
                })
            }
            Ok(QueuePoll::Pending(queued)) => Ok(OperationSuccess {
                state: RuntimeReceiptState::Queued,
                terminal: None,
                result: RuntimeResult::LeasePending {
                    status: queued.status().map_err(|error| {
                        RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                            ContractLocation::PollQueuedLease,
                            &error,
                        ))
                    })?,
                },
                failure_outcome: None,
            }),
            Err(SchedulerError::QueueExpired) => {
                let context = context.ok_or_else(|| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::ExpiredQueueContextMissing,
                        ContractLocation::PollQueuedLease,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?;
                let event = self.finish_queue_expiry(&context)?;
                Err(RequestFailure::request(
                    naming_queue_cap(
                        RuntimeHostError::scheduler(
                            ContractLocation::PollQueuedLease,
                            &SchedulerError::QueueExpired,
                        ),
                        queued_wait_cap_ms(&context),
                    ),
                    RuntimeReceiptState::Denied,
                    Some(terminal(&event)),
                ))
            }
            Err(SchedulerError::QueueMissing) => {
                if let Some(success) = self.existing_queue_terminal_result(
                    queued_request_id,
                    connection_id,
                    ContractLocation::PollQueuedLease,
                )? {
                    return Ok(success);
                }
                Err(self.scheduler_denied_error(
                    request,
                    context.as_ref().map(|value| value.instance.instance_id()),
                    None,
                    context
                        .as_ref()
                        .map_or("", |value| value.instance.audit_endpoint()),
                    RuntimeHostError::scheduler(
                        ContractLocation::PollQueuedLease,
                        &SchedulerError::QueueMissing,
                    ),
                )?)
            }
            Err(error) => Err(self.scheduler_denied_error(
                request,
                context.as_ref().map(|value| value.instance.instance_id()),
                None,
                context
                    .as_ref()
                    .map_or("", |value| value.instance.audit_endpoint()),
                RuntimeHostError::scheduler(ContractLocation::PollQueuedLease, &error),
            )?),
        }
    }

    pub(super) fn cancel_queued_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        queued_request_id: RequestId,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let context = lock(&self.queued_requests, HostLocation::ReadQueuedRequest)?
            .get(&queued_request_id)
            .cloned();
        #[cfg(test)]
        self.wait_queue_operation_test_hook(QueueOperationTestKind::Cancel, queued_request_id)?;
        if context.is_none()
            && let Some(success) = self.existing_queue_terminal_result(
                queued_request_id,
                connection_id,
                ContractLocation::CancelQueuedLease,
            )?
        {
            return Ok(success);
        }
        let order_lock = context
            .as_ref()
            .map(|context| self.queue_order_lock(context.instance.instance_id()))
            .transpose()?;
        let order = order_lock
            .as_ref()
            .map(|order_lock| lock(order_lock, HostLocation::LockInstanceQueueOrder))
            .transpose()?;
        let cancelled = lock(&self.scheduler, ContractLocation::CancelQueuedLease)?
            .cancel_queued(queued_request_id, connection_id);
        let cancelled = match cancelled {
            Ok(cancelled) => cancelled,
            Err(SchedulerError::QueueMissing) => {
                if let Some(success) = self.existing_queue_terminal_result(
                    queued_request_id,
                    connection_id,
                    ContractLocation::CancelQueuedLease,
                )? {
                    return Ok(success);
                }
                return Err(self.scheduler_denied_error(
                    request,
                    None,
                    None,
                    "",
                    RuntimeHostError::scheduler(
                        ContractLocation::CancelQueuedLease,
                        &SchedulerError::QueueMissing,
                    ),
                )?);
            }
            Err(error) => {
                return Err(self.scheduler_denied_error(
                    request,
                    None,
                    None,
                    "",
                    RuntimeHostError::scheduler(ContractLocation::CancelQueuedLease, &error),
                )?);
            }
        };
        let context = self.read_queued_context_for(cancelled.queued())?;
        let event = self.finish_queue_terminal(
            &context,
            DiagnosticCode::LeaseQueueCancelled,
            QueueTerminalOutcome::Cancelled {
                instance_id: cancelled.queued().instance_id(),
            },
        )?;
        drop(order);
        self.pump(cancelled.queued().instance_id())?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Cancelled,
            terminal: Some(terminal(&event)),
            result: RuntimeResult::LeaseQueueCancelled {
                request_id: queued_request_id,
                instance_id: cancelled.queued().instance_id(),
            },
            failure_outcome: None,
        })
    }

    /// Retire only this window's entry. A transfer and the expiry sweep also take the order
    /// lock: if either won we must not write a second terminal for the queued request. The
    /// caller looks for its own granted key after this lock is gone.
    pub(super) fn cancel_window_wait(
        &self,
        instance: InstanceId,
        request: RequestId,
        connection: ConnectionId,
    ) -> Result<(), RequestFailure> {
        let order_lock = self.queue_order_lock(instance)?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let now = self.monotonic_ms()?;
        let removal = lock(&self.scheduler, ContractLocation::CancelQueuedLease)?
            .cancel_queued(request, connection);
        let removed = match removal {
            Ok(removed) => removed,
            Err(SchedulerError::QueueMissing) => return Ok(()),
            Err(error) => {
                return Err(RuntimeHostError::scheduler(
                    ContractLocation::CancelQueuedLease,
                    &error,
                )
                .into());
            }
        };
        let context = self.read_queued_context_for(removed.queued())?;
        if removed.queued().deadline_monotonic_ms() <= now {
            self.finish_queue_expiry(&context)?;
        } else {
            self.finish_queue_terminal(
                &context,
                DiagnosticCode::LeaseQueueCancelled,
                QueueTerminalOutcome::Cancelled {
                    instance_id: instance,
                },
            )?;
        }
        drop(order);
        self.pump(instance)?;
        Ok(())
    }

    fn existing_queue_grant_terminal(
        &self,
        request_id: RequestId,
        lease_id: LeaseId,
    ) -> Result<TerminalEvent, RequestFailure> {
        if let Some(terminal) =
            self.query_single_terminal(request_id, Some(lease_id), EventType::LeaseTransferred)?
        {
            return Ok(terminal);
        }
        self.query_single_terminal(request_id, Some(lease_id), EventType::LeaseGranted)?
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::QueueGrantTerminalMissing,
                    HostLocation::RecoverQueuedLeaseGrant,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })
    }

    fn append_scheduler_queued(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        queued: &QueuedLease,
    ) -> Result<PersistedEvent, RequestFailure> {
        let links = self
            .events
            .request_links(request, Some(resolved.instance_id()), None, None);
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::queued(
                EventAction::ScheduleAdmit,
                queued.priority(),
                queued.position(),
                queued.deadline_monotonic_ms(),
                queued.preempt_requested(),
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )
    }

    fn append_scheduler_preempted(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        queued: &QueuedLease,
    ) -> Result<PersistedEvent, RequestFailure> {
        let active = lock(&self.scheduler, HostLocation::ReadPreemptionState)?
            .active_lease(resolved.instance_id())
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::PreemptionActiveLeaseMissing,
                    HostLocation::RecordSchedulerPreemption,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        if !active.preempt_requested() {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::PreemptionStateMismatch,
                    HostLocation::RecordSchedulerPreemption,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let links = self.events.request_links(
            request,
            Some(resolved.instance_id()),
            Some(active.token().lease_id()),
            None,
        );
        self.append_event(
            EventSeverity::Warning,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::preempted(
                EventAction::ScheduleAdmit,
                active.token().holder_id(),
                active.token().lease_id(),
                queued.request_id(),
                queued.priority(),
                active.destructive_step_active(),
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )
    }

    fn record_expired_queued(&self, expired: Vec<QueuedLease>) -> Result<(), RequestFailure> {
        for queued in expired {
            let context = self.read_queued_context_for(&queued)?;
            self.finish_queue_expiry(&context)?;
        }
        Ok(())
    }

    fn finish_queue_expiry(
        &self,
        context: &QueuedRequestContext,
    ) -> Result<PersistedEvent, RequestFailure> {
        self.finish_queue_terminal(
            context,
            DiagnosticCode::LeaseQueueExpired,
            QueueTerminalOutcome::Expired {
                timeout_ms: queued_wait_cap_ms(context),
            },
        )
    }

    /// Publishes the recoverable terminal before context removal, so a context miss cannot race
    /// ahead of the authoritative queue result.
    fn finish_queue_terminal(
        &self,
        context: &QueuedRequestContext,
        diagnostic: DiagnosticCode,
        outcome: QueueTerminalOutcome,
    ) -> Result<PersistedEvent, RequestFailure> {
        let event = self.append_queue_terminal(context, diagnostic)?;
        self.remember_queue_terminal(context, &event, outcome)?;
        self.remove_queued_context(context.request.request_id(), context.connection_id)?;
        Ok(event)
    }

    fn remember_queue_terminal(
        &self,
        context: &QueuedRequestContext,
        event: &PersistedEvent,
        outcome: QueueTerminalOutcome,
    ) -> Result<(), RequestFailure> {
        lock(&self.queue_terminals, HostLocation::RecordQueueTerminal)?.insert(
            context.request.request_id(),
            QueueTerminalRecord {
                connection_id: context.connection_id,
                terminal: terminal(event),
                outcome,
            },
        );
        Ok(())
    }

    /// The caller holds the instance's queue-order lock (Workflow #369 Q-6).
    pub(super) fn cancel_instance_queue(
        &self,
        instance_id: InstanceId,
        diagnostic: DiagnosticCode,
    ) -> Result<(), RequestFailure> {
        let removed = lock(&self.scheduler, HostLocation::CancelInstanceQueue)?
            .remove_queued_for_instance(instance_id)
            .map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::CancelInstanceQueue,
                    &error,
                ))
            })?;
        for cancelled in removed {
            let context = self.take_queued_context(&cancelled)?;
            self.append_queue_terminal(&context, diagnostic)?;
            lock(&self.host_claim_work, HostLocation::ForgetHostClaimWork)?
                .remove(&cancelled.queued().request_id());
        }
        Ok(())
    }

    pub(super) fn take_queued_context(
        &self,
        cancelled: &CancelledQueuedLease,
    ) -> Result<QueuedRequestContext, RequestFailure> {
        self.take_queued_context_for(cancelled.queued())
    }

    fn read_queued_context_for(
        &self,
        queued: &QueuedLease,
    ) -> Result<QueuedRequestContext, RequestFailure> {
        let context = lock(&self.queued_requests, HostLocation::ReadQueuedRequest)?
            .get(&queued.request_id())
            .cloned()
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::QueuedRequestContextMissing,
                    HostLocation::ReadQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        if context.connection_id != queued.connection_id() {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::QueuedRequestConnectionMismatch,
                    HostLocation::ReadQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if context.instance.instance_id() != queued.instance_id() {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::QueuedRequestInstanceMismatch,
                    HostLocation::ReadQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        Ok(context)
    }

    fn take_queued_context_for(
        &self,
        queued: &QueuedLease,
    ) -> Result<QueuedRequestContext, RequestFailure> {
        let context = self.remove_queued_context(queued.request_id(), queued.connection_id())?;
        if context.instance.instance_id() != queued.instance_id() {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::QueuedRequestInstanceMismatch,
                    HostLocation::RemoveQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        Ok(context)
    }

    fn remove_queued_context(
        &self,
        request_id: RequestId,
        connection_id: ConnectionId,
    ) -> Result<QueuedRequestContext, RequestFailure> {
        let context = lock(&self.queued_requests, HostLocation::RemoveQueuedRequest)?
            .remove(&request_id)
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::QueuedRequestContextMissing,
                    HostLocation::RemoveQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        if context.connection_id != connection_id {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::QueuedRequestConnectionMismatch,
                    HostLocation::RemoveQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        Ok(context)
    }

    pub(super) fn append_queue_terminal(
        &self,
        context: &QueuedRequestContext,
        diagnostic: DiagnosticCode,
    ) -> Result<PersistedEvent, RequestFailure> {
        let validated = context.request.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::QueuedRequestContextInvalid,
                HostLocation::RecordQueuedRequestTerminal,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let links =
            self.events
                .request_links(&validated, Some(context.instance.instance_id()), None, None);
        self.append_event(
            EventSeverity::Warning,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::denied(
                EventAction::ScheduleAdmit,
                diagnostic,
                audit_endpoint(context.instance.audit_endpoint()),
            ),
        )
    }

    /// Expires the instance's lapsed entries under its queue-order lock (Workflow #369 Q-6).
    pub(super) fn expire_queued_for_instance(
        &self,
        instance_id: InstanceId,
    ) -> Result<(), RequestFailure> {
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        self.expire_queued_while_ordered(instance_id)
    }

    /// [`Self::expire_queued_for_instance`] for a caller that holds the queue-order lock.
    fn expire_queued_while_ordered(&self, instance_id: InstanceId) -> Result<(), RequestFailure> {
        let expired = lock(&self.scheduler, HostLocation::ExpireQueuedRequests)?
            .take_expired_for_instance(instance_id, self.monotonic_ms()?)
            .map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::ExpireQueuedRequests,
                    &error,
                ))
            })?;
        self.record_expired_queued(expired)
    }

    /// Commits the prepared transfer: the receiver's `lease.transition_intent`, the end of the
    /// holder's device use with `end`, `lease.transferred` and the grant to the queued claim; its
    /// `lease.transferred`. Workflow #475: `None` when `end` is a holder's own end (a
    /// pre-emption's hand-over) whose close met the lapsed lease and is owed
    /// (`expired_close_owed`): nothing is transferred, the claim stays queued, and the caller
    /// ends the lease handing the device to no one, which makes that close.
    pub(super) fn perform_transfer(
        &self,
        prepared: Box<PreparedLeaseTransfer>,
        end: LeaseDeviceEnd,
    ) -> Result<Option<PersistedEvent>, RequestFailure> {
        let from = prepared.from_token().clone();
        let to = prepared.to_token().clone();
        let queued_request_id = prepared.queued_request_id();
        let to_connection_id = prepared.to_connection_id();
        let priority = prepared.priority();
        let action = match prepared.reason() {
            LeaseTransferReason::Preempted => EventAction::LeaseAcquire,
            LeaseTransferReason::Expired => EventAction::LeaseExpire,
            LeaseTransferReason::ExplicitRelease
            | LeaseTransferReason::Disconnect
            | LeaseTransferReason::BackendFailure
            | LeaseTransferReason::HostShutdown => EventAction::LeaseRelease,
        };
        let context = lock(&self.queued_requests, HostLocation::ReadTransferRequest)?
            .get(&queued_request_id)
            .cloned()
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::LeaseTransferContextMissing,
                    HostLocation::PrepareLeaseTransfer,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        if context.connection_id != to_connection_id
            || context.instance.instance_id() != to.instance_id()
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::LeaseTransferContextMismatch,
                    HostLocation::PrepareLeaseTransfer,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let validated = context.request.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::LeaseTransferRequestInvalid,
                HostLocation::PrepareLeaseTransfer,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let links = self.events.request_links(
            &validated,
            Some(to.instance_id()),
            Some(to.lease_id()),
            Some(action_id),
        );
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links.clone(),
            LeasePayloadDraft::transition_intent(
                action,
                audit_endpoint(context.instance.audit_endpoint()),
            ),
        )?;
        // Workflow #191 H: the device session stays with the instance across the transfer; a
        // Ready transfer has no step in flight. Workflow #475: a pre-emption hands over a lease
        // that may have lapsed under an input that outlasted it; a close that lapsed lease refuses
        // fences the instance and is owed (#458, #461), and the device goes to no one.
        self.end_lease_device_use(&from, prepared.from_connection_id(), end)?;
        if end != LeaseDeviceEnd::Keep && self.expired_close_owed(&from)? {
            return Ok(None);
        }
        let transferred = self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            LeasePayloadDraft::transferred(
                action,
                EffectDisposition::Performed,
                from.holder_id(),
                from.lease_id(),
                to.holder_id(),
                to.lease_id(),
                queued_request_id,
                priority,
                audit_endpoint(context.instance.audit_endpoint()),
            ),
        )?;
        let committed = {
            let mut scheduler = lock(&self.scheduler, HostLocation::CommitLeaseTransfer)?;
            let committed = scheduler.commit_transfer(prepared, self.monotonic_ms()?);
            // Workflow #387 D1c-H: direction ① learns the key's new holder under this lock.
            self.note_key_holder(&scheduler, to.instance_id())?;
            committed
        };
        let committed = committed.map_err(|_| {
            RequestFailure::poison(
                RuntimeHostError::fatal(
                    HostCode::LeaseTransferCommitFailedAfterDurableFact,
                    HostLocation::CommitLeaseTransfer,
                    RuntimeErrorCode::RuntimeHalted,
                ),
                Some(terminal(&transferred)),
            )
        })?;
        if committed != to {
            return Err(RequestFailure::poison(
                RuntimeHostError::fatal(
                    HostCode::LeaseTransferTokenMismatchAfterDurableFact,
                    HostLocation::CommitLeaseTransfer,
                    RuntimeErrorCode::RuntimeHalted,
                ),
                Some(terminal(&transferred)),
            ));
        }
        self.remove_queued_context(queued_request_id, to_connection_id)?;
        self.deliver_claim_grant(&context, &committed)
            .map_err(RequestFailure::poison_without_terminal)?;
        self.persist_active_instances()
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(Some(transferred))
    }

    /// The caller holds the per-instance admission guard, so no lease mutation can invalidate the
    /// prepared transfer before its durable authorization fact is committed.
    fn promote_idle_preemption(
        &self,
        queued: &QueuedLease,
        _admission: &MutexGuard<'_, ()>,
    ) -> Result<Option<(LeaseToken, PersistedEvent)>, RequestFailure> {
        if !queued.preempt_requested() {
            return Ok(None);
        }
        let instance_id = queued.instance_id();
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(instance_id)?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self.queue_order_lock(instance_id)?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let transfer = {
            let mut scheduler = lock(&self.scheduler, HostLocation::PrepareIdlePreemption)?;
            // Since the request became visible it may have been granted, expired or cancelled.
            let Some(active) = scheduler.active_lease(instance_id) else {
                return Ok(None);
            };
            scheduler
                .prepare_transfer_gated(
                    active.token(),
                    active.connection_id(),
                    LeaseTransferReason::Preempted,
                    None,
                    gate,
                    self.monotonic_ms()?,
                )
                .map_err(|error| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                        HostLocation::PrepareIdlePreemption,
                        &error,
                    ))
                })?
        };
        match transfer {
            TransferPreparation::Ready(prepared) => {
                if prepared.queued_request_id() != queued.request_id() {
                    return Ok(None);
                }
                if !self.capacity_allows_transfer(prepared.from_token())? {
                    drop(order);
                    self.cleanup_token_inner(
                        prepared.from_token(),
                        prepared.from_connection_id(),
                        LeaseReleaseReason::Preempted,
                        None,
                        Some(_admission),
                    )?;
                    return Ok(None);
                }
                let token = prepared.to_token().clone();
                let from = prepared.from_token().clone();
                let from_connection = prepared.from_connection_id();
                match self.perform_transfer(prepared, LeaseDeviceEnd::HolderEnd)? {
                    Some(event) => Ok(Some((token, event))),
                    // Workflow #475: the idle holder's lease had lapsed and its close is owed;
                    // the pre-emption ends it handing the device to no one, which makes the
                    // close, and the claim waits in the queue (`cleanup_token_guarded`).
                    None => {
                        drop(order);
                        self.cleanup_token_inner(
                            &from,
                            from_connection,
                            LeaseReleaseReason::Preempted,
                            None,
                            Some(_admission),
                        )?;
                        Ok(None)
                    }
                }
            }
            TransferPreparation::Deferred | TransferPreparation::NoCandidate => Ok(None),
        }
    }

    pub(super) fn expire_all_queued_runtime(&self) -> RuntimeHostResult<()> {
        let instance_ids = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .keys()
        .copied()
        .collect::<Vec<_>>();
        for instance_id in instance_ids {
            self.expire_queued_for_instance(instance_id)
                .map_err(|failure| *failure.error)?;
        }
        Ok(())
    }
}

impl HostShared {
    pub(super) fn acquire_lease(
        &self,
        acquisition: RuntimeLeaseAcquisition<'_, '_>,
    ) -> Result<OperationSuccess, RequestFailure> {
        #[cfg(test)]
        self.run_membership_hook_for_test(super::device_membership::MembershipPoint::LeaseAsked)?;
        let initial = self.resolve_instance(acquisition.instance_alias)?;
        let instance_id = initial.instance_id();
        let instance_guard = self.instance_guard(instance_id)?;
        let admission = self.lock_admission(&instance_guard, instance_id)?;
        self.acquire_lease_guarded(acquisition, &initial, &admission)
    }

    /// Workflow #369 W-1: an immediate try whose wait for the admission guard is bounded.
    /// Contention on the guard alone (a keyless observe or a monitor probe) is retried with
    /// `try_lock` until `retry` has passed; `None` when the guard stayed taken.
    pub(super) fn try_acquire_lease(
        &self,
        acquisition: RuntimeLeaseAcquisition<'_, '_>,
        retry: Duration,
    ) -> Result<Option<OperationSuccess>, RequestFailure> {
        let initial = self.resolve_instance(acquisition.instance_alias)?;
        let instance_id = initial.instance_id();
        let instance_guard = self.instance_guard(instance_id)?;
        let started = Instant::now();
        let admission = loop {
            if let Some(admission) = self.try_lock_admission(&instance_guard, instance_id)? {
                break admission;
            }
            if started.elapsed() >= retry {
                return Ok(None);
            }
            thread::sleep(ADMISSION_CONTENTION_POLL_INTERVAL);
        };
        self.acquire_lease_guarded(acquisition, &initial, &admission)
            .map(Some)
    }

    fn acquire_lease_guarded(
        &self,
        acquisition: RuntimeLeaseAcquisition<'_, '_>,
        initial: &RegisteredInstance,
        admission: &MutexGuard<'_, ()>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let RuntimeLeaseAcquisition {
            request,
            request_id,
            instance_alias,
            named,
            holder_id,
            connection_id,
            run_links,
            lease_ttl_ms,
            kind,
        } = acquisition;
        self.check_registration(request, named, initial)?;
        let instance_id = initial.instance_id();
        let resolved = self.resolve_instance(instance_alias)?;
        if resolved.instance_id() != instance_id {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeInstanceIdentityMismatch,
                    ContractLocation::AcquireLease,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        self.expire_instance_if_due(resolved.instance_id(), Some(admission))?;
        if kind.takes_admission_checks() {
            self.require_bound_endpoint(
                &resolved,
                self.events
                    .request_links(request, Some(resolved.instance_id()), None, None),
                EventAction::LeaseAcquire,
            )?;
        }
        // Workflow #437 G1 (`contracts/device-group.md`, "A failure stays where it belongs"): an
        // immediate try of a member whose device is held for another member's unconfirmed close
        // is refused, naming that member, before the scheduler is asked.
        if let Some(held) = self.device_held_error(instance_id)? {
            self.append_lease_requested(request, &resolved)?;
            return Err(self.scheduler_denied_error(
                request,
                Some(resolved.instance_id()),
                None,
                resolved.audit_endpoint(),
                held,
            )?);
        }
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(instance_id)?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let (preparation, holder_kind) = {
            let mut scheduler = lock(&self.scheduler, HostLocation::PrepareLease)?;
            let now_monotonic_ms = self.monotonic_ms()?;
            let lease_ttl_ms = lease_ttl_ms.unwrap_or(scheduler.config().lease_ttl_ms);
            let preparation = scheduler.prepare_claim_acquire(
                ClaimRequest {
                    request_id,
                    instance_id: resolved.instance_id(),
                    holder_id,
                    connection_id,
                    kind,
                    priority: actingcommand_contract::LeasePriority::Normal,
                    lease_ttl_ms,
                },
                gate,
                now_monotonic_ms,
            );
            // Workflow #369 Q-3 (5): the holder a Lab operation's busy refusal names, read under
            // the scheduler lock that refused it.
            let holder_kind = scheduler
                .active_lease(instance_id)
                .map(|lease| lease.kind());
            (preparation, holder_kind)
        };
        let preparation = match preparation {
            Ok(preparation) => preparation,
            Err(error) => {
                self.append_lease_requested(request, &resolved)?;
                if kind == ClaimKind::LabOperation
                    && let Some(busy) = lab_operation_busy(&error, holder_kind)
                {
                    return Err(self.scheduler_denied_error(
                        request,
                        Some(resolved.instance_id()),
                        None,
                        resolved.audit_endpoint(),
                        busy,
                    )?);
                }
                return Err(self.scheduler_denied(request, &resolved, None, error)?);
            }
        };
        if !preparation.is_existing() && kind.takes_admission_checks() {
            self.require_performance_control_lease(request, &resolved, instance_alias)?;
        }
        self.grant_prepared_lease(
            request,
            request_id,
            &resolved,
            preparation,
            run_links,
            kind_capacity(kind),
        )
    }

    /// A new Business lease is refused while the instance's performance-control directive asks
    /// for suspension or shutdown. Lower levels never block a lease; existing-lease replays,
    /// renewals and resource-close-only leases do not pass through this gate.
    fn require_performance_control_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        instance_alias: &str,
    ) -> Result<(), RequestFailure> {
        let directive = lock(
            &self.performance_control,
            HostLocation::GateLeasePerformanceControl,
        )?
        .directive(instance_alias)?;
        if !(directive.suspend_requested || directive.shutdown_requested) {
            return Ok(());
        }
        self.append_lease_requested(request, resolved)?;
        Err(self.scheduler_denied_error(
            request,
            Some(resolved.instance_id()),
            None,
            resolved.audit_endpoint(),
            RuntimeHostError::request(
                HostCode::LeaseRefusedPerformanceControl,
                ContractLocation::AcquireLease,
                RuntimeErrorCode::InvalidRequest,
            ),
        )?)
    }

    fn grant_prepared_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        request_id: RequestId,
        resolved: &RegisteredInstance,
        preparation: LeasePreparation,
        run_links: Option<RuntimeRunLinks>,
        capacity_use: CapacityUse,
    ) -> Result<OperationSuccess, RequestFailure> {
        if preparation.is_existing() {
            let terminal = self.existing_lease_terminal(
                request_id,
                preparation.token().lease_id(),
                EventType::LeaseGranted,
            )?;
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Admitted,
                terminal: Some(terminal),
                result: RuntimeResult::LeaseGranted {
                    token: preparation.token().clone(),
                },
                failure_outcome: None,
            });
        }
        self.append_lease_requested(request, resolved)?;
        self.append_scheduler_admitted(request, resolved, None)?;
        let token = preparation.token().clone();
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mut links = self.events.request_links(
            request,
            Some(resolved.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        self.grant_prepared_lease_with_links(resolved, preparation, links, capacity_use)
    }

    pub(super) fn grant_prepared_lease_with_links(
        &self,
        resolved: &RegisteredInstance,
        preparation: LeasePreparation,
        links: EventLinksDraft,
        capacity_use: CapacityUse,
    ) -> Result<OperationSuccess, RequestFailure> {
        if matches!(capacity_use, CapacityUse::Business) && !preparation.is_existing() {
            self.require_business_capacity(links.clone())?;
        }
        let intent = self.lease_intent(
            EventAction::LeaseAcquire,
            links.clone(),
            resolved.audit_endpoint(),
        )?;
        let plan = CriticalEventPlan::new(
            CriticalOperation::LeaseTransition(LeaseTransitionTarget::Granted),
            intent,
        )
        .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let endpoint = resolved.audit_endpoint().to_string();
        let outcome_links = links.clone();
        let failure_links = links;
        let result = execute_critical(
            &self.ledger,
            self.events.fingerprinter(),
            plan,
            || match self.commit_acquire(preparation) {
                Ok(token) => CriticalActionReport::Succeeded {
                    value: token,
                    effect: DefiniteEffectDisposition::Performed,
                },
                Err(error) => CriticalActionReport::Failed {
                    effect: error.effect,
                    error,
                },
            },
            |_, effect| {
                self.events
                    .draft(
                        EventSeverity::Info,
                        EventSource::Scheduler,
                        OriginModule::Scheduler,
                        EventActor::Scheduler,
                        outcome_links,
                        LeasePayloadDraft::granted(
                            EventAction::LeaseAcquire,
                            effect.into(),
                            audit_endpoint(&endpoint),
                        ),
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
            |error, effect| {
                self.events
                    .draft(
                        EventSeverity::Error,
                        EventSource::Scheduler,
                        OriginModule::Scheduler,
                        EventActor::Scheduler,
                        failure_links,
                        LeasePayloadDraft::transition_failed(
                            EventAction::LeaseAcquire,
                            error.diagnostic,
                            effect,
                            audit_endpoint(&endpoint),
                        ),
                    )
                    .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
            },
        );
        self.map_critical_lease_result(result, RuntimeReceiptState::Admitted, |token| {
            RuntimeResult::LeaseGranted { token }
        })
    }

    fn existing_lease_terminal(
        &self,
        request_id: RequestId,
        lease_id: LeaseId,
        event_type: EventType,
    ) -> Result<TerminalEvent, RequestFailure> {
        let events = self
            .ledger
            .query(EventQuery {
                event_type: Some(event_type),
                request_id: Some(request_id),
                lease_id: Some(lease_id),
                ..EventQuery::default()
            })
            .map_err(|error| ledger_read_failure(&error, HostLocation::QueryLeaseTerminal))?;
        match events.as_slice() {
            [event] => Ok(terminal(event)),
            [] => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::LeaseTerminalEventMissing,
                    HostLocation::RecoverIdempotentLeaseRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
            _ => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::LeaseTerminalEventDuplicated,
                    HostLocation::RecoverIdempotentLeaseRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    fn existing_request_terminal(
        &self,
        request_id: RequestId,
        event_type: EventType,
    ) -> Result<TerminalEvent, RequestFailure> {
        self.query_single_terminal(request_id, None, event_type)?
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::RequestTerminalEventMissing,
                    HostLocation::RecoverIdempotentRuntimeRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })
    }

    fn query_single_terminal(
        &self,
        request_id: RequestId,
        lease_id: Option<LeaseId>,
        event_type: EventType,
    ) -> Result<Option<TerminalEvent>, RequestFailure> {
        let events = self
            .ledger
            .query(EventQuery {
                event_type: Some(event_type),
                request_id: Some(request_id),
                lease_id,
                ..EventQuery::default()
            })
            .map_err(|error| ledger_read_failure(&error, HostLocation::QueryRequestTerminal))?;
        match events.as_slice() {
            [] => Ok(None),
            [event] => Ok(Some(terminal(event))),
            _ => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RequestTerminalEventDuplicated,
                    HostLocation::RecoverIdempotentRuntimeRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    pub(super) fn renew_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        request_id: RequestId,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let replayed =
            lock(&self.scheduler, HostLocation::ReplayRenewLease).and_then(|scheduler| {
                scheduler
                    .replayed_renew(request_id, token, connection_id)
                    .map_err(|error| {
                        RuntimeHostError::scheduler(HostLocation::ReplayRenewLease, &error)
                    })
            });
        let replayed = match replayed {
            Ok(replayed) => replayed,
            Err(error) => {
                return Err(self.scheduler_denied_error(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    "",
                    error,
                )?);
            }
        };
        if let Some(renewed) = replayed {
            let terminal = self.existing_lease_terminal(
                request_id,
                renewed.lease_id(),
                EventType::LeaseRenewed,
            )?;
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: Some(terminal),
                result: RuntimeResult::LeaseRenewed { token: renewed },
                failure_outcome: None,
            });
        }
        let instance_guard = self.instance_guard(token.instance_id())?;
        let _admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
        let resolved = self.validated_instance(request, token, connection_id)?;
        self.append_scheduler_admitted_for_token(request, token, resolved.audit_endpoint())?;
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        let intent = self.lease_intent(
            EventAction::LeaseRenew,
            links.clone(),
            resolved.audit_endpoint(),
        )?;
        let plan = CriticalEventPlan::new(
            CriticalOperation::LeaseTransition(LeaseTransitionTarget::Renewed),
            intent,
        )
        .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let outcome_links = links.clone();
        let failure_links = links;
        let endpoint = resolved.audit_endpoint;
        let result = execute_critical(
            &self.ledger,
            self.events.fingerprinter(),
            plan,
            || {
                let renewed = lock(&self.scheduler, ContractLocation::RenewLease).and_then(
                    |mut scheduler| {
                        scheduler
                            .renew(request_id, token, connection_id, self.monotonic_ms()?)
                            .map_err(|error| {
                                RuntimeHostError::scheduler(ContractLocation::RenewLease, &error)
                                    .naming_lease(token.lease_id())
                            })
                    },
                );
                match renewed {
                    Ok(token) => CriticalActionReport::Succeeded {
                        value: token,
                        effect: DefiniteEffectDisposition::Performed,
                    },
                    Err(error) => CriticalActionReport::Failed {
                        error: ActionFailure::scheduler(error),
                        effect: EffectDisposition::NotPerformed,
                    },
                }
            },
            |_, effect| {
                self.lease_outcome_draft(
                    EventSeverity::Info,
                    outcome_links,
                    LeasePayloadDraft::renewed(
                        EventAction::LeaseRenew,
                        effect.into(),
                        audit_endpoint(&endpoint),
                    ),
                )
            },
            |error, effect| {
                self.lease_failure_draft(
                    failure_links,
                    EventAction::LeaseRenew,
                    error.diagnostic,
                    effect,
                    &endpoint,
                )
            },
        );
        self.map_critical_lease_result(result, RuntimeReceiptState::Completed, |token| {
            RuntimeResult::LeaseRenewed { token }
        })
    }

    pub(super) fn release_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        request_id: RequestId,
        token: &LeaseToken,
        connection_id: ConnectionId,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let replayed =
            lock(&self.scheduler, HostLocation::ReplayReleaseLease).and_then(|scheduler| {
                scheduler
                    .replayed_release(request_id, token, connection_id)
                    .map_err(|error| {
                        RuntimeHostError::scheduler(HostLocation::ReplayReleaseLease, &error)
                    })
            });
        let replayed = match replayed {
            Ok(replayed) => replayed,
            Err(error) => {
                return Err(self.scheduler_denied_error(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    "",
                    error,
                )?);
            }
        };
        if let Some(released) = replayed {
            let terminal = self.existing_lease_terminal(
                request_id,
                released.token.lease_id(),
                EventType::LeaseReleased,
            )?;
            return Ok(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: Some(terminal),
                result: RuntimeResult::LeaseReleased {
                    instance_id: released.token.instance_id(),
                    lease_id: released.token.lease_id(),
                },
                failure_outcome: None,
            });
        }
        self.validated_instance(request, token, connection_id)?;
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            super::contained_task::ContainedTaskCheckpointPoint::ReleaseValidated,
            super::contained_task::ContainedTaskCheckpointIdentity::new(
                request.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )?;
        let instance_guard = self.instance_guard(token.instance_id())?;
        let _admission = self.lock_admission(&instance_guard, token.instance_id())?;
        // ISO-5a (#419, ISO-M row B17): the lease sweep may have ended the lease between the
        // validation above and the guard. Validated again under the guard, which the sweep's
        // expiry needs too, a lease already ended is answered as the scheduler's denial
        // ("lease already ended"), never a poison.
        let resolved = self.validated_instance(request, token, connection_id)?;
        self.expire_queued_for_instance(token.instance_id())?;
        // #503 HALT-1: a lease that lapses between the validation and the close (a device call or
        // a ledger write that outlasts it) has that close refused; the refusal is fenced and owed,
        // and the release answers it, not fatal (`LeaseDeviceEnd::Release`).
        self.end_lease_device_use(token, connection_id, LeaseDeviceEnd::Release)?;
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(token.instance_id())?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self.queue_order_lock(token.instance_id())?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let transfer = lock(&self.scheduler, HostLocation::PrepareReleaseTransfer)?
            .prepare_transfer_gated(
                token,
                connection_id,
                LeaseTransferReason::ExplicitRelease,
                Some(request_id),
                gate,
                self.monotonic_ms()?,
            )
            .map_err(|error| {
                RequestFailure::poison_without_terminal(
                    RuntimeHostError::scheduler(HostLocation::PrepareReleaseTransfer, &error)
                        .naming_lease(token.lease_id()),
                )
            })?;
        self.append_scheduler_admitted_for_token(request, token, resolved.audit_endpoint())?;
        match transfer {
            TransferPreparation::Ready(prepared) => {
                if !waits_for_business_capacity(prepared.to_kind())
                    || self.capacity_allows_transfer(token)?
                {
                    return self
                        .release_via_transfer(request, token, &resolved, prepared, run_links);
                }
            }
            TransferPreparation::Deferred => {
                return Err(self.scheduler_denied_error(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    resolved.audit_endpoint(),
                    RuntimeHostError::scheduler(
                        HostLocation::PrepareReleaseTransfer,
                        &SchedulerError::TransferNotSafe,
                    ),
                )?);
            }
            TransferPreparation::NoCandidate => {}
        }
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mut links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        let intent = self.lease_intent(
            EventAction::LeaseRelease,
            links.clone(),
            resolved.audit_endpoint(),
        )?;
        let plan = CriticalEventPlan::new(
            CriticalOperation::LeaseTransition(LeaseTransitionTarget::Released),
            intent,
        )
        .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let endpoint = resolved.audit_endpoint.clone();
        let outcome_links = links.clone();
        let failure_links = links;
        // Workflow #383 AO-7: the committed `lease.released` wakes the policy driver.
        let result = execute_critical(
            &self.policy_waking_ledger(),
            self.events.fingerprinter(),
            plan,
            || match self.complete_explicit_release(request_id, token, connection_id) {
                Ok(token) => CriticalActionReport::Succeeded {
                    value: token,
                    effect: DefiniteEffectDisposition::Performed,
                },
                Err(error) => CriticalActionReport::Failed {
                    effect: error.effect,
                    error,
                },
            },
            |_, effect| {
                self.lease_outcome_draft(
                    EventSeverity::Info,
                    outcome_links,
                    LeasePayloadDraft::released(
                        EventAction::LeaseRelease,
                        effect.into(),
                        audit_endpoint(&endpoint),
                    ),
                )
            },
            |error, effect| {
                self.lease_failure_draft(
                    failure_links,
                    EventAction::LeaseRelease,
                    error.diagnostic,
                    effect,
                    &endpoint,
                )
            },
        );
        self.map_critical_lease_result(result, RuntimeReceiptState::Completed, |token| {
            RuntimeResult::LeaseReleased {
                instance_id: token.instance_id(),
                lease_id: token.lease_id(),
            }
        })
    }

    /// Lease validation on non-write paths: admits a lease-scoped request (lease renewal and
    /// release, input and application admission, contained-task and Lab-operation captures)
    /// by lease position before any witness exists. It authorizes no device write; each write
    /// runs under the `FencedWrite` that `begin_destructive_step` mints afterwards.
    pub(super) fn validated_instance(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<RegisteredInstance, RequestFailure> {
        let validation =
            lock(&self.scheduler, HostLocation::ValidateRuntimeLease).and_then(|scheduler| {
                scheduler
                    .validate_write(token, connection_id, self.monotonic_ms()?)
                    .map_err(|error| {
                        RuntimeHostError::scheduler(HostLocation::ValidateRuntimeLease, &error)
                    })
            });
        if let Err(error) = validation {
            return Err(self.scheduler_denied_error(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                "",
                error,
            )?);
        }
        lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&token.instance_id())
        .cloned()
        .ok_or_else(|| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ActiveLeaseInstanceMissing,
                HostLocation::ReadInstanceRegistry,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })
    }

    pub(super) fn transfer_preempted_if_ready(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<bool, RequestFailure> {
        let instance_guard = self.instance_guard(token.instance_id())?;
        let admission = self.lock_admission(&instance_guard, token.instance_id())?;
        self.transfer_preempted_while_guarded(token, connection_id, &admission)
    }

    pub(super) fn transfer_preempted_while_guarded(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        _admission: &MutexGuard<'_, ()>,
    ) -> Result<bool, RequestFailure> {
        self.expire_queued_for_instance(token.instance_id())?;
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(token.instance_id())?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self.queue_order_lock(token.instance_id())?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let prepared = lock(&self.scheduler, HostLocation::PreparePreemptedTransfer)?
            .prepare_transfer_gated(
                token,
                connection_id,
                LeaseTransferReason::Preempted,
                None,
                gate,
                self.monotonic_ms()?,
            );
        let transfer = match prepared {
            Ok(transfer) => transfer,
            // ISO-5a (#419, ISO-M row B19): the lease is gone (the sweep expired it once a write
            // freed the admission guard, or its key went on): there is no key to hand on.
            Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch) => {
                TransferPreparation::NoCandidate
            }
            Err(error) => {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::scheduler(HostLocation::PreparePreemptedTransfer, &error)
                        .naming_lease(token.lease_id()),
                ));
            }
        };
        match transfer {
            TransferPreparation::NoCandidate => Ok(false),
            TransferPreparation::Ready(prepared) => {
                if !self.capacity_allows_transfer(token)? {
                    drop(order);
                    self.cleanup_token_inner(
                        token,
                        connection_id,
                        LeaseReleaseReason::Preempted,
                        None,
                        Some(_admission),
                    )?;
                    return Ok(true);
                }
                if self
                    .perform_transfer(prepared, LeaseDeviceEnd::HolderEnd)?
                    .is_none()
                {
                    // Workflow #475: the preempted lease lapsed under the work that outlasted it
                    // and its close is owed; the pre-emption ends it handing the device to no
                    // one, which makes the close, and the claim waits in the queue.
                    drop(order);
                    self.cleanup_token_inner(
                        token,
                        connection_id,
                        LeaseReleaseReason::Preempted,
                        None,
                        Some(_admission),
                    )?;
                }
                Ok(true)
            }
            TransferPreparation::Deferred => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::PreemptedTransferRemainedDestructive,
                    HostLocation::PreparePreemptedTransfer,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    fn commit_acquire(&self, preparation: LeasePreparation) -> Result<LeaseToken, ActionFailure> {
        let token = preparation.token().clone();
        let now = self.monotonic_ms().map_err(ActionFailure::poison)?;
        let mut scheduler =
            lock(&self.scheduler, HostLocation::CommitLease).map_err(ActionFailure::poison)?;
        if let Err(error) = scheduler.commit_acquire(preparation, now) {
            return Err(ActionFailure::scheduler(
                RuntimeHostError::scheduler(HostLocation::CommitLease, &error)
                    .naming_lease(token.lease_id()),
            ));
        }
        let protected = scheduler.protected_instance_ids(now);
        if let Err(error) = lock(&self.owner, HostLocation::UpdateOwnerFile)
            .and_then(|mut owner| owner.set_active_instances(protected))
        {
            let rollback = scheduler.rollback_lease(&token).err();
            let rollback_error = rollback
                .map(|rollback| {
                    RuntimeHostError::scheduler(HostLocation::RollbackLease, &rollback)
                        .naming_lease(token.lease_id())
                })
                .unwrap_or(error);
            self.note_key_holder(&scheduler, token.instance_id())
                .map_err(ActionFailure::poison)?;
            return Err(ActionFailure::poison(rollback_error));
        }
        // Workflow #387 D1c-H: direction ① learns the key's new holder under this lock.
        self.note_key_holder(&scheduler, token.instance_id())
            .map_err(ActionFailure::poison)?;
        Ok(token)
    }

    fn complete_explicit_release(
        &self,
        request_id: RequestId,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> Result<LeaseToken, ActionFailure> {
        {
            let mut scheduler = lock(&self.scheduler, ContractLocation::ReleaseLease)
                .map_err(ActionFailure::poison)?;
            scheduler
                .release(
                    request_id,
                    token,
                    connection_id,
                    self.monotonic_ms().map_err(ActionFailure::poison)?,
                )
                .map_err(|error| {
                    ActionFailure::scheduler(
                        RuntimeHostError::scheduler(ContractLocation::ReleaseLease, &error)
                            .naming_lease(token.lease_id()),
                    )
                })?;
            // Workflow #387 D1c-H: direction ① learns the key is free under this lock.
            self.note_key_holder(&scheduler, token.instance_id())
                .map_err(ActionFailure::poison)?;
        }
        self.persist_active_instances()
            .map_err(ActionFailure::poison)?;
        Ok(token.clone())
    }

    fn release_via_transfer(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        prepared: Box<PreparedLeaseTransfer>,
        run_links: Option<RuntimeRunLinks>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let mut links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        if let Some(run_links) = run_links {
            links = run_links.apply(links);
        }
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links.clone(),
            LeasePayloadDraft::transition_intent(
                EventAction::LeaseRelease,
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )?;
        self.perform_transfer(prepared, LeaseDeviceEnd::Keep)?;
        let released = self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::Performed,
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )?;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&released)),
            result: RuntimeResult::LeaseReleased {
                instance_id: token.instance_id(),
                lease_id: token.lease_id(),
            },
            failure_outcome: None,
        })
    }

    pub(super) fn cleanup_token(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
    ) -> RuntimeHostResult<()> {
        self.cleanup_token_inner(token, connection_id, reason, None, None)
    }

    /// The sole producer of a run-linked scheduled failure cleanup.
    ///
    /// Its fixed `BackendFailure` reason is intentionally not caller-selectable: the resulting
    /// full run chain is the bounded proof consumed by startup settlement recovery.
    ///
    /// Workflow #369 H-1 (review M-1): `trigger` is set only by the policy-run path. Its ladder
    /// is decided here, inside the lease end and before the release: an admitted ladder turns
    /// the end into a transfer of the key to the ladder's claim. Host package runs and
    /// `ensure_scheduled_policy_lease_released` pass `None`, so their failed end is an
    /// ordinary one that hands the key on through the queue.
    pub(super) fn cleanup_scheduled_failure_with_run_links(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        run_links: RuntimeRunLinks,
        trigger: Option<LadderTrigger>,
    ) -> RuntimeHostResult<()> {
        let Some(resolved) = self.cleanup_instance(token)? else {
            return Ok(());
        };
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            super::contained_task::ContainedTaskCheckpointPoint::FailedRunLeaseEnd,
            super::contained_task::ContainedTaskCheckpointIdentity::new(
                request.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )?;
        // The #670 tests (f) and (k) crash point: after a failed run's terminal, before its
        // lease end.
        #[cfg(test)]
        policy_crash_test_barrier("terminal_after_expiry");
        #[cfg(test)]
        policy_crash_test_barrier("run_over_budget");
        let instance_guard = self
            .instance_guard(token.instance_id())
            .map_err(|failure| *failure.error)?;
        let admission = self.lock_admission(&instance_guard, token.instance_id())?;
        let ladder = match trigger {
            Some(trigger) => self.ladder_at_lease_end(request, &resolved, trigger)?,
            None => None,
        };
        // `Some` after this: an admitted ladder that found no key to hand on, or one that waits
        // in the queue (Workflow #387 D1c: it waits for performance release, §3.7, or behind
        // another ladder, B3).
        let waiting = match ladder {
            Some(ladder) if !ladder.hands_off() => Some(ladder),
            Some(ladder) => match self.hand_off_to_ladder(
                token,
                connection_id,
                request,
                run_links,
                &resolved,
                ladder,
            )? {
                None => return Ok(()),
                Some(ladder) => Some(ladder),
            },
            None => None,
        };
        self.cleanup_token_guarded(
            token,
            connection_id,
            LeaseReleaseReason::BackendFailure,
            Some((request, run_links)),
            &resolved,
            &admission,
        )?;
        // No key to hand on (the lease already ended): the admitted ladder waits as a claim;
        // the guard's drop pumps it.
        match waiting {
            Some(ladder) => self.enqueue_ladder_claim(ladder),
            None => Ok(()),
        }
    }

    /// Workflow #369 H-1: turns a scheduled run's failed lease end into a transfer of the key
    /// to its admitted ladder. Under the queue-order lock: the ladder claim's own
    /// `lease.requested` and `scheduler.queued` (high, deadline `u64::MAX`, under the ladder's
    /// links; review L-2) and its registration, then the releaser's
    /// `lease.transition_intent`, the receiver's `lease.transition_intent`, `lease.transferred`
    /// and `lease.released` under the run's own links (C1, C9). The hand-off bypasses the queue
    /// and capacity (Q-3 (1), C13). The caller holds the admission guard. Returns the ladder
    /// back when there is no key to hand on (the lease already ended, a destructive step is
    /// open, or the gate closed since the admission), and (Workflow #475) when the run's lease
    /// owes the close its lapsed lease refused: the key goes to no one, the caller's lease end
    /// makes that close once, and the ladder then waits as a claim.
    fn hand_off_to_ladder(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        request: &ValidatedRuntimeRequest<'_>,
        run_links: RuntimeRunLinks,
        resolved: &RegisteredInstance,
        ladder: PendingRecoveryLadder,
    ) -> RuntimeHostResult<Option<PendingRecoveryLadder>> {
        let instance_id = token.instance_id();
        self.expire_queued_for_instance(instance_id)
            .map_err(|failure| *failure.error)?;
        // Workflow #475 (`contracts/read-session-resource-close.md`): the hand-over is the run's
        // own end of its lease, which may meet the lease lapsed before the sweep did; a run whose
        // lease lapsed before its end began has no end phase that #411 A64 takes (LEASE-GONE fix
        // round 1, V2: its end phase is marked `lapsed_before`, which `close_lease_lapsed` passes
        // over), so A64 does not take the refusal. As at a backend failure's end (#461), a close
        // the lapsed lease refuses is recorded once, fences this instance only and is owed
        // (`fence_expired_lease_close`).
        // Owed, from this end or from a close made under the lease before it (a failed input's),
        // the key is handed to no one: the ladder is returned, the caller's lease end
        // (`cleanup_token_guarded`, a backend failure's) makes the close once and clears the
        // entry, and the ladder then waits as a claim, granted by the queue after that close.
        self.end_lease_device_use(token, connection_id, LeaseDeviceEnd::HolderEnd)
            .map_err(|failure| *failure.error)?;
        if self.expired_close_owed(token)? {
            // Fix round 1, test only: a test tells this withheld hand-over from a ladder that
            // never reached it (one that waits in the queue ends the lease the same way).
            #[cfg(test)]
            self.ladder_hand_offs_withheld_for_test
                .fetch_add(1, Ordering::AcqRel);
            return Ok(Some(ladder));
        }
        let claim_request = ladder.claim().clone();
        // ISO-5a (#419, ISO-M row B24): an invalid claim of this instance's ladder is an invariant
        // of this instance's data: its boundary fences the instance, never the Runtime.
        let validated_claim = claim_request.validate().map_err(|_| {
            RuntimeHostError::instance_fault(
                HostCode::RecoveryLadderClaimRequestInvalid,
                HostLocation::HandOffToLadder,
                RuntimeErrorCode::RuntimeHalted,
                instance_id,
            )
        })?;
        let claim_connection =
            ConnectionId::new(STARTUP_PACKAGE_CONNECTION_VALUE).map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::BuildLadderConnection, &error)
            })?;
        let gate = self.routine_gate(instance_id)?;
        let order_lock = self
            .queue_order_lock(instance_id)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let prepared = lock(&self.scheduler, HostLocation::PrepareLadderHandOff)?.prepare_hand_off(
            token,
            connection_id,
            LeaseTransferReason::BackendFailure,
            ClaimRequest {
                request_id: claim_request.request_id(),
                instance_id,
                holder_id: ladder.holder_id(),
                connection_id: claim_connection,
                kind: ClaimKind::Ladder,
                priority: actingcommand_contract::LeasePriority::High,
                lease_ttl_ms: ladder.claim_ttl_ms(),
            },
            gate,
            self.monotonic_ms()?,
        );
        let prepared = match prepared {
            Ok(TransferPreparation::Ready(prepared)) => prepared,
            Ok(TransferPreparation::Deferred | TransferPreparation::NoCandidate)
            | Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch) => {
                return Ok(Some(ladder));
            }
            // ISO-5a (#419, ISO-M row B24): any other refusal of the hand-off that is not fatal
            // leaves the key where it is: the lease ends in the ordinary way and the admitted
            // ladder waits as a claim (`enqueue_ladder_claim`), as when no key is left to hand on.
            Err(error) if !error.is_fatal() => {
                return Ok(Some(ladder));
            }
            Err(error) => {
                return Err(RuntimeHostError::scheduler(
                    HostLocation::PrepareLadderHandOff,
                    &error,
                ));
            }
        };
        self.append_lease_requested(&validated_claim, resolved)
            .map_err(|failure| *failure.error)?;
        self.append_scheduler_queued_hand_off(&validated_claim, resolved)
            .map_err(|failure| *failure.error)?;
        #[cfg(test)]
        policy_crash_test_barrier("after_ladder_claim_queued_before_hand_off");
        let claim_request_id = validated_claim.request_id();
        self.register_queued_context(QueuedRequestContext {
            request: claim_request.clone(),
            instance: resolved.clone(),
            connection_id: claim_connection,
            grant: None,
        })
        .map_err(|failure| *failure.error)?;
        lock(&self.host_claim_work, HostLocation::RegisterHostClaimWork)?.insert(
            claim_request_id,
            HostClaimWork::RecoveryLadder(Box::new(ladder)),
        );
        self.cleanup_via_transfer(
            token,
            resolved,
            LeaseReleaseReason::BackendFailure,
            prepared,
            Some((request, run_links)),
        )?;
        Ok(None)
    }

    /// The ladder claim's `scheduler.queued` at a hand-off: high, first in line and with no
    /// deadline (Q-7), never requesting a preemption.
    fn append_scheduler_queued_hand_off(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
    ) -> Result<PersistedEvent, RequestFailure> {
        let links = self
            .events
            .request_links(request, Some(resolved.instance_id()), None, None);
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::queued(
                EventAction::ScheduleAdmit,
                actingcommand_contract::LeasePriority::High,
                1,
                actingcommand_scheduler::CLAIM_NO_DEADLINE_MONOTONIC_MS,
                false,
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )
    }

    // ---- Workflow #369 S6b: the explicit release of a held key that hands it to a claim ----

    /// Workflow #369 H-4, Q-3 (1) (S6b): the explicit release `request_id` of the held `token`
    /// that hands the key to `claim` on the way, bypassing the queue. A claim of a kind that
    /// takes today's admission checks passes them first (Q-2a). Then, under the instance's
    /// admission guard and queue-order lock: the claim's own `lease.requested` and
    /// `scheduler.queued` (high, no deadline, under its links), its context and payload, and the
    /// release's records with the transfer to the claim (`release_via_transfer`; the payload
    /// goes to the instance's worker with the key). Returns `false`, having handed nothing on,
    /// when there is no hand-off: a routine claim behind a closed gate, or a destructive step
    /// still open on the key. The caller then releases the key itself.
    pub(super) fn release_lease_to_claim(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        request_id: RequestId,
        token: &LeaseToken,
        connection_id: ConnectionId,
        claim: HostClaim<'_>,
        work: HostClaimWork,
    ) -> Result<bool, RequestFailure> {
        let validated_claim = claim.request.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::QueuedRequestContextInvalid,
                HostLocation::HandOffToClaim,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let resolved = self.validated_instance(request, token, connection_id)?;
        let instance_id = token.instance_id();
        if claim.kind.takes_admission_checks() {
            self.require_bound_endpoint(
                &resolved,
                self.events
                    .request_links(&validated_claim, Some(instance_id), None, None),
                EventAction::LeaseAcquire,
            )?;
            self.require_performance_control_lease(
                &validated_claim,
                &resolved,
                claim.instance_alias,
            )?;
        }
        let instance_guard = self.instance_guard(instance_id)?;
        let _admission = self.lock_admission(&instance_guard, instance_id)?;
        self.expire_queued_for_instance(instance_id)?;
        // #503 HALT-1: as at `release_lease`.
        self.end_lease_device_use(token, connection_id, LeaseDeviceEnd::Release)?;
        let gate = self.routine_gate(instance_id)?;
        let order_lock = self.queue_order_lock(instance_id)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let prepared = lock(&self.scheduler, HostLocation::PrepareClaimHandOff)?
            .prepare_release_hand_off(
                token,
                connection_id,
                request_id,
                ClaimRequest {
                    request_id: validated_claim.request_id(),
                    instance_id,
                    holder_id: claim.holder_id,
                    connection_id: claim.connection_id,
                    kind: claim.kind,
                    priority: claim.priority,
                    lease_ttl_ms: claim.lease_ttl_ms,
                },
                gate,
                self.monotonic_ms()?,
            )
            .map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                    HostLocation::PrepareClaimHandOff,
                    &error,
                ))
            })?;
        let TransferPreparation::Ready(prepared) = prepared else {
            return Ok(false);
        };
        self.append_lease_requested(&validated_claim, &resolved)?;
        self.append_scheduler_queued_hand_off(&validated_claim, &resolved)?;
        self.register_queued_context(QueuedRequestContext {
            request: claim.request.clone(),
            instance: resolved.clone(),
            connection_id: claim.connection_id,
            grant: None,
        })?;
        lock(&self.host_claim_work, HostLocation::RegisterHostClaimWork)?
            .insert(validated_claim.request_id(), work);
        self.append_scheduler_admitted_for_token(request, token, resolved.audit_endpoint())?;
        self.release_via_transfer(request, token, &resolved, prepared, None)?;
        Ok(true)
    }

    // ---- end Workflow #369 S6b ----

    pub(super) fn cleanup_token_inner(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
        request_links: Option<(&ValidatedRuntimeRequest<'_>, RuntimeRunLinks)>,
        admission: Option<&MutexGuard<'_, ()>>,
    ) -> RuntimeHostResult<()> {
        let Some(resolved) = self.cleanup_instance(token)? else {
            return Ok(());
        };
        let instance_guard = self
            .instance_guard(token.instance_id())
            .map_err(|failure| *failure.error)?;
        let owned_admission;
        let admission = match admission {
            Some(admission) => admission,
            None => {
                owned_admission = self.lock_admission(&instance_guard, token.instance_id())?;
                &*owned_admission
            }
        };
        self.cleanup_token_guarded(
            token,
            connection_id,
            reason,
            request_links,
            &resolved,
            admission,
        )
    }

    /// Workflow #369 Q-8: the sweep's cleanup of a lapsed lease takes the admission guard only
    /// with `try_lock`; while the holder is inside a device step it is retried at the next tick.
    /// Returns whether the lease was cleaned up.
    fn cleanup_expired_if_guard_free(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<bool> {
        self.cleanup_expired_token(token, connection_id, false)
    }

    /// The sweep never waits. A returning owner, on its own connection after its
    /// last device step, can join an expiry already in progress as an explicit
    /// release would. Both paths recheck the exact token under the same guard.
    pub(super) fn cleanup_expired_token(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        returning: bool,
    ) -> RuntimeHostResult<bool> {
        let Some(resolved) = self.cleanup_instance(token)? else {
            return Ok(true);
        };
        let instance_guard = self
            .instance_guard(token.instance_id())
            .map_err(|failure| *failure.error)?;
        let admission = if returning {
            self.lock_admission(&instance_guard, token.instance_id())?
        } else if let Some(guard) = self.try_lock_admission(&instance_guard, token.instance_id())? {
            guard
        } else {
            return Ok(false);
        };
        // Workflow #458 fix round 1: a holder's own end (a disconnect) that took the guard between
        // the scan and here has ended the lease already; nothing of it is left to expire, and the
        // next scan no longer lists it.
        if !lock(&self.scheduler, HostLocation::CheckCleanupLease)?
            .active_tokens()
            .into_iter()
            .any(|active| active == *token)
        {
            return Ok(false);
        }
        // ISO-5a (#419, ISO-M row B02): a write still in flight on the lease (an input writes
        // without the admission guard) is a device step too: the expiry closes nothing under it
        // and is retried at the next tick, once per tick and without a record, until the write
        // has returned.
        if self.lease_step_active(token)? {
            return Ok(false);
        }
        self.cleanup_token_guarded(
            token,
            connection_id,
            LeaseReleaseReason::Expired,
            None,
            &resolved,
            &admission,
        )?;
        // #411 A64 (ruling C-43): an expiry of the lease of a run in its end phase whose close
        // met the lapsed lease left the session open; with the lease ended, it is closed now.
        self.close_lapsed_run_session_guarded(token, &admission)?;
        Ok(true)
    }

    /// The registered instance a cleanup acts on; `None` when the instance and the lease are
    /// both gone.
    fn cleanup_instance(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<RegisteredInstance>> {
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&token.instance_id())
        .cloned();
        if resolved.is_some() {
            return Ok(resolved);
        }
        let active = lock(&self.scheduler, HostLocation::CheckCleanupLease)?
            .active_tokens()
            .into_iter()
            .any(|active| active == *token);
        if active {
            return Err(RuntimeHostError::fatal(
                HostCode::ActiveLeaseInstanceMissing,
                HostLocation::CleanupRuntimeConnection,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(None)
    }

    /// A lease end under the instance's admission guard (`admission`): [`Self::end_lease_ordered`],
    /// then, Workflow #437 MAPP-1d (`contracts/device-group.md`, "Device-level actions", row 7),
    /// for the lease of a run of a member of a device group of several whose close met the lapsed
    /// lease (`lapsed_close_owed_in_group`; that end handed the device to no one), the member's
    /// session closed under a session close ahead (`close_lapsed_run_session_guarded`), still
    /// under the guard, so no other member's lease begins while it is open: the claim that waits
    /// first is granted afterwards, in its place, by the queue's own grant when the guard's holder
    /// lets it go. Nothing of this is reached by an instance alone on its device. Workflow #458:
    /// then, for a lease whose close at its expiry met the lapsed lease
    /// (`fence_expired_lease_close`; that end handed the device to no one, whatever instance it
    /// serves), the instance's session, closed still under the guard under a session close ahead
    /// (`close_expired_lease_session_guarded`), before the claim that waits first is granted;
    /// Workflow #461: so for a lease whose close a disconnect or a backend failure's end met
    /// lapsed, or whose failed input's close met it (`finish_input_failure`); nothing is owed for
    /// any other lease end.
    fn cleanup_token_guarded(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
        request_links: Option<(&ValidatedRuntimeRequest<'_>, RuntimeRunLinks)>,
        resolved: &RegisteredInstance,
        admission: &MutexGuard<'_, ()>,
    ) -> RuntimeHostResult<()> {
        self.end_lease_ordered(token, connection_id, reason, request_links, resolved)?;
        if self.lapsed_close_owed_in_group(token)? {
            self.close_lapsed_run_session_guarded(token, admission)?;
        }
        self.close_expired_lease_session_guarded(token, admission)
    }

    /// A lease end under the instance's admission guard. Every end except `HostShutdown` hands
    /// the key on (Workflow #369 Q-4): a disconnect, an expiry and a backend failure transfer to
    /// the first eligible entry (with the run's links on the releaser's records, C1, C9); any
    /// other end releases and the guard's drop pumps. `HostShutdown` cancels the queue. Workflow
    /// #437 MAPP-1d: the lease of a run of a member of a device group of several whose close met
    /// the lapsed lease hands the key on to no one; it is released (or expires) as an end that
    /// names no transfer, and its caller closes the member's session first.
    fn end_lease_ordered(
        &self,
        token: &LeaseToken,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
        request_links: Option<(&ValidatedRuntimeRequest<'_>, RuntimeRunLinks)>,
        resolved: &RegisteredInstance,
    ) -> RuntimeHostResult<()> {
        self.expire_queued_for_instance(token.instance_id())
            .map_err(|failure| *failure.error)?;
        // Workflow #191 H: every lease end keeps the instance's session, a HostShutdown too (the
        // Host close's second pass closes it under a dedicated close lease). Workflow #461: a
        // client's disconnect and a backend failure's end are the holder's own end, which may
        // meet its lease lapsed before the sweep did; a close that lapsed lease refuses is then
        // owed as at the expiry, and made below once the lease has ended (`cleanup_token_guarded`).
        // Workflow #475: so a pre-emption's end of the lease it took (`promote_idle_preemption`,
        // `transfer_preempted_while_guarded`).
        let end = match reason {
            LeaseReleaseReason::Expired => LeaseDeviceEnd::Expiry,
            LeaseReleaseReason::Disconnect
            | LeaseReleaseReason::BackendFailure
            | LeaseReleaseReason::Preempted => LeaseDeviceEnd::HolderEnd,
            LeaseReleaseReason::Explicit
            | LeaseReleaseReason::HostShutdown
            | LeaseReleaseReason::InstancePaused
            | LeaseReleaseReason::ConnectionPrepared
            | LeaseReleaseReason::SessionClosed => LeaseDeviceEnd::Keep,
        };
        self.end_lease_device_use(token, connection_id, end)
            .map_err(|failure| *failure.error)?;
        let transfer_reason = match reason {
            LeaseReleaseReason::Disconnect => Some(LeaseTransferReason::Disconnect),
            LeaseReleaseReason::Expired => Some(LeaseTransferReason::Expired),
            LeaseReleaseReason::BackendFailure => Some(LeaseTransferReason::BackendFailure),
            LeaseReleaseReason::Explicit
            | LeaseReleaseReason::Preempted
            | LeaseReleaseReason::HostShutdown
            | LeaseReleaseReason::InstancePaused
            | LeaseReleaseReason::ConnectionPrepared
            | LeaseReleaseReason::SessionClosed => None,
        };
        // Workflow #437 MAPP-1d: no hand-over while a member of several owes its lapsed close;
        // Workflow #458: nor while any instance owes the close its expiry's lapsed lease refused
        // (fix round 1: an instance alone too, whose transfer would close again under the lapsed
        // lease); Workflow #461: nor at a holder's own end that owes it; Workflow #475: nor for a
        // close the lease owes from a close under it made earlier (a switch, an application
        // command's preparation, a pre-emption's hand-over, a failed run's hand-over to its
        // ladder).
        let transfer_reason =
            if self.lapsed_close_owed_in_group(token)? || self.expired_close_owed(token)? {
                None
            } else {
                transfer_reason
            };
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate.
        let gates = self.device_gates(token.instance_id())?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self
            .queue_order_lock(token.instance_id())
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        if let Some(transfer_reason) = transfer_reason {
            let transfer = lock(&self.scheduler, HostLocation::PrepareCleanupTransfer)?
                .prepare_transfer_gated(
                    token,
                    connection_id,
                    transfer_reason,
                    None,
                    gate,
                    self.monotonic_ms()?,
                );
            let transfer = match transfer {
                Ok(transfer) => transfer,
                // A backend-failure cleanup may meet a lease that already ended (it lapsed, or an
                // earlier cleanup released it): there is no key to hand on, and the release
                // below records the lease as already removed, as before #369.
                Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch)
                    if reason == LeaseReleaseReason::BackendFailure =>
                {
                    TransferPreparation::NoCandidate
                }
                Err(error) => {
                    return Err(RuntimeHostError::scheduler(
                        HostLocation::PrepareCleanupTransfer,
                        &error,
                    )
                    .naming_lease(token.lease_id()));
                }
            };
            match transfer {
                TransferPreparation::Ready(prepared) => {
                    if !waits_for_business_capacity(prepared.to_kind())
                        || self.capacity_allows_transfer(token)?
                    {
                        self.cleanup_via_transfer(
                            token,
                            resolved,
                            reason,
                            prepared,
                            request_links,
                        )?;
                        return Ok(());
                    }
                }
                TransferPreparation::Deferred if reason == LeaseReleaseReason::Expired => {
                    return Ok(());
                }
                TransferPreparation::Deferred => {
                    return Err(RuntimeHostError::fatal(
                        HostCode::CleanupTransferRemainedDestructive,
                        HostLocation::PrepareCleanupTransfer,
                        RuntimeErrorCode::RuntimeHalted,
                    ));
                }
                TransferPreparation::NoCandidate => {}
            }
        }
        if reason == LeaseReleaseReason::HostShutdown {
            self.cancel_instance_queue(token.instance_id(), DiagnosticCode::LeaseQueueDisconnected)
                .map_err(|failure| *failure.error)?;
        }
        let action_id = self.events.action_id()?;
        let links = match request_links {
            Some((request, run_links)) => run_links.apply(self.events.request_links(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                Some(action_id),
            )),
            None => self.events.synthetic_links(token, action_id)?,
        };
        let target = if reason == LeaseReleaseReason::Expired {
            LeaseTransitionTarget::Expired
        } else {
            LeaseTransitionTarget::Released
        };
        let action = if reason == LeaseReleaseReason::Expired {
            EventAction::LeaseExpire
        } else {
            EventAction::LeaseRelease
        };
        let intent = self
            .lease_intent(action, links.clone(), resolved.audit_endpoint())
            .map_err(|failure| *failure.error)?;
        let plan = CriticalEventPlan::new(CriticalOperation::LeaseTransition(target), intent)
            .map_err(|_| critical_plan_error())?;
        let endpoint = resolved.audit_endpoint.clone();
        let outcome_links = links.clone();
        let failure_links = links;
        // Workflow #383 AO-7: the committed `lease.released` or `lease.expired` wakes the
        // policy driver.
        let result = execute_critical(
            &self.policy_waking_ledger(),
            self.events.fingerprinter(),
            plan,
            || {
                let released = {
                    let mut scheduler =
                        match lock(&self.scheduler, HostLocation::CleanupRuntimeLease) {
                            Ok(scheduler) => scheduler,
                            Err(error) => {
                                return CriticalActionReport::Failed {
                                    error: ActionFailure::poison(error),
                                    effect: EffectDisposition::Indeterminate,
                                };
                            }
                        };
                    let outcome = if reason == LeaseReleaseReason::Expired {
                        let now = match self.monotonic_ms() {
                            Ok(now) => now,
                            Err(error) => {
                                return CriticalActionReport::Failed {
                                    error: ActionFailure::poison(error),
                                    effect: EffectDisposition::Indeterminate,
                                };
                            }
                        };
                        scheduler.expire_token(token, now)
                    } else {
                        scheduler.release_owned(token, connection_id, reason)
                    };
                    // Workflow #387 D1c-H: direction ① learns the key's holder under this lock.
                    if let Err(error) = self.note_key_holder(&scheduler, token.instance_id()) {
                        return CriticalActionReport::Failed {
                            error: ActionFailure::poison(error),
                            effect: EffectDisposition::Indeterminate,
                        };
                    }
                    outcome
                };
                match released {
                    Ok(_) => match self.persist_active_instances() {
                        Ok(()) => CriticalActionReport::Succeeded {
                            value: token.clone(),
                            effect: DefiniteEffectDisposition::Performed,
                        },
                        Err(error) => CriticalActionReport::Failed {
                            effect: EffectDisposition::Indeterminate,
                            error: ActionFailure::poison(error),
                        },
                    },
                    Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch) => {
                        let already_removed =
                            lock(&self.scheduler, HostLocation::CheckSchedulerCleanup).map(
                                |scheduler| {
                                    !scheduler
                                        .active_tokens()
                                        .into_iter()
                                        .any(|active| active == *token)
                                },
                            );
                        match already_removed {
                            Ok(true) => CriticalActionReport::Succeeded {
                                value: token.clone(),
                                effect: DefiniteEffectDisposition::NotPerformed,
                            },
                            // ISO-5a (#419, ISO-M row B23): the scheduler refused the end of a
                            // lease it still holds, an invariant of this one lease: the failure
                            // is this instance's (its boundary fences it), and nothing latches
                            // here.
                            Ok(false) => CriticalActionReport::Failed {
                                error: ActionFailure {
                                    poison_runtime: false,
                                    ..ActionFailure::poison(RuntimeHostError::instance_fault(
                                        HostCode::SchedulerCleanupStateMismatch,
                                        HostLocation::CleanupRuntimeLease,
                                        RuntimeErrorCode::RuntimeHalted,
                                        token.instance_id(),
                                    ))
                                },
                                effect: EffectDisposition::Indeterminate,
                            },
                            Err(error) => CriticalActionReport::Failed {
                                error: ActionFailure::poison(error),
                                effect: EffectDisposition::Indeterminate,
                            },
                        }
                    }
                    Err(error) => CriticalActionReport::Failed {
                        error: ActionFailure::scheduler(
                            RuntimeHostError::scheduler(HostLocation::CleanupRuntimeLease, &error)
                                .naming_lease(token.lease_id()),
                        ),
                        effect: EffectDisposition::NotPerformed,
                    },
                }
            },
            |_, effect| {
                self.lease_outcome_draft(
                    EventSeverity::Info,
                    outcome_links,
                    if reason == LeaseReleaseReason::Expired {
                        LeasePayloadDraft::expired(action, effect.into(), audit_endpoint(&endpoint))
                    } else {
                        LeasePayloadDraft::released(
                            action,
                            effect.into(),
                            audit_endpoint(&endpoint),
                        )
                    },
                )
            },
            |error, effect| {
                self.lease_failure_draft(failure_links, action, error.diagnostic, effect, &endpoint)
            },
        );
        match result {
            Ok(_) => Ok(()),
            Err(CriticalExecutionError::Action { error, outcome, .. }) => {
                let _ = error
                    .error
                    .diagnostics()
                    .recorded_event()
                    .set(*outcome.event_id());
                if error.poison_runtime {
                    self.fatal.mark(error.error.clone())?;
                }
                Err(error.error)
            }
            Err(error) => {
                let error = critical_execution_error(&error);
                self.fatal.mark(error.clone())?;
                Err(error)
            }
        }
    }

    fn cleanup_via_transfer(
        &self,
        token: &LeaseToken,
        resolved: &RegisteredInstance,
        reason: LeaseReleaseReason,
        prepared: Box<PreparedLeaseTransfer>,
        request_links: Option<(&ValidatedRuntimeRequest<'_>, RuntimeRunLinks)>,
    ) -> RuntimeHostResult<()> {
        let action_id = self.events.action_id()?;
        let links = match request_links {
            Some((request, run_links)) => run_links.apply(self.events.request_links(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                Some(action_id),
            )),
            None => self.events.synthetic_links(token, action_id)?,
        };
        let action = if reason == LeaseReleaseReason::Expired {
            EventAction::LeaseExpire
        } else {
            EventAction::LeaseRelease
        };
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links.clone(),
            LeasePayloadDraft::transition_intent(action, audit_endpoint(resolved.audit_endpoint())),
        )
        .map_err(|failure| *failure.error)?;
        self.perform_transfer(prepared, LeaseDeviceEnd::Keep)
            .map_err(|failure| *failure.error)?;
        #[cfg(test)]
        policy_crash_test_barrier("after_lease_transfer_before_release");
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            if reason == LeaseReleaseReason::Expired {
                LeasePayloadDraft::expired(
                    action,
                    EffectDisposition::Performed,
                    audit_endpoint(resolved.audit_endpoint()),
                )
            } else {
                LeasePayloadDraft::released(
                    action,
                    EffectDisposition::Performed,
                    audit_endpoint(resolved.audit_endpoint()),
                )
            },
        )
        .map_err(|failure| *failure.error)?;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn durable_lease_expiry_terminal_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<TerminalEvent>> {
        let through_sequence = self.ledger.latest_sequence().map_err(|_| {
            ledger_error(crate::codes::test_spellings::TestLocation::ReadTestLeaseExpiryPosition)
        })?;
        let mut selected_terminal = None;
        for event_type in [EventType::LeaseExpired, EventType::LeaseReleased] {
            let events = self
                .ledger
                .query_page(
                    EventQuery {
                        to_sequence: Some(through_sequence),
                        event_type: Some(event_type),
                        instance_id: Some(token.instance_id()),
                        lease_id: Some(token.lease_id()),
                        ..EventQuery::default()
                    },
                    0,
                    through_sequence,
                    2,
                )
                .map_err(|_| {
                    ledger_error(
                        crate::codes::test_spellings::TestLocation::ReadTestLeaseExpiryTerminal,
                    )
                })?;
            let event = match events.as_slice() {
                [] => None,
                [event] => Some(terminal(event)),
                _ => {
                    return Err(RuntimeHostError::fatal(
                        crate::codes::test_spellings::TestCode::TestLeaseExpiryTerminalNotUnique,
                        crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                        RuntimeErrorCode::RuntimeHalted,
                    ));
                }
            };
            // LeaseExpired is the exact scan result. LeaseReleased is the permitted fallback
            // for an already-cleaned token and must not replace a durable expiry on replay.
            selected_terminal = selected_terminal.or(event);
        }
        Ok(selected_terminal)
    }

    #[cfg(test)]
    fn active_lease_token_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<LeaseToken>> {
        lock(
            &self.scheduler,
            crate::codes::test_spellings::TestLocation::ReadTestLeaseExpiryToken,
        )
        .map(|scheduler| {
            scheduler.active_tokens().into_iter().find(|active| {
                active.instance_id() == token.instance_id() && active.lease_id() == token.lease_id()
            })
        })
    }

    #[cfg(test)]
    pub(super) fn record_completed_lease_expiry_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<TerminalEvent> {
        let terminal = self
            .durable_lease_expiry_terminal_for_test(token)?
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTerminalMissing,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        if self.active_lease_token_for_test(token)?.is_some() {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenCleanupIncomplete,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        let mut checkpoints = lock(
            &self.lease_expiry_test_checkpoints,
            crate::codes::test_spellings::TestLocation::RecordTestLeaseExpiryCheckpoint,
        )?;
        if checkpoints
            .iter()
            .any(|checkpoint| checkpoint.token == *token)
        {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointDuplicate,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        if checkpoints
            .iter()
            .any(|checkpoint| checkpoint.terminal == terminal)
        {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointInconsistent,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        checkpoints.push(LeaseExpiryTestCheckpoint {
            token: token.clone(),
            terminal,
        });
        Ok(terminal)
    }

    #[cfg(test)]
    pub(super) fn replay_lease_expiry_checkpoint_for_test(
        &self,
        token: &LeaseToken,
    ) -> RuntimeHostResult<Option<TerminalEvent>> {
        let checkpoint = {
            let checkpoints = lock(
                &self.lease_expiry_test_checkpoints,
                crate::codes::test_spellings::TestLocation::ReadTestLeaseExpiryCheckpoint,
            )?;
            let mut candidates = checkpoints.iter().filter(|checkpoint| {
                lease_token_identity_match_count(&checkpoint.token, token) >= 4
            });
            let Some(checkpoint) = candidates.next() else {
                return Ok(None);
            };
            if candidates.next().is_some() {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointDuplicate,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            if checkpoint.token != *token {
                return Err(RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryTokenIdentityMismatch,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                ));
            }
            checkpoint.clone()
        };
        let durable_terminal = self
            .durable_lease_expiry_terminal_for_test(&checkpoint.token)?
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointMissing,
                    crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
        if durable_terminal != checkpoint.terminal {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryCheckpointInconsistent,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        if self
            .active_lease_token_for_test(&checkpoint.token)?
            .is_some()
        {
            return Err(RuntimeHostError::fatal(
                crate::codes::test_spellings::TestCode::TestLeaseExpiryTerminalTokenStillActive,
                crate::codes::test_spellings::TestLocation::ExpireLeaseOnceForTest,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
        Ok(Some(checkpoint.terminal))
    }

    pub(super) fn expire_due_leases(&self) -> RuntimeHostResult<()> {
        #[cfg(test)]
        let _scan = lock(
            &self.lease_expiry_scan_test_gate,
            crate::codes::test_spellings::TestLocation::SerializeTestLeaseExpiryScan,
        )?;
        self.expire_all_queued_runtime()?;
        let now = self.monotonic_ms()?;
        let (due, cooldowns_cleared) = {
            let mut scheduler = lock(&self.scheduler, HostLocation::ScanExpiredLeases)?;
            let due = scheduler.due_tokens(now);
            let cooldowns_cleared = scheduler.clear_elapsed_cooldowns(now);
            (due, cooldowns_cleared)
        };
        if cooldowns_cleared {
            self.persist_active_instances()?;
        }
        for token in due {
            // #411 A64 (ruling C-43): a run in its end phase keeps its lease until its end grace
            // ends. LEASE-GONE (the coordinator's ruling of 12-10, G1): a run still running under
            // it keeps it until its host deadline plus that grace; the scheduler's expiry itself is
            // unchanged, only this sweep waits.
            if self.run_keeps_lease(&token, now)? {
                continue;
            }
            let connection_id = {
                let scheduler = lock(&self.scheduler, HostLocation::ReadLeaseConnection)?;
                match scheduler.connection_for_token(&token) {
                    Ok(connection_id) => connection_id,
                    // Workflow #458 fix rounds 1 and 2: a holder's own end ended the lease since
                    // the scan, so the scheduler holds the token no more; nothing of it is left to
                    // expire. A token it still holds whose connection it cannot read is an error,
                    // which the sweep makes fatal, never a lease skipped at every tick.
                    Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch)
                        if !scheduler
                            .active_tokens()
                            .into_iter()
                            .any(|active| active == token) =>
                    {
                        continue;
                    }
                    Err(error) => {
                        return Err(RuntimeHostError::scheduler(
                            HostLocation::ReadLeaseConnection,
                            &error,
                        ));
                    }
                }
            };
            if !self.cleanup_expired_if_guard_free(&token, connection_id)? {
                continue;
            }
            #[cfg(test)]
            self.record_completed_lease_expiry_for_test(&token)?;
        }
        self.pump_all()
    }

    pub(super) fn expire_instance_if_due(
        &self,
        instance_id: InstanceId,
        admission: Option<&MutexGuard<'_, ()>>,
    ) -> Result<(), RequestFailure> {
        let now = self
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        let due = lock(&self.scheduler, HostLocation::ScanInstanceExpiry)?
            .due_tokens(now)
            .into_iter()
            .find(|token| token.instance_id() == instance_id);
        if let Some(token) = due {
            // #411 A64 (ruling C-43): a run in its end phase keeps its lease until its end grace
            // ends; LEASE-GONE (G1): a run still running under it, until its host deadline plus
            // that grace. The acquisition then finds the instance held, as while the run runs.
            if self
                .run_keeps_lease(&token, now)
                .map_err(RequestFailure::poison_without_terminal)?
            {
                return Ok(());
            }
            let connection_id = lock(&self.scheduler, HostLocation::ReadLeaseConnection)?
                .connection_for_token(&token)
                .map_err(|error| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                        HostLocation::ReadLeaseConnection,
                        &error,
                    ))
                })?;
            // ISO-5a (#419, ISO-M row B16): an expiry end that fails without being fatal (a
            // scheduler refusal of the lapsed lease's end) denies only the acquire that met it,
            // and the lease sweep ends the lease later; a fatal one poisons as before, and its
            // boundary contains it.
            self.cleanup_token_inner(
                &token,
                connection_id,
                LeaseReleaseReason::Expired,
                None,
                admission,
            )
            .map_err(|error| {
                if error.is_fatal() {
                    RequestFailure::poison_without_terminal(error)
                } else {
                    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                }
            })?;
        }
        Ok(())
    }

    pub(super) fn cleanup_connection(
        &self,
        connection_id: ConnectionId,
        reason: LeaseReleaseReason,
    ) -> RuntimeHostResult<()> {
        // The console's live view, S2: each view the connection opened ends `connection_closed`
        // first; it cannot fail and takes none of the locks below.
        self.end_live_views_of_connection(connection_id);
        self.forget_live_controls(connection_id)?;
        // Workflow #389 U-2: the connection's channel binding leaves with it.
        self.forget_connection_channel(connection_id)?;
        // Workflow #191 ps2: a closed connection sends no further reset.
        self.forget_client_resets(connection_id)?;
        let queued_instances = lock(&self.scheduler, HostLocation::ListConnectionQueues)?
            .queued_instance_ids_for_connection(connection_id);
        for instance_id in queued_instances {
            let order_lock = self
                .queue_order_lock(instance_id)
                .map_err(|failure| *failure.error)?;
            let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
            let removed = lock(&self.scheduler, HostLocation::CleanupConnectionQueues)?
                .remove_queued_for_connection_on_instance(instance_id, connection_id)
                .map_err(|error| {
                    RuntimeHostError::scheduler(HostLocation::CleanupConnectionQueues, &error)
                })?;
            for cancelled in removed {
                let context = self
                    .take_queued_context(&cancelled)
                    .map_err(|failure| *failure.error)?;
                self.append_queue_terminal(&context, DiagnosticCode::LeaseQueueDisconnected)
                    .map_err(|failure| *failure.error)?;
            }
            drop(order);
            self.pump(instance_id)?;
        }
        let tokens = lock(&self.scheduler, HostLocation::ListConnectionLeases)?
            .tokens_for_connection(connection_id);
        let mut failure = None;
        for token in tokens {
            if self.fatal.current()?.is_some() {
                break;
            }
            self.record_lifecycle_result(
                RuntimeLifecycleFailureStage::ConnectionCleanup,
                &mut failure,
                self.cleanup_token(&token, connection_id, reason),
            );
        }
        failure.map_or(Ok(()), Err)
    }

    pub(super) fn resolve_instance(
        &self,
        instance_alias: &str,
    ) -> Result<RegisteredInstance, RequestFailure> {
        // The identity check runs under the registry lock so an endpoint rebinding is never
        // observed half-applied.
        let registry = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?;
        let registered = registry
            .values()
            .find(|instance| instance.instance_alias == instance_alias)
            .ok_or_else(|| {
                RequestFailure::request(
                    RuntimeHostError::request(
                        RuntimeErrorCode::InstanceUnknown,
                        HostLocation::ResolveRuntimeInstance,
                        RuntimeErrorCode::InstanceUnknown,
                    ),
                    RuntimeReceiptState::Denied,
                    None,
                )
            })?;
        self.resolve_registered_backend(registered)?;
        Ok(registered.clone())
    }

    pub(super) fn resolve_registered_backend(
        &self,
        registered: &RegisteredInstance,
    ) -> Result<crate::ResolvedExecutionInstance, RequestFailure> {
        let resolved = self
            .execution()?
            .resolve(&registered.instance_alias)
            .map_err(|error| {
                if error.code().as_str()
                    == actingcommand_execution_kernel::ExecutionKernelCode::ExecutionInstanceUnknown
                        .as_str()
                {
                    RequestFailure::request(
                        RuntimeHostError::request(
                            RuntimeErrorCode::InstanceUnknown,
                            HostLocation::ResolveRuntimeInstance,
                            RuntimeErrorCode::InstanceUnknown,
                        ),
                        RuntimeReceiptState::Denied,
                        None,
                    )
                } else {
                    RequestFailure::poison_without_terminal(RuntimeHostError::execution(
                        HostLocation::ResolveRuntimeInstance,
                        &error,
                    ))
                }
            })?;
        if resolved.instance_id() != registered.instance_id
            || resolved.audit_endpoint() != registered.audit_endpoint
            || resolved.provenance() != registered.provenance
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::RuntimeInstanceIdentityMismatch,
                    HostLocation::ResolveRuntimeInstance,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        Ok(resolved)
    }

    pub(super) fn require_physical_instance_alias(
        &self,
        instance_alias: &str,
    ) -> Result<(), RequestFailure> {
        let instance = self.resolve_instance(instance_alias)?;
        self.require_physical_provenance(&instance)
    }

    pub(super) fn require_physical_instance_id(
        &self,
        instance_id: InstanceId,
    ) -> Result<(), RequestFailure> {
        let instance = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .cloned()
        .ok_or_else(|| {
            RequestFailure::request(
                RuntimeHostError::request(
                    RuntimeErrorCode::InstanceUnknown,
                    HostLocation::RequirePhysicalExecutionBackend,
                    RuntimeErrorCode::InstanceUnknown,
                ),
                RuntimeReceiptState::Denied,
                None,
            )
        })?;
        self.require_physical_provenance(&instance)
    }

    fn require_physical_provenance(
        &self,
        instance: &RegisteredInstance,
    ) -> Result<(), RequestFailure> {
        if instance.provenance() == ExecutionBackendProvenance::PhysicalDevice {
            return Ok(());
        }
        Err(RequestFailure::request(
            RuntimeHostError::request(
                HostCode::FixtureExecutionScopeForbidden,
                HostLocation::RequirePhysicalExecutionBackend,
                RuntimeErrorCode::InvalidRequest,
            ),
            RuntimeReceiptState::Denied,
            None,
        ))
    }

    /// Refuses a request that would open a device session on a discovery-bound instance whose
    /// ADB endpoint is still pending (the emulator is stopped): `command.rejected` plus the
    /// `runtime.failed` record naming the alias, host code `instance_not_running`, denied.
    pub(super) fn require_bound_endpoint(
        &self,
        instance: &RegisteredInstance,
        links: EventLinksDraft,
        action: EventAction,
    ) -> Result<(), RequestFailure> {
        let Err(error) = instance_not_running(instance) else {
            return Ok(());
        };
        let rejected = self.append_event(
            EventSeverity::Error,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links.clone(),
            CommandPayloadDraft::rejected(
                action,
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                AuditInput::new(),
            ),
        )?;
        self.record_required_failure(&error, &rejected, links)
            .map_err(RequestFailure::poison_without_terminal)?;
        Err(RequestFailure::request(
            error,
            RuntimeReceiptState::Denied,
            Some(terminal(&rejected)),
        ))
    }

    /// Workflow #479 F-2 fix round 1: [`device_system_refusal`] of the registered instance
    /// `instance_alias`; `None` for every other instance (an alias not registered meets its own
    /// refusal where it is resolved). Only a registry that cannot be read is the error.
    pub(super) fn device_system_refusal_of(
        &self,
        instance_alias: &str,
        operation: DeviceOperation,
        location: impl Into<Location>,
    ) -> Result<Option<RuntimeHostError>, RequestFailure> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .values()
        .find(|instance| instance.instance_alias == instance_alias)
        .and_then(|instance| device_system_refusal(instance, operation, location)))
    }

    /// Workflow #479 F-2 fix round 1: [`Self::device_system_refusal_of`] as the denial of the
    /// request that asked `operation` of `instance_alias`, nothing recorded; `Ok` for every other
    /// instance.
    pub(super) fn refuse_device_system_without_backend(
        &self,
        instance_alias: &str,
        operation: DeviceOperation,
        location: impl Into<Location>,
    ) -> Result<(), RequestFailure> {
        match self.device_system_refusal_of(instance_alias, operation, location)? {
            Some(refused) => Err(RequestFailure::request(
                refused,
                RuntimeReceiptState::Denied,
                None,
            )),
            None => Ok(()),
        }
    }

    /// The admission guard of `instance_id`'s device. Workflow #437 MAPP-1b
    /// (`contracts/device-group.md`, "One queue, one worker, one lease per device"): keyed by the
    /// device key, so a device step of one member of a device group never meets a keyless
    /// observation of another; an instance alone on its device keys its own id, as before.
    pub(super) fn instance_guard(
        &self,
        instance_id: InstanceId,
    ) -> Result<Arc<Mutex<()>>, RequestFailure> {
        let device = self.device_key(instance_id);
        let mut guards = lock(&self.admission_guards, HostLocation::ReadInstanceAdmission)?;
        Ok(Arc::clone(
            guards
                .entry(device)
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        ))
    }

    fn persist_active_instances(&self) -> RuntimeHostResult<()> {
        let now = self.monotonic_ms()?;
        let instances =
            lock(&self.scheduler, HostLocation::ReadActiveInstances)?.protected_instance_ids(now);
        lock(&self.owner, HostLocation::UpdateOwnerFile)?.set_active_instances(instances)
    }

    fn append_lease_requested(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
    ) -> Result<PersistedEvent, RequestFailure> {
        let links = self
            .events
            .request_links(request, Some(resolved.instance_id()), None, None);
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            LeasePayloadDraft::requested(
                EventAction::LeaseAcquire,
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )
    }

    pub(super) fn append_scheduler_admitted(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        lease_id: Option<LeaseId>,
    ) -> Result<PersistedEvent, RequestFailure> {
        self.append_scheduler_admitted_for(
            request,
            resolved.instance_id(),
            lease_id,
            resolved.audit_endpoint(),
        )
    }

    pub(super) fn append_scheduler_admitted_for_token(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        endpoint: &str,
    ) -> Result<PersistedEvent, RequestFailure> {
        self.append_scheduler_admitted_for(
            request,
            token.instance_id(),
            Some(token.lease_id()),
            endpoint,
        )
    }

    pub(super) fn append_scheduler_admitted_for(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        lease_id: Option<LeaseId>,
        endpoint: &str,
    ) -> Result<PersistedEvent, RequestFailure> {
        let links = self
            .events
            .request_links(request, Some(instance_id), lease_id, None);
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::admitted(EventAction::ScheduleAdmit, audit_endpoint(endpoint)),
        )
    }

    /// A request can resolve before its instance is given another device and reach admission or
    /// queue order afterwards. Its original pin, not another resolution of the alias, decides then
    /// (`HostShared::seal_registrations`): the one of `named`, the registration it named its instance
    /// by as it began, when it did something else before it asks; else the one of `current`, which it
    /// resolved as it asks. Sealed, or no longer the instance's (removed and added again meanwhile),
    /// it is denied, with nothing queued or granted.
    fn check_registration(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        named: Option<&RegisteredInstance>,
        current: &RegisteredInstance,
    ) -> Result<(), RequestFailure> {
        let named = named.unwrap_or(current);
        if named.window_registration.get().is_none()
            && Arc::ptr_eq(&named.window_registration, &current.window_registration)
        {
            return Ok(());
        }
        self.append_lease_requested(request, named)?;
        Err(self.scheduler_denied_error(
            request,
            Some(named.instance_id()),
            None,
            named.audit_endpoint(),
            RuntimeHostError::request(
                HostCode::RuntimeInstanceIdentityMismatch,
                HostLocation::SchedulerAdmission,
                RuntimeErrorCode::RuntimeBusy,
            ),
        )?)
    }

    pub(super) fn scheduler_denied(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        resolved: &RegisteredInstance,
        lease_id: Option<LeaseId>,
        error: SchedulerError,
    ) -> RuntimeHostResult<RequestFailure> {
        self.scheduler_denied_error(
            request,
            Some(resolved.instance_id()),
            lease_id,
            resolved.audit_endpoint(),
            RuntimeHostError::scheduler(HostLocation::SchedulerAdmission, &error),
        )
    }

    pub(super) fn scheduler_denied_error(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: Option<InstanceId>,
        lease_id: Option<LeaseId>,
        endpoint: &str,
        error: RuntimeHostError,
    ) -> RuntimeHostResult<RequestFailure> {
        // Workflow #378 A4: a refusal of the request's lease names it.
        let error = match lease_id {
            Some(lease_id) => error.naming_lease(lease_id),
            None => error,
        };
        let links = self
            .events
            .request_links(request, instance_id, lease_id, None);
        let diagnostic = diagnostic_for_projection(error.projection());
        let event = self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            SchedulerPayloadDraft::denied(
                EventAction::ScheduleAdmit,
                diagnostic,
                audit_endpoint(endpoint),
            ),
        )?;
        Ok(RequestFailure {
            state: RuntimeReceiptState::Denied,
            terminal: Some(terminal(&event)),
            poison_runtime: error.is_fatal(),
            error: Box::new(error),
            task_failure: None,
        })
    }

    fn lease_intent(
        &self,
        action: EventAction,
        links: EventLinksDraft,
        endpoint: &str,
    ) -> Result<actingcommand_contract::SanitizedEventDraft, RequestFailure> {
        self.events
            .draft(
                EventSeverity::Info,
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
                links,
                LeasePayloadDraft::transition_intent(action, audit_endpoint(endpoint)),
            )
            .and_then(|draft| self.events.sanitize(draft))
            .map_err(RequestFailure::poison_without_terminal)
    }

    fn lease_outcome_draft(
        &self,
        severity: EventSeverity,
        links: EventLinksDraft,
        payload: LeasePayloadDraft,
    ) -> Result<actingcommand_contract::EventDraft, actingcommand_contract::SanitizationError> {
        self.events
            .draft(
                severity,
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
                links,
                payload,
            )
            .map_err(|_| actingcommand_contract::SanitizationError::fingerprinter_failure())
    }

    fn lease_failure_draft(
        &self,
        links: EventLinksDraft,
        action: EventAction,
        diagnostic: DiagnosticCode,
        effect: EffectDisposition,
        endpoint: &str,
    ) -> Result<actingcommand_contract::EventDraft, actingcommand_contract::SanitizationError> {
        self.lease_outcome_draft(
            EventSeverity::Error,
            links,
            LeasePayloadDraft::transition_failed(
                action,
                diagnostic,
                effect,
                audit_endpoint(endpoint),
            ),
        )
    }

    fn map_critical_lease_result<T>(
        &self,
        result: Result<
            actingcommand_ledger::critical::CriticalReceipt<LeaseToken>,
            CriticalExecutionError<ActionFailure>,
        >,
        state: RuntimeReceiptState,
        result_builder: T,
    ) -> Result<OperationSuccess, RequestFailure>
    where
        T: FnOnce(LeaseToken) -> RuntimeResult,
    {
        match result {
            Ok(receipt) => {
                let terminal = terminal(receipt.outcome());
                Ok(OperationSuccess {
                    state,
                    terminal: Some(terminal),
                    result: result_builder(receipt.into_value()),
                    failure_outcome: None,
                })
            }
            Err(CriticalExecutionError::Action { error, outcome, .. }) => Err(RequestFailure {
                state: RuntimeReceiptState::Failed,
                terminal: Some(terminal(&outcome)),
                poison_runtime: error.poison_runtime,
                error: Box::new(error.error),
                task_failure: None,
            }),
            Err(error) => Err(RequestFailure::poison_without_terminal(
                critical_execution_error(&error),
            )),
        }
    }
}

/// Workflow #369: the one queue per instance (model-369-queue.md v3.1 Q-4 to Q-8).
impl HostShared {
    /// Takes the instance's admission guard, blocking, as a guard that pumps when dropped.
    pub(super) fn lock_admission<'a>(
        &'a self,
        mutex: &'a Mutex<()>,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<AdmissionGuard<'a>> {
        Ok(AdmissionGuard {
            guard: Some(lock(mutex, HostLocation::LockInstanceAdmission)?),
            host: self,
            instance_id,
        })
    }

    /// Q-6, Q-8: takes the admission guard only if it is free. A poisoned guard is fatal.
    pub(super) fn try_lock_admission<'a>(
        &'a self,
        mutex: &'a Mutex<()>,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<AdmissionGuard<'a>>> {
        match mutex.try_lock() {
            Ok(guard) => Ok(Some(AdmissionGuard {
                guard: Some(guard),
                host: self,
                instance_id,
            })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Poisoned(_)) => {
                Err(lock_poison_error(HostLocation::TryLockInstanceAdmission))
            }
        }
    }

    /// The queue-order lock of `instance_id`'s device. Workflow #437 MAPP-1c (register, the lock
    /// walk's finding): keyed by the device key, as the queue it orders is the device's one queue
    /// (`SeedScheduler`) and the admission guard is the device's (`instance_guard`), so a member's
    /// claim is never granted by another member's pump before its context is registered under
    /// this lock; an instance alone on its device keys its own id, as before.
    pub(super) fn queue_order_lock(
        &self,
        instance_id: InstanceId,
    ) -> Result<Arc<Mutex<()>>, RequestFailure> {
        let device = self.device_key(instance_id);
        #[cfg(test)]
        let device = if self.mapp1c_off_for_test.load(Ordering::Acquire) {
            instance_id
        } else {
            device
        };
        let mut locks = lock(
            &self.queue_order_locks,
            HostLocation::ReadInstanceQueueOrder,
        )?;
        Ok(Arc::clone(
            locks
                .entry(device)
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        ))
    }

    /// Q-3 (4): the instance's routine gate, read from the scheduling pauses now. It is read
    /// before the scheduler lock is taken. Workflow #386 SR-4a3: with the instance's blackout
    /// silence laid over it (`silenced_gate`): its startup package and its emulator autostart
    /// wait out a blackout.
    ///
    /// #479 PERSON fix round 1 (`contracts/scheduling-blackout.md`, "Order of the deferrals", the
    /// person's wait): a person's wait of the instance, or of another member of its device, holds
    /// its routine entries as a pause does (its dispatches, its ladders, its startup package, after
    /// an emulator start and an idle wake alike), until a person's word ends the wait.
    ///
    /// RESUME-DEFER (`contracts/scheduling-pause.md`, "Resume"; the coordinator's ruling RD3): so
    /// does the deferred reconnect of the instance's resume while its claim waits in the device's
    /// queue (`resume_reconnect_deferred`), so the reconnect comes before the startup package, the
    /// ladder and the dispatch the resume's lift made eligible, as the resume's own reconnect does.
    pub(super) fn routine_gate(&self, instance_id: InstanceId) -> RuntimeHostResult<ClaimGate> {
        self.routine_gate_as(instance_id, true)
    }

    /// [`Self::routine_gate`], a person's wait read into it with `person` (#479 PERSON fix round 1);
    /// without, the gate the pauses, a fence and the blackouts give: what relief's view of an
    /// instance reads (`idle.rs`), since relief may still stop a waiting instance's emulator.
    pub(super) fn routine_gate_as(
        &self,
        instance_id: InstanceId,
        person: bool,
    ) -> RuntimeHostResult<ClaimGate> {
        let alias = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .map(|instance| instance.instance_alias.clone());
        let held = {
            let pauses = lock(&self.scheduling_pause, HostLocation::ReadRoutineGate)?;
            pauses.holds_global()
                || alias
                    .as_ref()
                    .is_some_and(|instance_alias| pauses.holds_instance(instance_alias))
        };
        // Workflow #403: a resource fence holds the instance's routine claims until it is
        // handed to a ladder, whose claim it lets through, and again once it waits for a person.
        let held = held || self.resource_fence_holds_routine(instance_id)?;
        // RESUME-DEFER (RD3): a deferred reconnect of the instance's resume that still waits.
        let held = held || self.resume_reconnect_deferred(instance_id)?;
        let held = held || (person && self.person_wait_holds(instance_id)?);
        let gate = if held {
            ClaimGate::RoutineHeld
        } else {
            ClaimGate::Open
        };
        match alias {
            Some(alias) => self.silenced_gate(instance_id, &alias, gate),
            None => Ok(gate),
        }
    }

    /// Q-4: grants the first eligible entry of a free instance, with `scheduler.admitted` +
    /// `lease.granted` under the entry's own request links. A pump that grants nothing writes
    /// nothing: an instance held, in takeover cooldown, without an eligible entry, short of
    /// business capacity for a claim that waits for it (`waits_for_business_capacity`), or whose
    /// admission guard is taken is left as it is (the guard's holder pumps when it drops it; the
    /// sweep pumps every tick). Workflow #437 G1: the entry granted is the one
    /// [`Self::queue_grant_choice`] chooses, so that an entry its own member's performance
    /// directive or ladder wait holds stays in its place and does not hold back the entries of the
    /// device's other members behind it.
    pub(super) fn pump(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        if self.fatal.is_shutdown_requested() {
            return Ok(());
        }
        // Workflow #437 MAPP-1d (`contracts/device-group.md`, "One queue, one worker, one lease
        // per device"): each entry of the device's queue is judged by the routine gate of the
        // member it serves, so an entry its own member's gate holds stays in its place and the
        // first entry another member's gate lets through is the candidate; the candidate's own
        // member is the one its other checks and its grant's records name
        // (`pump_names_claims_member`). For an instance alone on its device every entry is its
        // own, as before.
        let gates = self.device_gates(instance_id)?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let names_claims_member = self.pump_names_claims_member();
        // Workflow #437 G1 (`contracts/device-group.md`, "One queue, one worker, one lease per
        // device"): read before the guard, as before, so that a pump that would grant nothing
        // takes no guard and writes nothing.
        let Some(candidate) =
            self.queue_grant_choice(instance_id, gate, self.monotonic_ms()?, names_claims_member)?
        else {
            return Ok(());
        };
        if waits_for_business_capacity(candidate.kind) {
            match self.admit_capacity() {
                Ok(_) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(_) => return Ok(()),
            }
        }
        let instance_guard = self
            .instance_guard(instance_id)
            .map_err(|failure| *failure.error)?;
        let _admission = match instance_guard.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Ok(()),
            Err(TryLockError::Poisoned(_)) => {
                return Err(lock_poison_error(HostLocation::PumpInstanceQueue));
            }
        };
        // Workflow #437 G1 fix round 1: each member's gate, whether the device is held for another
        // member's unconfirmed close included, is read again now that the device's admission guard
        // is held: a fence that holds the device is marked under this guard (a lease end's close),
        // so a gate read before it was marked never grants the device after it. The gates read
        // above chose only whether to take the guard.
        let guarded_gates = self.device_gates(instance_id)?;
        let guarded_gate = |member: InstanceId| guarded_gates.gate_of(member);
        let order_lock = self
            .queue_order_lock(instance_id)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        // Test only: read under the queue-order lock, which the test that sets it holds while it
        // queues its bare entry, so that a pump either ran before the entry or sees the hold.
        #[cfg(test)]
        if self.queue_grant_hold_for_test.load(Ordering::Acquire) {
            return Ok(());
        }
        self.expire_queued_while_ordered(instance_id)
            .map_err(|failure| *failure.error)?;
        // Workflow #437 G1: the entry is chosen again under the device's admission guard and its
        // queue-order lock, which every change of the device's queue takes, with the gates read
        // under the guard and one clock reading; that entry, and no other, is prepared (by its
        // request) and granted. The entry chosen before the guard is never granted by itself: an
        // entry that changed since that read was checked here, and a business claim that was not
        // that read's candidate asks for capacity here.
        let now_monotonic_ms = self.monotonic_ms()?;
        let Some(chosen) = self.queue_grant_choice(
            instance_id,
            guarded_gate,
            now_monotonic_ms,
            names_claims_member,
        )?
        else {
            return Ok(());
        };
        if chosen.request_id != candidate.request_id && waits_for_business_capacity(chosen.kind) {
            match self.admit_capacity() {
                Ok(_) => {}
                Err(error) if error.is_fatal() => return Err(error),
                Err(_) => return Ok(()),
            }
        }
        let prepared = lock(&self.scheduler, HostLocation::PrepareQueueGrant)?
            .prepare_queued_grant_of(
                instance_id,
                chosen.request_id,
                guarded_gate,
                now_monotonic_ms,
            )
            .map_err(|error| {
                RuntimeHostError::scheduler(HostLocation::PrepareQueueGrant, &error)
            })?;
        let Some(prepared) = prepared else {
            return Ok(());
        };
        let request_id = prepared.request_id();
        let context = self
            .read_queued_context(request_id)
            .map_err(|failure| *failure.error)?;
        let validated = context.request.validate().map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::QueuedRequestContextInvalid,
                HostLocation::PumpInstanceQueue,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        self.append_scheduler_admitted(&validated, &context.instance, None)
            .map_err(|failure| *failure.error)?;
        let action_id = self.events.action_id()?;
        let granted_member = if names_claims_member {
            prepared.token().instance_id()
        } else {
            instance_id
        };
        let links = self.events.request_links(
            &validated,
            Some(granted_member),
            Some(prepared.token().lease_id()),
            Some(action_id),
        );
        let token = prepared.token().clone();
        // Capacity was admitted above, so the grant itself writes no capacity refusal.
        self.grant_prepared_lease_with_links(
            &context.instance,
            LeasePreparation::New(prepared),
            links,
            CapacityUse::Drain,
        )
        .map_err(|failure| *failure.error)?;
        self.remove_queued_context(request_id, context.connection_id)
            .map_err(|failure| *failure.error)?;
        self.deliver_claim_grant(&context, &token)
    }

    /// The entry the queue's grant (`pump`) gives `instance_id`'s free device now: the first
    /// entry of the device's queue, in its order and each by its own member's gate
    /// (`grant_candidates`), that its own member lets through. Review L4: a kind that takes
    /// today's admission checks is held back while the member's performance-control directive asks
    /// for suspension or shutdown; Workflow #387 D1c (M387 §3.7): a ladder claim whose trigger item
    /// starts it after performance release waits until the member is released. Workflow #437 G1
    /// (`contracts/device-group.md`, "One queue, one worker, one lease per device"): such an entry
    /// stays in its place and holds back every later entry of its own member, so that a member's
    /// order is kept and an instance alone on its device grants nothing behind it, as before; the
    /// first entry of another member that its own member lets through is the one granted.
    /// `names_claims_member` false (a test's `mapp1d_off_for_test`): every entry is judged as
    /// `instance_id`'s, the member whose queue is pumped, as before MAPP-1d.
    fn queue_grant_choice(
        &self,
        instance_id: InstanceId,
        gate: impl MemberGates,
        now_monotonic_ms: u64,
        names_claims_member: bool,
    ) -> RuntimeHostResult<Option<QueuedCandidate>> {
        let candidates = lock(&self.scheduler, HostLocation::ReadQueueGrantCandidate)?
            .grant_candidates(instance_id, gate, now_monotonic_ms);
        let mut held_back = BTreeSet::new();
        for candidate in candidates {
            let member = if names_claims_member {
                candidate.instance_id
            } else {
                instance_id
            };
            if held_back.contains(&member) {
                continue;
            }
            let withheld = (candidate.kind.takes_admission_checks()
                && self.performance_control_withholds(member)?)
                || (candidate.kind == ClaimKind::Ladder
                    && self.ladder_claim_awaits_release(candidate.request_id, member)?);
            if withheld {
                held_back.insert(member);
                continue;
            }
            return Ok(Some(candidate));
        }
        Ok(None)
    }

    /// Workflow #437 MAPP-1d: whether the queue's grant (`pump`) names the member its candidate
    /// serves (read with it, `first_eligible_claim`) in the candidate's performance check, its
    /// ladder judgement and its `lease.granted`; always in a product build. A test turns it off
    /// (`mapp1d_off_for_test`): the member whose queue was pumped is named, as before the slice.
    #[cfg(not(test))]
    fn pump_names_claims_member(&self) -> bool {
        true
    }

    /// [`Self::pump_names_claims_member`] of a test build: false while a test turned the slice off.
    #[cfg(test)]
    fn pump_names_claims_member(&self) -> bool {
        !self.mapp1d_off_for_test.load(Ordering::Acquire)
    }

    /// Workflow #387 D1c (M387 §3.7): whether the ladder claim of `request_id`, whose work is
    /// registered, waits for performance release while `instance_id` is not released.
    fn ladder_claim_awaits_release(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let awaits = matches!(
            lock(&self.host_claim_work, HostLocation::TakeHostClaimWork)?.get(&request_id),
            Some(HostClaimWork::RecoveryLadder(ladder)) if ladder.awaits_performance_release()
        );
        // Workflow #437 G1, tests: a member whose ladder claims start after performance release.
        #[cfg(test)]
        let awaits = awaits
            || lock(
                &self.ladder_after_release_for_test,
                HostLocation::TakeHostClaimWork,
            )?
            .contains(&instance_id);
        Ok(awaits && !self.performance_released(instance_id)?)
    }

    /// Workflow #387 D1c (M387 §3.7): whether performance control releases `instance_id`: until
    /// P-s gives it a dispatch share, while its directive asks for neither suspension nor
    /// shutdown.
    pub(super) fn performance_released(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        if self.performance_hold_for_test.load(Ordering::Acquire) {
            return Ok(false);
        }
        Ok(!self.performance_control_withholds(instance_id)?)
    }

    /// Review L4: whether the instance's performance-control directive withholds a new lease of
    /// a kind that takes today's admission checks (read only; the pump writes nothing).
    fn performance_control_withholds(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        #[cfg(test)]
        if lock(
            &self.performance_suspended_for_test,
            HostLocation::GatePumpPerformanceControl,
        )?
        .contains(&instance_id)
        {
            return Ok(true);
        }
        let Some(instance_alias) = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .map(|instance| instance.instance_alias.clone()) else {
            return Ok(false);
        };
        let directive = lock(
            &self.performance_control,
            HostLocation::GatePumpPerformanceControl,
        )?
        .directive(&instance_alias)?;
        Ok(directive.suspend_requested || directive.shutdown_requested)
    }

    /// Q-6, W-2: tells a granted claim: a waiting claimant's slot gets the token, and a host
    /// claim's payload goes to its instance's worker with the key.
    fn deliver_claim_grant(
        &self,
        context: &QueuedRequestContext,
        token: &LeaseToken,
    ) -> RuntimeHostResult<()> {
        if let Some(grant) = &context.grant {
            grant.grant(token.clone())?;
        }
        let work = lock(&self.host_claim_work, HostLocation::TakeHostClaimWork)?
            .remove(&context.request.request_id());
        if let Some(work) = work {
            self.post_host_claim(
                context.instance.instance_id(),
                work,
                HostKey {
                    request: context.request.clone(),
                    token: token.clone(),
                    connection_id: context.connection_id,
                    own_front: None,
                },
            )?;
        }
        Ok(())
    }

    /// W-5: cancels one queued Runtime claim (`scheduler.denied lease.queue_cancelled`, its
    /// request links only, Warning) and forgets its payload. `false` when it is no longer
    /// queued (granted, or already cancelled by shutdown).
    pub(super) fn cancel_host_claim(
        &self,
        instance_id: InstanceId,
        request_id: RequestId,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<bool> {
        let order_lock = self
            .queue_order_lock(instance_id)
            .map_err(|failure| *failure.error)?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let cancelled = lock(&self.scheduler, HostLocation::CancelHostClaim)?
            .cancel_queued(request_id, connection_id);
        let cancelled = match cancelled {
            Ok(cancelled) => cancelled,
            Err(SchedulerError::QueueMissing) => return Ok(false),
            Err(error) => {
                return Err(RuntimeHostError::scheduler(
                    HostLocation::CancelHostClaim,
                    &error,
                ));
            }
        };
        let context = self
            .take_queued_context(&cancelled)
            .map_err(|failure| *failure.error)?;
        self.append_queue_terminal(&context, DiagnosticCode::LeaseQueueCancelled)
            .map_err(|failure| *failure.error)?;
        lock(&self.host_claim_work, HostLocation::ForgetHostClaimWork)?.remove(&request_id);
        Ok(true)
    }

    /// W-2: a stopping host cancels every queue (`lease.queue_disconnected`) before it joins
    /// the instance workers; pumping already stopped with the shutdown request.
    pub(super) fn cancel_all_queues_for_shutdown(&self) -> RuntimeHostResult<()> {
        let instance_ids = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .keys()
        .copied()
        .collect::<Vec<_>>();
        for instance_id in instance_ids {
            let order_lock = self
                .queue_order_lock(instance_id)
                .map_err(|failure| *failure.error)?;
            let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
            self.cancel_instance_queue(instance_id, DiagnosticCode::LeaseQueueDisconnected)
                .map_err(|failure| *failure.error)?;
        }
        Ok(())
    }

    /// Q-4: the sweep's backstop pump of every registered instance.
    pub(super) fn pump_all(&self) -> RuntimeHostResult<()> {
        let instance_ids = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .keys()
        .copied()
        .collect::<Vec<_>>();
        for instance_id in instance_ids {
            self.pump(instance_id)?;
        }
        Ok(())
    }

    /// A pump that failed where its error cannot be returned (an admission guard's drop) marks
    /// the Runtime fatal. Every pump failure is an invariant or ledger failure.
    fn mark_pump_failure(&self, error: RuntimeHostError) {
        let error = if error.is_fatal() {
            error
        } else {
            RuntimeHostError::relayed_fatal(
                error.code(),
                HostLocation::PumpInstanceQueue.as_str(),
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        if self.fatal.mark(error).is_err() {
            self.fatal.request_shutdown();
        }
    }

    fn read_queued_context(
        &self,
        request_id: RequestId,
    ) -> Result<QueuedRequestContext, RequestFailure> {
        lock(&self.queued_requests, HostLocation::ReadQueuedRequest)?
            .get(&request_id)
            .cloned()
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::QueuedRequestContextMissing,
                    HostLocation::ReadQueuedRequest,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })
    }

    /// Q-2a, Q-6, Q-7: a Runtime-internal claim. Its checks follow its kind: emulator control,
    /// autostart, resume reconnect and self-check skip the bound-endpoint and
    /// performance-control checks and use drain capacity. On a free instance whose admission
    /// guard is free and where no eligible entry waits it is granted at once; otherwise it is
    /// queued with no deadline (never preempting) and made visible before it can be granted:
    /// `lease.requested` + `scheduler.queued` and its context, all under the queue-order lock.
    /// The grant then reaches the claimant through the returned slot. A business claim that
    /// capacity refuses now is queued, and the pump grants it once capacity recovers (review
    /// L5). Since 0.12.205 `named` is the registration the request behind the claim named its
    /// instance by as it began; `None` for a claim of the Runtime's own, which goes to the device the
    /// instance has now (`HostShared::check_registration`).
    pub(super) fn request_host_claim(
        &self,
        claim: HostClaim<'_>,
        named: Option<&RegisteredInstance>,
    ) -> Result<HostClaimAdmission, RequestFailure> {
        let validated = claim.request.validate().map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::QueuedRequestContextInvalid,
                HostLocation::RequestHostClaim,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let resolved = self.resolve_instance(claim.instance_alias)?;
        let instance_id = resolved.instance_id();
        // Workflow #437 G1 (`contracts/device-group.md`, "A failure stays where it belongs"): a
        // person's or a client's claim (an operator claim: a direct run, an input or application
        // command, a self-check, a resume, a backend switch) of a member whose device is held for
        // another member's unconfirmed close is refused at once, naming that member; the Runtime's
        // own routine and internal claims of the member (a ladder, a startup package, an
        // autostart) wait in the device's queue, held by its gate. A self-check claim is of the
        // operator's class whoever asks for it: the start preparation the lease sweep queues
        // (`queue_held_start_preparation`) is refused here too, and its member stays owed.
        if claim.kind.class() == ClaimClass::Operator
            && let Some(held) = self.device_held_error(instance_id)?
        {
            self.append_lease_requested(&validated, &resolved)?;
            return Err(self.scheduler_denied_error(
                &validated,
                Some(instance_id),
                None,
                resolved.audit_endpoint(),
                held,
            )?);
        }
        if claim.kind.takes_admission_checks() {
            self.require_bound_endpoint(
                &resolved,
                self.events
                    .request_links(&validated, Some(instance_id), None, None),
                EventAction::LeaseAcquire,
            )?;
            self.require_performance_control_lease(&validated, &resolved, claim.instance_alias)?;
        }
        let request = ClaimRequest {
            request_id: claim.request.request_id(),
            instance_id,
            holder_id: claim.holder_id,
            connection_id: claim.connection_id,
            kind: claim.kind,
            priority: claim.priority,
            lease_ttl_ms: claim.lease_ttl_ms,
        };
        // Review L5: business capacity is asked before an immediate grant; a refusal queues the
        // claim (writing nothing) instead of failing it, and the pump grants it later. A startup
        // claim is not asked (review C-1).
        let capacity_free = !waits_for_business_capacity(claim.kind)
            || match self.admit_capacity() {
                Ok(_) => true,
                Err(error) if error.is_fatal() => {
                    return Err(RequestFailure::poison_without_terminal(error));
                }
                Err(_) => false,
            };
        // Workflow #387 D1c (M387 §3.7): a ladder claim whose trigger item starts it after
        // performance release is queued, not granted at once, while its instance is not
        // released; the pump grants it after the release.
        let awaits_release = claim.kind == ClaimKind::Ladder
            && self
                .ladder_claim_awaits_release(request.request_id, instance_id)
                .map_err(RequestFailure::poison_without_terminal)?;
        let instance_guard = self.instance_guard(instance_id)?;
        let admission = self.try_lock_admission(&instance_guard, instance_id)?;
        // Workflow #437 G1 fix round 1: whether the device is held for another member's
        // unconfirmed close is read again once the device's admission guard is held, under which a
        // fence that holds the device is marked (a lease end's close): an operator claim is then
        // refused as above. Without the guard the claim is only queued, and the queue's grant
        // judges it under the guard.
        if admission.is_some()
            && claim.kind.class() == ClaimClass::Operator
            && let Some(held) = self.device_held_error(instance_id)?
        {
            self.append_lease_requested(&validated, &resolved)?;
            return Err(self.scheduler_denied_error(
                &validated,
                Some(instance_id),
                None,
                resolved.audit_endpoint(),
                held,
            )?);
        }
        // Workflow #437 MAPP-1d: each claim of the device's queue by its own member's gate. G1 fix
        // round 1: read once the guard is held, so that an immediate grant is judged by gates no
        // fence marked under the guard can have changed since.
        let gates = self.device_gates(instance_id)?;
        let gate = |member: InstanceId| gates.gate_of(member);
        let order_lock = self.queue_order_lock(instance_id)?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        self.check_registration(&validated, named, &resolved)?;
        if admission.is_some() && capacity_free && !awaits_release {
            let preparation = lock(&self.scheduler, HostLocation::PrepareHostClaim)?
                .prepare_claim_acquire(request, gate, self.monotonic_ms()?);
            match preparation {
                Ok(preparation) => {
                    let token = preparation.token().clone();
                    // Capacity was admitted above, as the pump does.
                    self.grant_prepared_lease(
                        &validated,
                        request.request_id,
                        &resolved,
                        preparation,
                        None,
                        CapacityUse::Drain,
                    )?;
                    return Ok(HostClaimAdmission::Granted(token));
                }
                // Held, an entry ahead, a takeover cooldown, or (Workflow #369 Q-3 (4), S6c) a
                // routine claim a scheduling pause holds back: the claim waits in the queue.
                Err(
                    SchedulerError::Busy { .. }
                    | SchedulerError::QueueAhead { .. }
                    | SchedulerError::GateHeld
                    | SchedulerError::Cooldown { .. },
                ) => {}
                Err(error) => {
                    self.append_lease_requested(&validated, &resolved)?;
                    return Err(self.scheduler_denied(&validated, &resolved, None, error)?);
                }
            }
        }
        let queued = lock(&self.scheduler, HostLocation::EnqueueHostClaim)?
            .enqueue_claim(request, self.monotonic_ms()?);
        let queued = match queued {
            Ok(queued) => queued,
            Err(error) => {
                self.append_lease_requested(&validated, &resolved)?;
                return Err(self.scheduler_denied(&validated, &resolved, None, error)?);
            }
        };
        self.append_lease_requested(&validated, &resolved)?;
        self.append_scheduler_queued(&validated, &resolved, &queued)?;
        let grant = Arc::new(ClaimGrantSlot::default());
        self.register_queued_context(QueuedRequestContext {
            request: claim.request.clone(),
            instance: resolved,
            connection_id: claim.connection_id,
            grant: Some(Arc::clone(&grant)),
        })?;
        drop(order);
        match admission {
            // Its drop pumps.
            Some(admission) => drop(admission),
            // Q-4: the guard's holder may have let it go before the entry was visible.
            None => self.pump(instance_id)?,
        }
        Ok(HostClaimAdmission::Queued {
            status: queued,
            grant,
        })
    }

    /// Workflow #369 Q-2, W-3: an operator claim (a direct task run, a safe reset or an
    /// application lifecycle command, a self-check or an instance resume's reconnect) waits for
    /// its turn in the instance's one queue on its own connection thread, for at most `cap_ms`.
    /// A free instance with no eligible entry grants it at once; otherwise it is visible as a
    /// waiting entry (`lease.requested` + `scheduler.queued`) and never preempts. At the cap the
    /// waiting thread removes its own entry under the queue-order lock (Q-8): one
    /// `scheduler.denied` `lease.queue_expired` under the request's links, and the request is
    /// Denied `lease_queue_expired` with the tokens `timeout_ms=<cap>`,
    /// `holder_kind=<the holder's kind>` when the instance has a holder, and
    /// `queue_position=<the entry's position>`. When that removal finds the entry already
    /// granted, the grant won and its token is returned: each request ends exactly once. Since
    /// 0.12.205 the request says by which registration it named its instance as it began (`named`),
    /// since it may have read a package or written a record before it asks: the device another
    /// registration has by now is not the one it was asked for (`HostShared::check_registration`).
    pub(super) fn await_operator_claim(
        &self,
        claim: HostClaim<'_>,
        named: &RegisteredInstance,
        cap_ms: u64,
    ) -> Result<LeaseToken, RequestFailure> {
        #[cfg(test)]
        self.run_membership_hook_for_test(super::device_membership::MembershipPoint::LeaseAsked)?;
        let connection_id = claim.connection_id;
        let (status, grant) = match self.request_host_claim(claim, Some(named))? {
            HostClaimAdmission::Granted(token) => return Ok(token),
            HostClaimAdmission::Queued { status, grant } => (status, grant),
        };
        if let Some(token) = grant.wait(Duration::from_millis(cap_ms))? {
            return Ok(token);
        }
        let instance_id = status.instance_id();
        let order_lock = self.queue_order_lock(instance_id)?;
        let order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        let (removed, holder_kind) = {
            let mut scheduler = lock(&self.scheduler, HostLocation::ExpireOperatorClaim)?;
            let removed = scheduler.cancel_queued(status.request_id(), connection_id);
            let holder_kind = scheduler
                .active_lease(instance_id)
                .map(|lease| lease.kind());
            (removed, holder_kind)
        };
        let removed = match removed {
            Ok(removed) => removed,
            Err(SchedulerError::QueueMissing) => {
                drop(order);
                // The grant happens under the queue-order lock, so it is in the slot by now.
                if let Some(token) = grant.wait(Duration::ZERO)? {
                    return Ok(token);
                }
                // An install drain cancelled the entry (`lease.queue_cancelled`) meanwhile.
                let terminal = lock(&self.queue_terminals, HostLocation::ReadQueueTerminal)?
                    .entries
                    .get(&status.request_id())
                    .map(|record| record.terminal);
                return Err(RequestFailure::request(
                    RuntimeHostError::scheduler(
                        HostLocation::AwaitOperatorClaim,
                        &SchedulerError::QueueMissing,
                    ),
                    RuntimeReceiptState::Denied,
                    terminal,
                ));
            }
            Err(error) => {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::scheduler(HostLocation::ExpireOperatorClaim, &error),
                ));
            }
        };
        let context = self.take_queued_context(&removed)?;
        let event = self.append_queue_terminal(&context, DiagnosticCode::LeaseQueueExpired)?;
        drop(order);
        // Workflow #437 G1 fix round 2: a claim that met the device's admission guard taken was
        // queued, and while another member's unconfirmed close holds the device its member's gate
        // holds it in its place; when that hold stands as its wait ends, the expiry names it as
        // its cause (`device_held_for_member_close`, the fenced member), so the person sees why.
        let held = self
            .device_held_error(context.instance.instance_id())
            .map_err(RequestFailure::poison_without_terminal)?;
        // Q-4: a removed entry may leave an eligible one first on a free instance.
        self.pump(instance_id)?;
        let queue_position = removed.queued().position();
        let expired = RuntimeHostError::request(
            actingcommand_contract::codes::SharedCode::LeaseQueueExpired,
            HostLocation::AwaitOperatorClaim,
            RuntimeErrorCode::QueueExpired,
        )
        // Ledger revision 3: the record's outcome carries the wait as values.
        .with_outcome_values(|outcome| {
            let outcome = outcome.timeout_ms(cap_ms).queue_position(queue_position);
            match holder_kind {
                Some(kind) => outcome.holder_kind(crate::error::ClaimKindToken(kind)),
                None => outcome,
            }
        });
        let expired = match held {
            Some(held) => expired.with_caused_by(held.outcome()),
            None => expired,
        };
        Err(RequestFailure::request(
            expired,
            RuntimeReceiptState::Denied,
            Some(terminal(&event)),
        ))
    }

    /// Q-5: renews a Runtime-held lease to `lease_ttl_ms` with today's renew set
    /// (`scheduler.admitted`, `lease.transition_intent`, `lease.renewed`, all Info) under the
    /// holder's request links. It runs under the queue-order lock and never takes the admission
    /// guard, which the holder may hold across a device step. A refusal (`lease_expired`,
    /// `lease_missing`) ends the hold loudly at its caller.
    pub(super) fn renew_held_lease(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        lease_ttl_ms: u64,
    ) -> Result<LeaseToken, RequestFailure> {
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&token.instance_id())
        .cloned()
        .ok_or_else(|| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ActiveLeaseInstanceMissing,
                HostLocation::RenewHeldLease,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let order_lock = self.queue_order_lock(token.instance_id())?;
        let _order = lock(&order_lock, HostLocation::LockInstanceQueueOrder)?;
        self.append_scheduler_admitted_for_token(request, token, resolved.audit_endpoint())?;
        let action_id = self
            .events
            .action_id()
            .map_err(RequestFailure::poison_without_terminal)?;
        let links = self.events.request_links(
            request,
            Some(token.instance_id()),
            Some(token.lease_id()),
            Some(action_id),
        );
        let intent = self.lease_intent(
            EventAction::LeaseRenew,
            links.clone(),
            resolved.audit_endpoint(),
        )?;
        let plan = CriticalEventPlan::new(
            CriticalOperation::LeaseTransition(LeaseTransitionTarget::Renewed),
            intent,
        )
        .map_err(|_| RequestFailure::poison_without_terminal(critical_plan_error()))?;
        let outcome_links = links.clone();
        let failure_links = links;
        let endpoint = resolved.audit_endpoint;
        let result = execute_critical(
            &self.ledger,
            self.events.fingerprinter(),
            plan,
            || {
                let renewed = lock(&self.scheduler, HostLocation::RenewHeldLease).and_then(
                    |mut scheduler| {
                        #[cfg(test)]
                        if let Some(refusal) = self.take_renewal_refusal_for_test()? {
                            return Err(RuntimeHostError::scheduler(
                                HostLocation::RenewHeldLease,
                                &refusal,
                            ));
                        }
                        scheduler
                            .renew_with_ttl(
                                token,
                                connection_id,
                                lease_ttl_ms,
                                self.monotonic_ms()?,
                            )
                            .map_err(|error| {
                                RuntimeHostError::scheduler(HostLocation::RenewHeldLease, &error)
                                    .naming_lease(token.lease_id())
                            })
                    },
                );
                match renewed {
                    Ok(token) => CriticalActionReport::Succeeded {
                        value: token,
                        effect: DefiniteEffectDisposition::Performed,
                    },
                    Err(error) => CriticalActionReport::Failed {
                        error: ActionFailure::scheduler(error),
                        effect: EffectDisposition::NotPerformed,
                    },
                }
            },
            |_, effect| {
                self.lease_outcome_draft(
                    EventSeverity::Info,
                    outcome_links,
                    LeasePayloadDraft::renewed(
                        EventAction::LeaseRenew,
                        effect.into(),
                        audit_endpoint(&endpoint),
                    ),
                )
            },
            |error, effect| {
                self.lease_failure_draft(
                    failure_links,
                    EventAction::LeaseRenew,
                    error.diagnostic,
                    effect,
                    &endpoint,
                )
            },
        );
        match result {
            Ok(receipt) => Ok(receipt.into_value()),
            Err(CriticalExecutionError::Action { error, outcome, .. }) => Err(RequestFailure {
                state: RuntimeReceiptState::Failed,
                terminal: Some(terminal(&outcome)),
                poison_runtime: error.poison_runtime,
                error: Box::new(error.error),
                task_failure: None,
            }),
            Err(error) => Err(RequestFailure::poison_without_terminal(
                critical_execution_error(&error),
            )),
        }
    }

    /// LADDER-RENEW, tests: the refusal a test set for the next renewal of a Runtime-held lease
    /// (`RuntimeHost::renewal_refusal_for_test`), taken once.
    #[cfg(test)]
    fn take_renewal_refusal_for_test(&self) -> RuntimeHostResult<Option<SchedulerError>> {
        Ok(lock(&self.renewal_refusal_for_test, HostLocation::RenewHeldLease)?.take())
    }
}

/// Workflow #369 W-1: how often a bounded admission retries a taken guard.
const ADMISSION_CONTENTION_POLL_INTERVAL: Duration = Duration::from_millis(5);

/// Whether business capacity holds a claim of `kind` back from its grant (the pump, the
/// immediate path and a transfer). Review C-1 (#666), model H-6: a startup claim is not held
/// back (nor is the emulator control's hand-off to it since #369 S6b), so it never waits while
/// capacity refuses; the startup run's own capacity check (`prepare_package_run`) refuses it,
/// records the refusal and releases the key, as a refused startup run did before.
const fn waits_for_business_capacity(kind: ClaimKind) -> bool {
    !kind.skips_business_capacity() && !matches!(kind, ClaimKind::StartupPackage)
}

/// Workflow #369 Q-3 (5), §4.2: the `lease_busy` refusal of a Lab operation's immediate try
/// names who is in the way: on a held instance `holder_kind=<the holder's kind>`; on a free
/// instance with an eligible waiting entry `holder_kind=<its kind> queue_position=<its
/// position>`. `None` for any other refusal, which keeps the scheduler's own code.
fn lab_operation_busy(
    error: &SchedulerError,
    holder_kind: Option<ClaimKind>,
) -> Option<RuntimeHostError> {
    let detail = match error {
        SchedulerError::Busy { .. } => {
            holder_kind.map(|kind| format!("holder_kind={}", kind.as_str()))
        }
        SchedulerError::QueueAhead { kind, position } => Some(format!(
            "holder_kind={} queue_position={position}",
            kind.as_str()
        )),
        _ => return None,
    };
    let busy = RuntimeHostError::with_projection(
        actingcommand_contract::RuntimeErrorCode::LeaseBusy,
        HostLocation::SchedulerAdmission,
        error.projection(),
    );
    Some(match detail {
        Some(detail) => busy.with_native_detail(detail),
        None => busy,
    })
}

/// Q-2a: a grant to a drain-capacity kind never meets business capacity.
const fn kind_capacity(kind: ClaimKind) -> CapacityUse {
    if kind.skips_business_capacity() {
        CapacityUse::Drain
    } else {
        CapacityUse::Business
    }
}

/// The typed refusal of every device-facing path while a discovery binding is pending: the
/// discovered instance was stopped and has reported no ADB port yet. Since 0.12.200 also of an
/// instance whose emulator the start's discovery did not resolve, that refusal its cause.
pub(super) fn instance_not_running(instance: &RegisteredInstance) -> RuntimeHostResult<()> {
    let unresolved = instance.unresolved_emulator();
    if unresolved.is_none() && !instance.endpoint_pending() {
        return Ok(());
    }
    let error = RuntimeHostError::request(
        HostCode::InstanceNotRunning,
        HostLocation::RequireBoundAdbEndpoint,
        RuntimeErrorCode::InvalidRequest,
    );
    let mut error = match unresolved {
        Some(refusal) => error.with_caused_by(refusal.clone()),
        None => error.with_native_detail(format!(
            "instance_alias={}; adb_endpoint=pending; start the instance with emulator control first",
            instance.instance_alias
        )),
    };
    error.lifecycle.instance_id = Some(instance.instance_id);
    Err(error)
}

/// Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"; ruling 6 of
/// the slice's work order): the operations the host refuses on an instance whose device system
/// this build has no backend for, each with its own failure code, the one the device registry's
/// own refusal ends it with (`require_bound`), so such an instance is refused in one way wherever
/// it is met. Fix round 2: and the paths a person starts that would reach the stand-in
/// registration otherwise, each with its own failure code.
#[derive(Clone, Copy)]
pub(super) enum DeviceOperation {
    /// An input (`input_backend_open_failed`): a coordinate input (a tap, a long tap, a swipe, a
    /// drag) or a reset. Workflow #479 IOS-RUN: an iOS handset has one, through `acib`.
    Input,
    /// Workflow #479 IOS-RUN: a key or a text (`input_backend_open_failed`), which an iOS
    /// handset's input does not send: `acib` has no command for either.
    KeyOrText,
    /// A read-only capture: a read-only observe, a capture sequence, an observation's frames, a
    /// Lab or recovery look (`capture_backend_open_failed`). Workflow #479 F-3a: an iOS handset
    /// has one, through `acib`.
    Capture,
    /// Workflow #479 F-3a: a run's capture (`capture_backend_open_failed`). Workflow #479 IOS-RUN:
    /// an iOS handset has one, its frames carrying their geometry (`acib_screenshot`).
    RunCapture,
    /// Workflow #479 F-3a: a monitor's configuration, since a monitor captures on its own at each
    /// probe (`capture_backend_open_failed`); an iOS handset has none, as nothing acts on it
    /// without a person asking.
    MonitorCapture,
    /// An application command (`application_backend_operation_failed`). Workflow #479 IOS-APP:
    /// an iOS handset has one, through `acib`.
    Application,
    /// Fix round 2: a connection preparation a person asks for, a self-check
    /// (`SelfCheckInstance`; `input_backend_open_failed`, the code such a preparation ends with
    /// at its first open, the input's). An instance resume's reconnect is not refused: such an
    /// instance's resume lifts its pause and attempts no reconnect. Workflow #479 IOS-RUN: an iOS
    /// handset has one: its input's open probes the touch (`acib hid-probe`), its capture takes a
    /// frame.
    Preparation,
    /// Fix round 2: a person's drill of the instance's recovery ladder
    /// (`recovery_ladder_drill_unsupported`).
    Drill,
    /// Workflow #515 FOCUS-READ: the read of what is in front of the device (`ForegroundView`;
    /// `application_foreground_unknown`), the resumed activity and each display's window focus
    /// through adb, which an iOS handset has none of.
    ForegroundView,
}

impl DeviceOperation {
    fn code(self) -> actingcommand_contract::outcome::Code {
        match self {
            Self::Input | Self::KeyOrText | Self::Preparation => {
                actingcommand_contract::codes::DeviceSelfCheckFailure::InputBackendOpenFailed.code()
            }
            Self::Capture | Self::RunCapture | Self::MonitorCapture => {
                actingcommand_contract::codes::DeviceSelfCheckFailure::CaptureBackendOpenFailed
                    .code()
            }
            Self::Application => SharedCode::ApplicationBackendOperationFailed.code(),
            Self::Drill => HostCode::RecoveryLadderDrillUnsupported.code(),
            Self::ForegroundView => HostCode::ApplicationForegroundUnknown.code(),
        }
    }

    /// Workflow #479 F-3a (`contracts/device-binding.md`, "An iOS handset"): whether this build
    /// has a backend of this operation for a handset of `system`. An Android handset has every
    /// one; an iOS handset only the read-only capture (`acib`), and no input, run's capture,
    /// monitor, preparation or drill. Workflow #479 IOS-APP: and its application commands
    /// (`acib launch`, `acib stop`, both `--via appservice`). Workflow #479 IOS-RUN: and its
    /// coordinate inputs and reset (one `acib` child each), a run's capture and a preparation; a
    /// key, a text, a monitor and a drill it has none of.
    pub(super) const fn has_backend_on(self, system: actingcommand_contract::DeviceSystem) -> bool {
        match system {
            actingcommand_contract::DeviceSystem::Android => true,
            actingcommand_contract::DeviceSystem::Ios => matches!(
                self,
                Self::Capture
                    | Self::Application
                    | Self::Input
                    | Self::RunCapture
                    | Self::Preparation
            ),
        }
    }

    /// Workflow #479 IOS-RUN: the operation of an input of `action`: a key or a text is its own
    /// (`KeyOrText`), every other input (a coordinate input, a reset) the input's.
    pub(super) const fn of_input(action: &actingcommand_contract::InputAction) -> Self {
        match action {
            actingcommand_contract::InputAction::Key { .. }
            | actingcommand_contract::InputAction::Text { .. } => Self::KeyOrText,
            _ => Self::Input,
        }
    }
}

/// Workflow #479 IOS-RUN (`contracts/device-binding.md`, "An iOS handset", "Scheduled like any
/// instance"; the coordinator's ruling 5 in the work order): what a handset of a device system
/// needs before anything acts on it without a person asking: an input backend, a run's capture and a
/// preparation (its self-check). Lacking any one, it is inert, and nothing is scheduled on it. Until
/// 0.12.196 a foreground gate was a fourth; no input is held to the application in front any more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct SchedulingNeeds {
    pub(super) input: bool,
    pub(super) run_capture: bool,
    pub(super) preparation: bool,
}

impl SchedulingNeeds {
    /// What this build has for a handset of `system`: an Android handset all three; an iOS handset
    /// all three since Workflow #479 IOS-RUN.
    pub(super) const fn of(system: actingcommand_contract::DeviceSystem) -> Self {
        Self {
            input: DeviceOperation::Input.has_backend_on(system),
            run_capture: DeviceOperation::RunCapture.has_backend_on(system),
            preparation: DeviceOperation::Preparation.has_backend_on(system),
        }
    }

    /// Whether all three are there: only then is such a handset scheduled.
    pub(super) const fn all_met(self) -> bool {
        self.input && self.run_capture && self.preparation
    }
}

/// Workflow #479 F-2 fix round 1: the refusal of `operation` at `location` on `instance` when its
/// device system has no backend in this build (an iOS handset, bound or not): the operation's own
/// failure code ([`DeviceOperation`]) with the cause `device_system_backend_missing`, of that
/// instance, not fatal; `None` for every other instance. It is made at the front of the host's
/// admission, before anything of the instance's stand-in registration is looked at (a key table,
/// a read of its screen, the ADB baseline, a backend), and records nothing; fix round 2: also at
/// the entry of a person's self-check and ladder drill (whose own `command.rejected` the drill
/// writes). Since 0.12.200 an instance whose emulator the start's discovery did not resolve is
/// refused every operation here the same way, its cause that refusal: nothing reaches its stand-in
/// registration either. So is one held for another emulator under its number (`emulator_name.rs`),
/// but for a preparation, whose own read of the number says whether the hold still stands before it
/// opens anything.
pub(super) fn device_system_refusal(
    instance: &RegisteredInstance,
    operation: DeviceOperation,
    location: impl Into<Location>,
) -> Option<RuntimeHostError> {
    let without_emulator = if matches!(operation, DeviceOperation::Preparation) {
        instance.entry_unresolved()
    } else {
        instance.unresolved_emulator()
    };
    let cause = if let Some(refusal) = without_emulator {
        refusal.clone()
    } else if operation.has_backend_on(instance.handset_system()?) {
        // Workflow #479 F-3a: split by operation: the capture's backend and the input's.
        return None;
    } else {
        actingcommand_contract::outcome::Outcome::new(HostCode::DeviceSystemBackendMissing)
    };
    let mut error =
        RuntimeHostError::request(operation.code(), location, RuntimeErrorCode::InvalidRequest)
            .with_caused_by(cause);
    error.lifecycle.instance_id = Some(instance.instance_id);
    Some(error)
}

// Workflow #479 IOS-RUN (the coordinator's ruling 5 in rd-1123/brief-479-ios-input.md): a handset of
// a device system is scheduled only when all things scheduling needs are there: three since 0.12.196.
#[cfg(test)]
mod gate_479_ios_run_needs {
    use super::*;
    use actingcommand_contract::{DeviceSystem, InputAction};

    /// An iOS handset has an input (its coordinate inputs and reset), a run's capture and a
    /// preparation, so it is scheduled, as an Android handset is; lacking any one of the three, a
    /// system would not be; its key and text, a monitor and a drill have no backend still.
    #[test]
    fn ios_run_n1_an_ios_handset_is_scheduled_only_with_all_three_needs() {
        for system in [DeviceSystem::Android, DeviceSystem::Ios] {
            let needs = SchedulingNeeds::of(system);
            assert_eq!(
                needs,
                SchedulingNeeds {
                    input: true,
                    run_capture: true,
                    preparation: true,
                },
                "{system:?}"
            );
            assert!(needs.all_met(), "{system:?}");
        }
        let all = SchedulingNeeds::of(DeviceSystem::Ios);
        for lacking in [
            SchedulingNeeds {
                input: false,
                ..all
            },
            SchedulingNeeds {
                run_capture: false,
                ..all
            },
            SchedulingNeeds {
                preparation: false,
                ..all
            },
        ] {
            assert!(!lacking.all_met(), "{lacking:?}");
        }
        for (operation, has) in [
            (DeviceOperation::Input, true),
            (DeviceOperation::Capture, true),
            (DeviceOperation::RunCapture, true),
            (DeviceOperation::Preparation, true),
            (DeviceOperation::Application, true),
            (DeviceOperation::KeyOrText, false),
            (DeviceOperation::MonitorCapture, false),
            (DeviceOperation::Drill, false),
        ] {
            assert_eq!(operation.has_backend_on(DeviceSystem::Ios), has);
            assert!(operation.has_backend_on(DeviceSystem::Android));
        }
        for (action, key_or_text) in [
            (InputAction::Tap { x: 1, y: 2 }, false),
            (InputAction::Reset, false),
            (
                InputAction::Key {
                    key: "back".to_owned(),
                },
                true,
            ),
            (
                InputAction::Text {
                    text: "neutral".to_owned(),
                },
                true,
            ),
        ] {
            assert_eq!(
                matches!(
                    DeviceOperation::of_input(&action),
                    DeviceOperation::KeyOrText
                ),
                key_or_text,
                "{action:?}"
            );
        }
    }
}
