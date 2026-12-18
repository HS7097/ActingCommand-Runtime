// SPDX-License-Identifier: AGPL-3.0-only

//! RESUME-DEFER (0.12.164; the coordinator's rulings RD1 to RD9 and its tests T1 to T6;
//! `contracts/scheduling-pause.md`, "A member whose device another member holds"): the resume of a
//! member of a device group of several whose reconnect claim another member's lease keeps past its
//! wait lifts the pause and has its reconnect made by a claim of the Runtime's own once the device is
//! free, before the member's startup package and any other lease of it; a fenced member and an
//! instance alone on its device are refused `lease_queue_expired` as before.
//!
//! The fixture is `gate_437_g1`'s shape: instances A and B are one device group of several
//! (`device.one`, the member → device key map and the group's name as the assembly builds them) and
//! C is alone on its own device; a manual Runtime clock whose monotonic time moves only when a test
//! moves it; stuck recovery off for every instance, so a failed preparation admits no ladder; only B
//! has a startup package (the neutral package); the fake's opens report a passed native open, so a
//! preparation's self-check passes; the resident monitor loop held.
//!
//! The holder of the device. The ruling asks first for a scheduled run of A held between two steps;
//! this fixture has no policy catalog that dispatches a run of A, so the holder is, as the ruling
//! allows then, A's own resume whose reconnect holds the device: its first input open waits in the
//! fake (`open_hold`) until the test lets it go, the console's shape of resuming the members one
//! right after another. Without a catalog no dispatch of B can be made either: T1 shows the order
//! against "B's first dispatch" as the order against every lease of B, of whatever kind, granted
//! after its resume (a dispatch is such a lease).
//!
//! Each refused or deferred resume waits the product's own claim wait,
//! `CONNECTION_PREPARATION_CLAIM_WAIT_MS`; every other wait returns as soon as what it waits for is
//! seen, and `GATE_WAIT` only bounds a broken run. Neutral names only.
//!
//! Fix round 1 (T7 to T10, the review of the slice): the production shape, A, B and a third member
//! D one device group (C still alone), with the startup packages each test names. The holder of the
//! device is then a person's lease of A (a client's `AcquireLease`): it holds the device as a run of
//! A holds it between two steps, with no device step in flight, so the device's admission guard
//! stays free. A's resume's reconnect, T1 to T6's holder, holds that guard through its held open,
//! and every pause's hand-back waits for the guard whatever is queued, so a hold of B could not be
//! quiet behind it with or without this fix.

use super::gate_480_pg2b::pause_stage;
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    CONNECTION_PREPARATION_CLAIM_WAIT_MS, DiagnosticCode, InstancePauseStage,
    InstanceStuckRecovery, RecoveryTriggerStage, RequestId, RuntimeLifecyclePhase, RuntimePayload,
    SchedulerPayload, SchedulingPauseMode, SchedulingPauseReason, SchedulingPauseScope,
    StartupPackageDisposition,
};
use actingcommand_device::DeviceResourceQuiescence;
use actingcommand_scheduler::{ClaimGate, ClaimKind};
use serde_json::json;

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
/// An instance alone on its own device, beside the group.
const C: &str = "fixture-instance-c";
/// The third member of the device group of fix round 1's fixture ([`Group::start_three`]).
const D: &str = "fixture-instance-d";
const GROUP: &str = "device.one";
/// Bounds a broken run's wait only; nothing sleeps.
const GATE_WAIT: Duration = Duration::from_secs(120);
/// The holder kind the answers name while A's resume's reconnect holds the device.
const A_RECONNECT: &str = "resume_reconnect";
/// The holder kind the answers name while a person's lease of A holds the device.
const A_PERSON: &str = "client_lease";

// ---- The fixture.

/// A host whose instances A and B are the device group `GROUP` and C is alone, on a manual Runtime
/// clock, with B's startup package and its resident monitor loop held.
struct Group {
    host: Arc<RuntimeHost>,
    clock: Arc<ManualRuntimeClock>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    next_connection: AtomicU64,
    _root: TempDir,
}

/// A's resume whose reconnect holds the device, its first input open waiting in the fake until
/// [`Group::let_go`].
struct Occupant {
    go: mpsc::Sender<()>,
    resumed: thread::JoinHandle<RuntimeReceipt>,
    request: RuntimeRequest,
}

/// A person's lease of a member ([`Group::person_lease`]) and the connection it was asked on.
struct PersonLease {
    token: LeaseToken,
    connection: ConnectionId,
}

impl Group {
    /// T1 to T6's fixture: A and B one device group, C alone, a startup package on B only.
    fn start() -> Self {
        Self::start_with(&[A, B], &[B])
    }

    /// Fix round 1's fixture, the production shape: A, B and D one device group of three, C alone,
    /// with the startup packages of `startup`.
    fn start_three(startup: &[&'static str]) -> Self {
        Self::start_with(&[A, B, D], startup)
    }

    /// A host whose instances `group` are the device group `GROUP` and C is alone, with a startup
    /// package (the neutral package) on each instance of `startup`.
    fn start_with(group: &[&'static str], startup: &[&'static str]) -> Self {
        let root = TempDir::new().expect("tempdir");
        let aliases = [A, B, C]
            .into_iter()
            .chain(
                group
                    .iter()
                    .copied()
                    .filter(|alias| ![A, B, C].contains(alias)),
            )
            .collect::<Vec<_>>();
        let ids = aliases
            .iter()
            .map(|alias| (*alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let device = group
            .iter()
            .map(|alias| ids[*alias])
            .min()
            .expect("the group's members");
        let states = aliases
            .iter()
            .map(|alias| (*alias, Arc::new(FakeState::default())))
            .collect::<BTreeMap<_, _>>();
        for state in states.values() {
            // The fake's opens report a passed native open, so a preparation passes (gate_403).
            state.observed_open.store(true, Ordering::Release);
        }
        // Each startup package, the neutral package, finished on its target page.
        for alias in startup {
            states[*alias]
                .physical_task_geometry
                .store(true, Ordering::Release);
            states[*alias]
                .transition_capture_after_input
                .store(true, Ordering::Release);
        }
        let package = root.path().join("startup-package.zip");
        fs::write(&package, neutral_contained_task_package(true))
            .expect("write the startup package");
        let startup_request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(60_000))
            .expect("the startup package's request");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let config = config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(
                aliases
                    .iter()
                    .map(|alias| {
                        (
                            (*alias).to_owned(),
                            InstanceStuckRecovery {
                                enabled: false,
                                cooldown_secs: 600,
                            },
                        )
                    })
                    .collect(),
            )
            .with_startup_packages(
                startup
                    .iter()
                    .map(|alias| ((*alias).to_owned(), startup_request.clone()))
                    .collect(),
            )
            .with_device_keys(group.iter().map(|alias| (ids[*alias], device)).collect())
            .with_device_group_names(
                group
                    .iter()
                    .map(|alias| ((*alias).to_owned(), GROUP.to_owned()))
                    .collect(),
            );
        let entries = states
            .iter()
            .map(|(alias, state)| ((*alias).to_owned(), ids[alias], Arc::clone(state)))
            .collect::<Vec<_>>();
        let host = RuntimeHost::start(config, Arc::new(FakeProvider::from_entries(entries)))
            .expect("start the device group's host");
        host.hold_monitor_loop_for_test()
            .expect("hold the resident monitor loop");
        Self {
            host: Arc::new(host),
            clock,
            ids,
            states,
            next_connection: AtomicU64::new(4_000),
            _root: root,
        }
    }

    fn connection(&self) -> ConnectionId {
        ConnectionId::new(self.next_connection.fetch_add(1, Ordering::AcqRel))
            .expect("a test connection")
    }

    fn request(&self, operation: RuntimeOperation) -> RuntimeRequest {
        runtime_request(&IdentifierIssuer::new().expect("issuer"), operation)
    }

    /// `request` processed as a client's, on a connection of its own.
    fn process_request(&self, request: &RuntimeRequest) -> RuntimeReceipt {
        self.host
            .process_request_for_test(request, self.connection())
            .expect("the request's receipt")
    }

    fn process_on(&self, operation: RuntimeOperation, connection: ConnectionId) -> RuntimeReceipt {
        self.host
            .process_request_for_test(&self.request(operation), connection)
            .expect("the request's receipt")
    }

    /// A person's pause of `alias` (`stand`), as a client asks for it, once it reached `released`.
    fn hold(&self, alias: &str) {
        let paused = self.process_request(&self.request(RuntimeOperation::PauseScheduling {
            scope: instance_scope(alias),
            pause_reason: SchedulingPauseReason::new("resume_defer_hold").expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode: SchedulingPauseMode::Stand,
            expires_at_unix_ms: None,
        }));
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        wait_until("the pause reaches released", || {
            pause_stage(&self.host, alias) == Some(InstancePauseStage::Released)
        });
    }

    /// A pause of `alias` in `pause_mode` (a person's `stand`, or a tool's `quiet_or_lift` as a
    /// recording's, an installer's or a placement's hold asks for it): its answer.
    fn pause(&self, alias: &str, pause_mode: SchedulingPauseMode) -> RuntimeReceipt {
        self.process_request(&self.request(RuntimeOperation::PauseScheduling {
            scope: instance_scope(alias),
            pause_reason: SchedulingPauseReason::new("resume_defer_hold").expect("pause reason"),
            drain_timeout_ms: 1_000,
            pause_mode,
            expires_at_unix_ms: None,
        }))
    }

    /// A person's lease of `alias`: a client's `AcquireLease` on a connection of its own, granted
    /// at once on the free device, which it then holds as a run of `alias` holds it between two
    /// steps (no device step in flight, the device's admission guard free).
    fn person_lease(&self, alias: &str) -> PersonLease {
        let connection = self.connection();
        let lease = self.process_on(
            RuntimeOperation::acquire_lease(
                alias,
                IdentifierIssuer::new()
                    .expect("issuer")
                    .mint_holder_id()
                    .expect("holder"),
            ),
            connection,
        );
        let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
            panic!("a person's lease of {alias}: {lease:?}");
        };
        assert_eq!(
            self.claims(alias).0,
            Some(ClaimKind::ClientLease),
            "the person's lease holds the device"
        );
        PersonLease {
            token: token.clone(),
            connection,
        }
    }

    /// The person's lease `lease` released by its own client.
    fn end_person_lease(&self, lease: PersonLease) {
        let released = self.process_on(
            RuntimeOperation::ReleaseLease { token: lease.token },
            lease.connection,
        );
        assert_eq!(
            released.state(),
            RuntimeReceiptState::Completed,
            "{released:?}"
        );
    }

    /// The routine gate of `alias`, read now.
    fn routine_gate(&self, alias: &str) -> ClaimGate {
        self.host
            .routine_gate_for_test(alias)
            .expect("the routine gate")
    }

    /// Whether a policy dispatch of `alias` could go to its device now: the admission's own read
    /// of the device's occupancy (no holder, no eligible waiting claim of any member, no run).
    fn dispatch_could_go(&self, alias: &str) -> bool {
        self.host
            .policy_instance_free_for_test(alias)
            .expect("the device's occupancy")
    }

    /// `alias`'s startup package scheduled while a pause holds it (`enqueue_startup_claim`, one
    /// startup claim per instance): the request of its new claim, which waits behind the pause.
    fn schedule_startup(&self, alias: &str) -> RequestId {
        assert_eq!(
            self.host
                .schedule_startup_package_for_test(alias)
                .expect("schedule the startup package"),
            StartupPackageDisposition::Scheduled
        );
        self.last_queued_request()
    }

    /// How many times the claim of `request_id` was cancelled in its queue (`scheduler.denied
    /// lease.queue_cancelled` under its request).
    fn queue_cancellations(&self, request_id: RequestId) -> usize {
        self.of_request(request_id)
            .iter()
            .filter(|event| {
                matches!(
                    event.payload(),
                    EventPayload::Scheduler(SchedulerPayload::Denied(payload))
                        if payload.diagnostic_code() == DiagnosticCode::LeaseQueueCancelled
                )
            })
            .count()
    }

    /// The claim of `request_id` was cancelled once in its queue and never given the device.
    #[track_caller]
    fn assert_cancelled_never_granted(&self, request_id: RequestId) {
        let records = self.of_request(request_id);
        assert_eq!(
            self.queue_cancellations(request_id),
            1,
            "cancelled once: {records:#?}"
        );
        assert!(
            records.iter().all(|event| !matches!(
                event.event_type(),
                EventType::LeaseGranted | EventType::LeaseTransferred
            )),
            "never given the device: {records:#?}"
        );
    }

    /// Nothing of `alias`'s backends ran after `after`: no open observed, no self-check recorded
    /// and no preparation finished under the instance.
    #[track_caller]
    fn assert_nothing_prepared_of(&self, alias: &str, after: u64) {
        let records = all_events(&self.host)
            .into_iter()
            .filter(|event| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .collect::<Vec<_>>();
        assert!(
            !records.iter().any(|event| matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::DeviceSelfCheck(_))
            )),
            "no self-check of {alias}: {records:#?}"
        );
        assert!(
            !phases(&records).iter().any(|(_, phase)| matches!(
                phase,
                RuntimeLifecyclePhase::BackendOpenObserved
                    | RuntimeLifecyclePhase::InstancePreparationFinished { .. }
            )),
            "no open and no preparation of {alias}: {records:#?}"
        );
    }

    /// A resume of `alias`'s pause, with a person's word when `person_dealt_with`.
    fn resume_request(&self, alias: &str, person_dealt_with: bool) -> RuntimeRequest {
        self.request(RuntimeOperation::ResumeScheduling {
            scope: instance_scope(alias),
            expected: None,
            person_dealt_with,
        })
    }

    /// The device's holder and its waiting claims, in the queue's order.
    fn claims(&self, alias: &str) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host
            .instance_claims_for_test(alias)
            .expect("the device's claims")
    }

    /// The revision and stage of the pause `alias` holds, if it holds one.
    fn pause_of(&self, alias: &str) -> Option<(u64, InstancePauseStage)> {
        self.host
            .scheduling_pauses_for_test()
            .expect("the held pauses")
            .1
            .get(alias)
            .map(|pause| (pause.revision, pause.stage))
    }

    /// The sequence of the ledger's last record.
    fn head(&self) -> u64 {
        all_events(&self.host)
            .last()
            .map_or(0, PersistedEvent::sequence)
    }

    /// The request of the claim queued last (`scheduler.queued`).
    fn last_queued_request(&self) -> RequestId {
        all_events(&self.host)
            .iter()
            .rev()
            .find(|event| event.event_type() == EventType::SchedulerQueued)
            .and_then(|event| event.links().request_id().copied())
            .expect("the request of the claim queued last")
    }

    /// Every record of the request `request_id`, in ledger order.
    fn of_request(&self, request_id: RequestId) -> Vec<PersistedEvent> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(request_id),
                ..EventQuery::default()
            })
            .expect("the request's records")
    }

    /// The reconnect preparations of `alias` recorded after `after` (`instance_preparation_finished`
    /// at stage `connection_preparation` under the instance): each one's sequence, the request it
    /// was recorded under and whether it passed.
    fn reconnects_after(&self, alias: &str, after: u64) -> Vec<(u64, Option<RequestId>, bool)> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|(event, phase)| match phase {
                RuntimeLifecyclePhase::InstancePreparationFinished {
                    stage: RecoveryTriggerStage::ConnectionPreparation,
                    outcome,
                    ..
                } => Some((
                    event.sequence(),
                    event.links().request_id().copied(),
                    outcome.is_none(),
                )),
                _ => None,
            })
            .collect()
    }

    /// Every lease granted to `alias` after `after` (`lease.granted` or `lease.transferred` naming
    /// it): each one's sequence and the request it was granted to.
    fn grants_after(&self, alias: &str, after: u64) -> Vec<(u64, Option<RequestId>)> {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type(),
                    EventType::LeaseGranted | EventType::LeaseTransferred
                ) && event.sequence() > after
                    && event.links().instance_id() == Some(&self.ids[alias])
            })
            .map(|event| (event.sequence(), event.links().request_id().copied()))
            .collect()
    }

    /// The outcomes of the records of a deferred reconnect of `alias` written after `after` (a
    /// `device_state_observed` record carrying `scheduling_resume_reconnect_deferred`).
    fn deferrals_after(
        &self,
        alias: &str,
        after: u64,
    ) -> Vec<actingcommand_contract::outcome::Outcome> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|(_, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome, .. }
                    if outcome.code().as_str()
                        == HostCode::SchedulingResumeReconnectDeferred.as_str() =>
                {
                    Some(outcome)
                }
                _ => None,
            })
            .collect()
    }

    /// No preparation ran under the request `request_id`: no open was observed, no self-check
    /// recorded and no preparation finished.
    fn assert_nothing_prepared_under(&self, request_id: RequestId) {
        let records = self.of_request(request_id);
        assert!(
            !records.iter().any(|event| matches!(
                event.payload(),
                EventPayload::Runtime(RuntimePayload::DeviceSelfCheck(_))
            )),
            "no self-check under the resume: {records:#?}"
        );
        assert!(
            !phases(&records).iter().any(|(_, phase)| matches!(
                phase,
                RuntimeLifecyclePhase::BackendOpenObserved
                    | RuntimeLifecyclePhase::InstancePreparationFinished { .. }
            )),
            "no open and no preparation under the resume: {records:#?}"
        );
    }

    /// A's pause held (released) and then resumed: its reconnect's claim is granted and its first
    /// input open waits in the fake, so A's resume holds the device on that claim's key.
    fn occupy_with_a_resume(&self) -> Occupant {
        self.hold(A);
        let (entered, opening) = mpsc::channel();
        let (go, released) = mpsc::channel();
        *self.states[A].open_hold.lock().expect("fake open hold") = Some((entered, released));
        let request = self.resume_request(A, false);
        let sent = request.clone();
        let host = Arc::clone(&self.host);
        let connection = self.connection();
        let resumed = thread::spawn(move || {
            host.process_request_for_test(&sent, connection)
                .expect("A's resume's receipt")
        });
        opening
            .recv_timeout(GATE_WAIT)
            .expect("A's reconnect holds its first input open");
        assert_eq!(
            self.claims(A).0,
            Some(ClaimKind::ResumeReconnect),
            "A's resume's reconnect holds the device"
        );
        Occupant {
            go,
            resumed,
            request,
        }
    }

    /// Lets A's held open go on; A's resume's receipt, once its reconnect released its key.
    fn let_go(&self, occupant: Occupant) -> RuntimeReceipt {
        occupant.go.send(()).expect("A's open goes on");
        let receipt = occupant.resumed.join().expect("A's resume's thread");
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "A's own resume is answered with its own reconnect: {receipt:?}"
        );
        receipt
    }

    fn assert_runs(&self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime keeps running"
        );
    }

    /// The Host close of a host with a fenced member, whose own close is not these tests' subject.
    fn close_unchecked(self) {
        self.assert_runs();
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("a thread still holds the host");
        };
        let _closed = host.close();
    }

    fn close(self) {
        self.assert_runs();
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("a thread still holds the host");
        };
        host.close().expect("close the device group's host");
    }
}

fn instance_scope(alias: &str) -> SchedulingPauseScope {
    SchedulingPauseScope::Instance {
        instance_alias: alias.to_owned(),
    }
}

/// The answer of a resume whose reconnect was deferred: Completed, a self-check whose two sides
/// are not ok with no values and no failure code, and `scheduling_resume_reconnect_deferred`
/// (`holder_kind` `holder_kind`, `timeout_ms` the claim's wait) as the one cause of its success
/// code.
#[track_caller]
fn assert_deferred(receipt: &RuntimeReceipt, holder_kind: &str) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let Some(RuntimeResult::SchedulingResumed {
        selfcheck: Some(selfcheck),
        ..
    }) = receipt.result()
    else {
        panic!("a resume with its self-check: {receipt:?}");
    };
    assert!(!selfcheck.capture.ok && !selfcheck.touch.ok, "{receipt:?}");
    assert_eq!(
        (
            selfcheck.capture.width,
            selfcheck.capture.height,
            selfcheck.capture.capture_backend.as_deref()
        ),
        (None, None, None),
        "{receipt:?}"
    );
    assert_eq!(
        (
            selfcheck.touch.backend.as_deref(),
            selfcheck.touch.max_x,
            selfcheck.touch.max_y
        ),
        (None, None, None),
        "{receipt:?}"
    );
    assert_eq!(selfcheck.failure_code, None, "{receipt:?}");
    let [cause] = receipt.outcome().causes() else {
        panic!("one cause of the resume: {receipt:?}");
    };
    let cause = cause.outcome();
    assert_eq!(
        cause.code().as_str(),
        HostCode::SchedulingResumeReconnectDeferred.as_str(),
        "{receipt:?}"
    );
    assert_eq!(
        cause.value("holder_kind"),
        Some(&json!(holder_kind)),
        "{receipt:?}"
    );
    assert_eq!(
        cause.value("timeout_ms"),
        Some(&json!(CONNECTION_PREPARATION_CLAIM_WAIT_MS)),
        "{receipt:?}"
    );
}

/// The refusal of the resume `request` as before: Denied `lease_queue_expired` (`QueueExpired`),
/// its outcome naming the holder's kind `holder_kind` and the claim's wait.
#[track_caller]
fn assert_refused_as_before(
    group: &Group,
    receipt: &RuntimeReceipt,
    request: &RuntimeRequest,
    holder_kind: &str,
) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    let error = receipt
        .error_projection()
        .expect("the refusal's projection");
    assert_eq!(error.code, RuntimeErrorCode::QueueExpired, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        "lease_queue_expired",
        "{receipt:?}"
    );
    let outcome = group
        .host
        .failure_outcome_for_test(request.request_id())
        .expect("the refused requests")
        .expect("the refusal's outcome");
    assert_eq!(
        outcome.value("holder_kind"),
        Some(&json!(holder_kind)),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("timeout_ms"),
        Some(&json!(CONNECTION_PREPARATION_CLAIM_WAIT_MS)),
        "{outcome:?}"
    );
}

/// From now on every input open of `state` fails in a way the preparation rule calls recoverable
/// (`gate_369_s6clow`'s): with stuck recovery off, it admits no ladder.
fn fail_input_opens(state: &FakeState) {
    *state.input_open_error.lock().expect("input open error") = Some(
        DeviceError::transient("fixture input handshake failed")
            .with_diagnostic(
                DeviceErrorCategory::Handshake,
                crate::codes::HostLocation::DeviceRegistryInputOperation,
            )
            .with_diagnostic_context(
                "adb_shell_input",
                crate::codes::HostLocation::OpenInput,
                DeviceErrorSensitivity::Internal,
            )
            .with_resource_summary(DeviceResourceQuiescence::Confirmed, 1),
    );
}

/// B paused (released) with its startup claim queued behind the pause; the claim's request.
fn b_held_with_its_startup_claim(group: &Group) -> RequestId {
    group.hold(B);
    assert_eq!(
        group
            .host
            .schedule_startup_package_for_test(B)
            .expect("schedule B's startup package"),
        StartupPackageDisposition::Scheduled
    );
    assert_eq!(
        group.claims(B),
        (None, vec![ClaimKind::StartupPackage]),
        "B's startup claim waits behind B's pause"
    );
    group.last_queued_request()
}

// ---- T1.

/// T1 (RD1 to RD3). B's pause is `released` and its startup claim waits behind it; A's resume's
/// reconnect holds the device (the ruling's fallback for a run of A, see the module documentation).
/// B's resume: its claim's wait ends and it is answered Completed, the cause
/// `scheduling_resume_reconnect_deferred` with `holder_kind` the holder's kind; B holds no pause
/// any more; no open, self-check or preparation ran under B's resume; the lift wrote its one record
/// of that outcome; the reconnect's claim waits in the device's queue behind B's startup claim, which
/// is ahead of it by priority. Once A lets the device go, B's first lease is the reconnect's, its
/// preparation passes, and every other lease of B (its startup package's first among them; a
/// dispatch would be another) is granted after that preparation, by ledger sequence.
#[test]
fn resume_defer_t1_a_member_resumed_while_another_holds_the_device_reconnects_first() {
    let group = Group::start();
    let startup = b_held_with_its_startup_claim(&group);
    let occupant = group.occupy_with_a_resume();
    let before = group.head();

    let resume = group.resume_request(B, false);
    let resumed = group.process_request(&resume);

    assert_deferred(&resumed, A_RECONNECT);
    assert_eq!(group.pause_of(B), None, "B's pause is lifted");
    group.assert_nothing_prepared_under(resume.request_id());
    let deferrals = group.deferrals_after(B, before);
    let [deferral] = deferrals.as_slice() else {
        panic!("one record of the lift: {deferrals:?}");
    };
    assert_eq!(deferral.value("holder_kind"), Some(&json!(A_RECONNECT)));
    assert_eq!(
        deferral.value("timeout_ms"),
        Some(&json!(CONNECTION_PREPARATION_CLAIM_WAIT_MS))
    );
    assert_eq!(
        group.claims(B),
        (
            Some(ClaimKind::ResumeReconnect),
            vec![ClaimKind::StartupPackage, ClaimKind::ResumeReconnect]
        ),
        "A holds the device; B's startup claim and its deferred reconnect wait"
    );
    assert!(
        group.reconnects_after(B, before).is_empty(),
        "no reconnect of B while A holds the device"
    );
    assert!(
        group.grants_after(B, before).is_empty(),
        "nothing of B is granted while A holds the device"
    );

    group.let_go(occupant);
    wait_until("B's startup claim is granted", || {
        group
            .grants_after(B, before)
            .iter()
            .any(|(_, request)| *request == Some(startup))
    });
    wait_until("the device is idle", || group.claims(B) == (None, vec![]));

    let reconnects = group.reconnects_after(B, before);
    let Some(&(prepared, Some(reconnect), true)) = reconnects.first() else {
        panic!("B's reconnect, which passed, first: {reconnects:?}");
    };
    let reconnect_records = group
        .of_request(reconnect)
        .iter()
        .map(PersistedEvent::event_type)
        .collect::<Vec<_>>();
    assert!(
        reconnect_records.contains(&EventType::SchedulerQueued),
        "the reconnect's claim waited in the device's queue: {reconnect_records:?}"
    );
    let grants = group.grants_after(B, before);
    let Some((first, first_request)) = grants.first().copied() else {
        panic!("leases of B: {grants:?}");
    };
    assert_eq!(
        first_request,
        Some(reconnect),
        "B's first lease after its resume is its reconnect's: {grants:?}"
    );
    assert!(first < prepared, "{grants:?}");
    assert!(
        grants
            .iter()
            .skip(1)
            .all(|(sequence, _)| *sequence > prepared),
        "every other lease of B follows its reconnect's preparation: {grants:?}"
    );
    let startup_granted = grants
        .iter()
        .find(|(_, request)| *request == Some(startup))
        .map(|(sequence, _)| *sequence)
        .expect("the grant of B's startup claim");
    assert!(
        prepared < startup_granted,
        "B's reconnect's preparation comes before its startup package"
    );
    group.close();
}

// ---- T2.

/// T2 (RD4). B is fenced (before A's resume) and its pause is `released`; A's resume's reconnect
/// holds the device. B's resume is a person's re-proof of its close, so it is refused
/// `lease_queue_expired` as before, naming the holder's kind: B's pause has not moved (revision and
/// stage), nothing of B waits in the queue and no record of a deferred reconnect was written.
#[test]
fn resume_defer_t2_a_fenced_member_is_still_refused() {
    let group = Group::start();
    group.hold(B);
    group
        .host
        .fence_instance_for_test(B)
        .expect("fence B for a failure of its own");
    let held = group.pause_of(B);
    let occupant = group.occupy_with_a_resume();
    let before = group.head();

    let resume = group.resume_request(B, false);
    let refused = group.process_request(&resume);

    assert_refused_as_before(&group, &refused, &resume, A_RECONNECT);
    assert_eq!(group.pause_of(B), held, "B's pause did not move");
    assert_eq!(
        group.claims(B),
        (Some(ClaimKind::ResumeReconnect), vec![]),
        "nothing of B waits for the device"
    );
    assert!(group.deferrals_after(B, before).is_empty());
    group.let_go(occupant);
    assert!(group.reconnects_after(B, before).is_empty());
    group.close_unchecked();
}

// ---- T3.

/// T3 (RD4). C, alone on its device, is paused (`released`) and a person's lease of C holds C's
/// device. C's resume is refused `lease_queue_expired` as before (`holder_kind` `client_lease`): C's
/// pause has not moved, nothing of C waits and no record of a deferred reconnect was written.
#[test]
fn resume_defer_t3_an_instance_alone_on_its_device_is_refused_as_before() {
    let group = Group::start();
    group.hold(C);
    let connection = group.connection();
    let lease = group.process_on(
        RuntimeOperation::acquire_lease(
            C,
            IdentifierIssuer::new()
                .expect("issuer")
                .mint_holder_id()
                .expect("holder"),
        ),
        connection,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
        panic!("a person's lease of C: {lease:?}");
    };
    let held = group.pause_of(C);
    let before = group.head();

    let resume = group.resume_request(C, false);
    let refused = group.process_request(&resume);

    assert_refused_as_before(&group, &refused, &resume, "client_lease");
    assert_eq!(group.pause_of(C), held, "C's pause did not move");
    assert_eq!(
        group.claims(C),
        (Some(ClaimKind::ClientLease), vec![]),
        "nothing of C waits for its device"
    );
    assert!(group.deferrals_after(C, before).is_empty());
    let released = group.process_on(
        RuntimeOperation::ReleaseLease {
            token: token.clone(),
        },
        connection,
    );
    assert_eq!(
        released.state(),
        RuntimeReceiptState::Completed,
        "{released:?}"
    );
    group.close();
}

// ---- T4.

/// T4 (RD1, RD2; the console's shape: the members resumed one right after another). A and B are
/// paused (`released`); A's resume's reconnect holds the device when B's resume comes. B's resume is
/// deferred (`holder_kind` `resume_reconnect`) and its reconnect waits in the queue; A's own resume
/// is then answered with its own reconnect, which passed; B's reconnect is granted only after A's
/// reconnect's preparation and passes.
#[test]
fn resume_defer_t4_a_member_resumed_while_another_members_resume_reconnects_is_deferred() {
    let group = Group::start();
    group.hold(B);
    let occupant = group.occupy_with_a_resume();
    let a_request = occupant.request.request_id();
    let before = group.head();

    let resume = group.resume_request(B, false);
    let resumed = group.process_request(&resume);

    assert_deferred(&resumed, A_RECONNECT);
    assert_eq!(group.pause_of(B), None, "B's pause is lifted");
    assert_eq!(
        group.claims(B),
        (
            Some(ClaimKind::ResumeReconnect),
            vec![ClaimKind::ResumeReconnect]
        ),
        "A's reconnect holds the device and B's waits"
    );

    let a_resumed = group.let_go(occupant);
    assert!(
        matches!(
            a_resumed.result(),
            Some(RuntimeResult::SchedulingResumed {
                selfcheck: Some(actingcommand_contract::SchedulingResumeSelfCheck {
                    failure_code: None,
                    ..
                }),
                ..
            })
        ),
        "A's resume reports its own reconnect: {a_resumed:?}"
    );
    wait_until("B's reconnect", || {
        !group.reconnects_after(B, before).is_empty()
    });
    wait_until("the device is idle", || group.claims(B) == (None, vec![]));

    let a_reconnects = group.reconnects_after(A, before);
    let [(a_prepared, a_under, true)] = a_reconnects.as_slice() else {
        panic!("A's one reconnect, which passed: {a_reconnects:?}");
    };
    assert_eq!(*a_under, Some(a_request), "under A's resume");
    let reconnects = group.reconnects_after(B, before);
    let [(prepared, Some(reconnect), true)] = reconnects.as_slice() else {
        panic!("one reconnect of B, which passed: {reconnects:?}");
    };
    let granted = group
        .grants_after(B, before)
        .iter()
        .find(|(_, request)| *request == Some(*reconnect))
        .map(|(sequence, _)| *sequence)
        .expect("the grant of B's reconnect");
    assert!(
        *a_prepared < granted && granted < *prepared,
        "B's reconnect follows A's: A prepared at {a_prepared}, B granted at {granted}, B \
         prepared at {prepared}"
    );
    group.close();
}

// ---- T5.

/// T5 (RD7). As T1, with every input open of B failing once B's resume was answered: B's deferred
/// reconnect fails its preparation (recorded under its claim's request, the failure kept, so B
/// stays unavailable) and, with no ladder, cancels B's startup claim (`scheduler.denied
/// lease.queue_cancelled`) before its key's release, so that claim never gets the device. The resume
/// is not rolled back: B holds no pause.
#[test]
fn resume_defer_t5_a_failed_deferred_reconnect_cancels_the_startup_claim_and_keeps_the_lift() {
    let group = Group::start();
    let startup = b_held_with_its_startup_claim(&group);
    let occupant = group.occupy_with_a_resume();
    let before = group.head();

    let resume = group.resume_request(B, false);
    let resumed = group.process_request(&resume);
    assert_deferred(&resumed, A_RECONNECT);
    fail_input_opens(&group.states[B]);

    group.let_go(occupant);
    wait_until("B's reconnect", || {
        !group.reconnects_after(B, before).is_empty()
    });
    wait_until("the device is idle", || group.claims(B) == (None, vec![]));

    let reconnects = group.reconnects_after(B, before);
    let [(_, Some(_), false)] = reconnects.as_slice() else {
        panic!("one reconnect of B, which failed: {reconnects:?}");
    };
    let startup_records = group.of_request(startup);
    assert_eq!(
        startup_records
            .iter()
            .filter(|event| matches!(
                event.payload(),
                EventPayload::Scheduler(SchedulerPayload::Denied(payload))
                    if payload.diagnostic_code() == DiagnosticCode::LeaseQueueCancelled
            ))
            .count(),
        1,
        "B's startup claim is cancelled once: {startup_records:#?}"
    );
    assert!(
        startup_records.iter().all(|event| !matches!(
            event.event_type(),
            EventType::LeaseGranted | EventType::LeaseTransferred
        )),
        "B's startup claim never gets the device"
    );
    assert_eq!(
        group.pause_of(B),
        None,
        "the resume is not rolled back: B holds no pause"
    );
    group.close();
}

// ---- T6.

/// T6 (RD5). B is paused (`released`) and waits for a person; A's resume's reconnect holds the
/// device. B's resume with a person's word (`person_dealt_with`) is deferred: answered Completed
/// with the deferral's cause; B's wait for a person has ended and B holds no pause, both before
/// anything of B's reconnect ran; once A lets the device go, B's reconnect runs and passes.
#[test]
fn resume_defer_t6_a_resume_with_a_persons_word_ends_the_wait_and_defers_the_reconnect() {
    let group = Group::start();
    group.hold(B);
    group
        .host
        .record_person_required_for_test(B, "notice", "person_required:test:resume_defer")
        .expect("B waits for a person");
    assert!(
        group
            .host
            .person_required_for_test(B)
            .expect("B's wait")
            .0
            .is_some(),
        "B waits for a person"
    );
    let occupant = group.occupy_with_a_resume();
    // A person's word never comes in the millisecond the page was met.
    group.clock.advance(1);
    let before = group.head();

    let resume = group.resume_request(B, true);
    let resumed = group.process_request(&resume);

    assert_deferred(&resumed, A_RECONNECT);
    assert!(
        group
            .host
            .person_required_for_test(B)
            .expect("B's wait")
            .0
            .is_none(),
        "the person's word ended B's wait"
    );
    assert_eq!(group.pause_of(B), None, "B's pause is lifted");
    assert!(
        group.reconnects_after(B, before).is_empty(),
        "B's reconnect is deferred"
    );
    assert_eq!(
        group.claims(B),
        (
            Some(ClaimKind::ResumeReconnect),
            vec![ClaimKind::ResumeReconnect]
        ),
        "B's reconnect waits for the device"
    );

    group.let_go(occupant);
    wait_until("B's reconnect", || {
        !group.reconnects_after(B, before).is_empty()
    });
    wait_until("the device is idle", || group.claims(B) == (None, vec![]));
    let reconnects = group.reconnects_after(B, before);
    let [(_, Some(_), true)] = reconnects.as_slice() else {
        panic!("one reconnect of B, which passed: {reconnects:?}");
    };
    group.close();
}

// ---- T7 to T10: fix round 1, on the production shape (A, B and D one device, C alone).

/// The answer of a pause quiet within its caller's time: Completed, `SchedulingPaused` with its
/// drain, and no cause (neither standing nor lifted).
#[track_caller]
fn assert_quiet(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::SchedulingPaused {
                drained: Some(_),
                ..
            })
        ),
        "{receipt:?}"
    );
    assert!(
        receipt.outcome().causes().is_empty(),
        "a pause quiet in its caller's time has no cause: {receipt:?}"
    );
}

/// The answer of a resume whose own reconnect ran at once and passed: Completed, its self-check
/// with no failure code, and no cause (nothing deferred).
#[track_caller]
fn assert_reconnected(receipt: &RuntimeReceipt) {
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::SchedulingResumed {
                selfcheck: Some(actingcommand_contract::SchedulingResumeSelfCheck {
                    failure_code: None,
                    ..
                }),
                ..
            })
        ),
        "{receipt:?}"
    );
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        receipt.outcome().causes().is_empty(),
        "nothing deferred: {receipt:?}"
    );
}

/// T7 (fix round 1, the review's M1; S1). A, B and D are one device; B's pause is `released` and a
/// person's lease of A holds the device. B's resume is deferred (`holder_kind` `client_lease`), and
/// the record of its lift names the resume's request (`request_id`). A tool's hold of B
/// (`quiet_or_lift`, as a recording's, an installer's or a placement's) is then answered Completed
/// and quiet, at stage `released`: it cancelled B's deferred claim (`scheduler.denied
/// lease.queue_cancelled`, never granted), and A's lease still holds the device. Released while A
/// still holds the device, B is deferred once more; held and released again once A's lease ended,
/// B finds the device free and is reconnected at once under its own resume. No reconnect of B ran
/// for the cancelled claims.
#[test]
fn resume_defer_t7_a_tools_hold_of_a_deferred_member_is_quiet_and_its_release_reconnects() {
    let group = Group::start_three(&[]);
    group.hold(B);
    let person = group.person_lease(A);
    let before = group.head();

    let resume = group.resume_request(B, false);
    let resumed = group.process_request(&resume);
    assert_deferred(&resumed, A_PERSON);
    let first_claim = group.last_queued_request();
    let deferrals = group.deferrals_after(B, before);
    let [deferral] = deferrals.as_slice() else {
        panic!("one record of the lift: {deferrals:?}");
    };
    assert_eq!(
        deferral.value("request_id"),
        Some(&json!(resume.request_id())),
        "the record names the resume's request"
    );
    assert_eq!(
        group.claims(B),
        (
            Some(ClaimKind::ClientLease),
            vec![ClaimKind::ResumeReconnect]
        ),
        "A's lease holds the device and B's deferred reconnect waits"
    );

    let held = group.pause(B, SchedulingPauseMode::QuietOrLift);
    assert_quiet(&held);
    assert_eq!(
        group.pause_of(B).map(|(_, stage)| stage),
        Some(InstancePauseStage::Released),
        "the tool's hold is quiet"
    );
    group.assert_cancelled_never_granted(first_claim);
    assert_eq!(
        group.claims(B),
        (Some(ClaimKind::ClientLease), vec![]),
        "A's lease still holds the device and nothing of B waits"
    );

    let again = group.resume_request(B, false);
    let deferred_again = group.process_request(&again);
    assert_deferred(&deferred_again, A_PERSON);
    let second_claim = group.last_queued_request();
    assert_ne!(
        second_claim, first_claim,
        "a new claim of the second resume"
    );
    assert_eq!(
        group.claims(B),
        (
            Some(ClaimKind::ClientLease),
            vec![ClaimKind::ResumeReconnect]
        ),
        "B's reconnect is deferred once more"
    );

    assert_quiet(&group.pause(B, SchedulingPauseMode::QuietOrLift));
    group.assert_cancelled_never_granted(second_claim);
    group.end_person_lease(person);
    assert_eq!(group.claims(B), (None, vec![]), "the device is free");
    assert!(
        group.reconnects_after(B, before).is_empty(),
        "no reconnect of B ran for the cancelled claims"
    );

    let last = group.resume_request(B, false);
    let reconnected = group.process_request(&last);
    assert_reconnected(&reconnected);
    let reconnects = group.reconnects_after(B, before);
    let [(_, under, true)] = reconnects.as_slice() else {
        panic!("one reconnect of B, which passed: {reconnects:?}");
    };
    assert_eq!(
        *under,
        Some(last.request_id()),
        "under B's last resume, at once"
    );
    group.close();
}

/// T8 (fix round 1, the review's M1). As T7's start, a person's pause of B (`stand`) instead: it
/// does not wait for A's lease; it is answered Completed with no standing cause, at stage
/// `released`, B's deferred claim cancelled and never granted. A's lease then ends: the device is
/// free and nothing of B waits for it; B's backends were never opened (no open, no self-check, no
/// preparation, no lease of B), and B's pause stands as it was.
#[test]
fn resume_defer_t8_a_persons_pause_of_a_deferred_member_is_released_without_waiting() {
    let group = Group::start_three(&[]);
    group.hold(B);
    let person = group.person_lease(A);
    let before = group.head();
    let resumed = group.process_request(&group.resume_request(B, false));
    assert_deferred(&resumed, A_PERSON);
    let claim = group.last_queued_request();

    let paused = group.pause(B, SchedulingPauseMode::Stand);
    assert_quiet(&paused);
    let held = group.pause_of(B);
    assert_eq!(
        held.map(|(_, stage)| stage),
        Some(InstancePauseStage::Released),
        "B's pause is released while A's lease still holds the device"
    );
    group.assert_cancelled_never_granted(claim);
    assert_eq!(
        group.claims(B),
        (Some(ClaimKind::ClientLease), vec![]),
        "A's lease still holds the device and nothing of B waits"
    );

    group.end_person_lease(person);
    assert_eq!(
        group.claims(B),
        (None, vec![]),
        "the device is free and nothing of B waits for it"
    );
    assert!(
        group.reconnects_after(B, before).is_empty(),
        "no preparation of B"
    );
    assert!(group.grants_after(B, before).is_empty(), "no lease of B");
    group.assert_nothing_prepared_of(B, before);
    assert_eq!(group.pause_of(B), held, "B's pause stands as it was");
    group.close();
}

/// T9 (fix round 1, the review's test gap; RD3, read directly). As T7's start: B is deferred behind
/// a person's lease of A. While its claim waits, B holds no pause and yet its routine gate is
/// closed (D's stays open), and a dispatch of B could not go to its device. A's lease ended, B's
/// deferred reconnect has the device and holds its first input open in the fake: the granted claim
/// no longer holds B's gate, and no dispatch of B, nor of D, could go to the device while it runs.
/// Once it passed and the device is idle, a dispatch of B could go. No dispatch is sent: this
/// fixture has no policy catalog (module documentation), so the admission's own read of the device
/// stands for one.
#[test]
fn resume_defer_t9_a_deferred_members_gate_and_device_stay_held_until_its_reconnect_ran() {
    let group = Group::start_three(&[]);
    group.hold(B);
    let person = group.person_lease(A);
    let before = group.head();
    let resumed = group.process_request(&group.resume_request(B, false));
    assert_deferred(&resumed, A_PERSON);

    assert_eq!(group.pause_of(B), None, "B holds no pause");
    assert_eq!(
        group.routine_gate(B),
        ClaimGate::RoutineHeld,
        "B's deferred reconnect keeps its routine gate closed"
    );
    assert_eq!(
        group.routine_gate(D),
        ClaimGate::Open,
        "another member's gate is its own"
    );
    assert!(
        !group.dispatch_could_go(B),
        "a dispatch of B finds its device held"
    );

    let (entered, opening) = mpsc::channel();
    let (go, released) = mpsc::channel();
    *group.states[B].open_hold.lock().expect("fake open hold") = Some((entered, released));
    group.end_person_lease(person);
    opening
        .recv_timeout(GATE_WAIT)
        .expect("B's deferred reconnect holds its first input open");
    assert_eq!(
        group.claims(B).0,
        Some(ClaimKind::ResumeReconnect),
        "B's deferred reconnect holds the device"
    );
    assert_eq!(
        group.routine_gate(B),
        ClaimGate::Open,
        "the granted claim no longer holds B's gate"
    );
    assert!(
        !group.dispatch_could_go(B),
        "no dispatch of B while its reconnect runs"
    );
    assert!(
        !group.dispatch_could_go(D),
        "nor of another member of its device"
    );

    go.send(()).expect("B's open goes on");
    wait_until("B's reconnect", || {
        !group.reconnects_after(B, before).is_empty()
    });
    wait_until("the device is idle", || group.claims(B) == (None, vec![]));
    let reconnects = group.reconnects_after(B, before);
    let [(_, Some(_), true)] = reconnects.as_slice() else {
        panic!("one reconnect of B, which passed: {reconnects:?}");
    };
    assert_eq!(group.routine_gate(B), ClaimGate::Open);
    assert!(
        group.dispatch_could_go(B),
        "once the reconnect ran, a dispatch of B could go"
    );
    group.close();
}

/// T10 (fix round 1, the review's S4). A, B and D are one device; A and B are paused (`released`)
/// and each has its startup claim waiting behind its pause. B's startup package scheduled again
/// replaces B's claim alone (`enqueue_startup_claim`): B's first claim is cancelled once and never
/// granted, A's is not cancelled. B's startup claims then cancelled as a stop or a failed
/// preparation cancels them (`cancel_queued_startup_claims`): B's second claim is cancelled, A's is
/// not, and A's waits alone.
#[test]
fn resume_defer_t10_a_members_startup_claims_are_cancelled_without_another_members() {
    let group = Group::start_three(&[A, B]);
    group.hold(A);
    group.hold(B);
    let a_claim = group.schedule_startup(A);
    let b_first = group.schedule_startup(B);
    assert_eq!(
        group.claims(B),
        (
            None,
            vec![ClaimKind::StartupPackage, ClaimKind::StartupPackage]
        ),
        "A's and B's startup claims wait behind their pauses"
    );

    let b_second = group.schedule_startup(B);
    group.assert_cancelled_never_granted(b_first);
    assert_eq!(
        group.queue_cancellations(a_claim),
        0,
        "A's startup claim is not B's to replace"
    );
    assert_eq!(
        group.claims(B),
        (
            None,
            vec![ClaimKind::StartupPackage, ClaimKind::StartupPackage]
        ),
        "A's claim and B's new one wait"
    );

    group
        .host
        .cancel_queued_startup_claims_for_test(B)
        .expect("cancel B's startup claims");
    group.assert_cancelled_never_granted(b_second);
    assert_eq!(
        group.queue_cancellations(a_claim),
        0,
        "A's startup claim is not B's to cancel"
    );
    assert_eq!(
        group.claims(A),
        (None, vec![ClaimKind::StartupPackage]),
        "A's startup claim still waits"
    );
    group.close();
}
