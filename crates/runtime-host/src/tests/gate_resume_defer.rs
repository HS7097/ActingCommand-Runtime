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
use actingcommand_scheduler::ClaimKind;
use serde_json::json;

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
/// An instance alone on its own device, beside the group.
const C: &str = "fixture-instance-c";
const GROUP: &str = "device.one";
/// Bounds a broken run's wait only; nothing sleeps.
const GATE_WAIT: Duration = Duration::from_secs(120);
/// The holder kind the answers name while A's resume's reconnect holds the device.
const A_RECONNECT: &str = "resume_reconnect";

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

impl Group {
    fn start() -> Self {
        let root = TempDir::new().expect("tempdir");
        let ids = BTreeMap::from([(A, instance_id()), (B, instance_id()), (C, instance_id())]);
        let device = ids[A].min(ids[B]);
        let states = [A, B, C]
            .into_iter()
            .map(|alias| (alias, Arc::new(FakeState::default())))
            .collect::<BTreeMap<_, _>>();
        for state in states.values() {
            // The fake's opens report a passed native open, so a preparation passes (gate_403).
            state.observed_open.store(true, Ordering::Release);
        }
        // B's startup package, the neutral package, finished on its target page.
        states[B]
            .physical_task_geometry
            .store(true, Ordering::Release);
        states[B]
            .transition_capture_after_input
            .store(true, Ordering::Release);
        let package = root.path().join("startup-package.zip");
        fs::write(&package, neutral_contained_task_package(true))
            .expect("write the startup package");
        let startup = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(60_000))
            .expect("the startup package's request");
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let config = config(&root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(
                [A, B, C]
                    .into_iter()
                    .map(|alias| {
                        (
                            alias.to_owned(),
                            InstanceStuckRecovery {
                                enabled: false,
                                cooldown_secs: 600,
                            },
                        )
                    })
                    .collect(),
            )
            .with_startup_packages(BTreeMap::from([(B.to_owned(), startup)]))
            .with_device_keys(BTreeMap::from([(ids[A], device), (ids[B], device)]))
            .with_device_group_names(BTreeMap::from([
                (A.to_owned(), GROUP.to_owned()),
                (B.to_owned(), GROUP.to_owned()),
            ]));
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
        }));
        assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
        wait_until("the pause reaches released", || {
            pause_stage(&self.host, alias) == Some(InstancePauseStage::Released)
        });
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
