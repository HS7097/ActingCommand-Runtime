// SPDX-License-Identifier: AGPL-3.0-only

//! PAUSE-EXPIRY (`contracts/scheduling-pause.md`, "Persistence and expiry"; `runtime-client` 28):
//! a tool's instance hold that its request gave a deadline is lifted by the Runtime at that
//! deadline, on the Runtime's clock, by the lease sweep.
//!
//! The fixture: instances A and B are one device group of several (`device.one`), C and D are each
//! alone on a device and capture through the Nemu IPC, so both are outside the multi-Nemu gate (a
//! hand-back closes their session); a manual Runtime clock that moves only when a test moves it;
//! stuck recovery off; the fake's opens report a passed native open, so a preparation's self-check
//! passes; the resident monitor loop held; a failed lift rests a minute of the clock. The lease
//! sweep runs on its own beside the ticks a test runs (`pause_expiry_tick_for_test`).
//!
//! - T1: C outside the gate: held released with a deadline (the status carries it on a connection
//!   that is not the console's, and not on the console's), nothing one millisecond before it; at it
//!   the hold is lifted, one `scheduling_pause_expired` (`pause_reason`, `due_at_unix_ms`,
//!   `pause_stage` released), then a reconnect that passed, a passed self-check and an open gate.
//! - T2: B, a member of the device group, waits while A's lease holds the device, nothing queued
//!   behind it, and is lifted and reconnected once the lease ends.
//! - T3: C's hold restored at a start, with its deadline, is lifted and reconnected at it.
//! - T4: a start does not restore C's hold whose deadline came (its line and its record) and
//!   restores B's with its deadline.
//! - T5: C resumed and held again with a later deadline before the first: nothing at the first,
//!   the lift at the second.
//! - T6: a blackout that covers the instances holds the lift until its first tick after it.
//! - T7: one injected failure of a lift stops neither the sweep nor the Runtime: the other hold is
//!   lifted, the failed one is held until its rest has passed and then lifted by the sweep.
//! - T8: refusals: a deadline on the global scope, on a person's pause, out of its bounds, on an
//!   instance held already (with or without a deadline); both bounds are taken.
//! - T9: a person's pause without a deadline displaces C's released hold: the new reason, mode and
//!   revision, no deadline, `scheduling_pause_displaced` its cause and record, nothing lifted at the
//!   old deadline.
//! - T10, T11: a pause without a deadline displaces C's hold still handing its device back, a
//!   person's (`stand`) and a tool's (`quiet_or_lift`): the hold's request answers Completed with
//!   `scheduling_pause_displaced` (`pause_stage` paused), the new pause runs its own stages to
//!   `released` once the device is free, and nothing lifts it at the old deadline.

use super::gate_386_sr4a3::{once, silence_manifest};
use super::gate_511_hostdesk1::{bound, status_of};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ConfigSettingChange, DeviceSelfCheckStatus, InstancePauseStage, InstancePauseState,
    InstanceStuckRecovery, RecoveryTriggerStage, RequestId, RuntimeChannel, RuntimeLifecyclePhase,
    RuntimePayload, SchedulingDrainSummary, SchedulingPauseMode, SchedulingPauseReason,
    SchedulingPauseScope,
};
use actingcommand_scheduler::{ClaimGate, ClaimKind};
use serde_json::{Value, json};

const A: &str = POLICY_INSTANCE_ALIAS;
const B: &str = POLICY_INSTANCE_ALIAS_B;
const C: &str = "fixture-instance-c";
const D: &str = "fixture-instance-d";
const GROUP: &str = "device.one";
const MINUTE_MS: u64 = 60_000;
const DAY_MS: u64 = 86_400_000;
/// A failed lift's rest in these tests (`SCHEDULING_PAUSE_RETRY_INTERVAL`'s test seam), longer
/// than any kernel wait of a preparation moves the clock.
const REST_MS: u64 = 60_000;
/// The reason of every hold with a deadline here.
const HOLD: &str = "agent.hold";

// ---- The fixture.

struct Expiring {
    host: Arc<RuntimeHost>,
    clock: Arc<ManualRuntimeClock>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    next_connection: AtomicU64,
    root: TempDir,
    blackouts: bool,
}

/// A person's lease of an instance and the connection it was asked on.
struct PersonLease {
    token: LeaseToken,
    connection: ConnectionId,
}

impl Expiring {
    fn start() -> Self {
        Self::start_with(false)
    }

    /// With `blackouts`, the configuration actingd assembles from the shipped defaults, whose key
    /// table holds `scheduling.blackout.host`.
    fn start_with(blackouts: bool) -> Self {
        let root = TempDir::new().expect("tempdir");
        let ids = [A, B, C, D]
            .into_iter()
            .map(|alias| (alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = [A, B, C, D]
            .into_iter()
            .map(|alias| (alias, Arc::new(FakeState::default())))
            .collect::<BTreeMap<_, _>>();
        for state in states.values() {
            state.observed_open.store(true, Ordering::Release);
        }
        // Two instances capture through the Nemu IPC: both are outside the multi-Nemu gate.
        for alias in [C, D] {
            *states[alias].backends.lock().expect("fake backends") =
                Some(("adb_shell_input".to_owned(), "nemu_ipc".to_owned()));
        }
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = Self::host(&root, &clock, &ids, &states, blackouts);
        Self {
            host: Arc::new(host),
            clock,
            ids,
            states,
            next_connection: AtomicU64::new(6_000),
            root,
            blackouts,
        }
    }

    fn host(
        root: &TempDir,
        clock: &Arc<ManualRuntimeClock>,
        ids: &BTreeMap<&'static str, InstanceId>,
        states: &BTreeMap<&'static str, Arc<FakeState>>,
        blackouts: bool,
    ) -> RuntimeHost {
        let device = [A, B]
            .iter()
            .map(|alias| ids[alias])
            .min()
            .expect("the group's members");
        let mut config = config(root)
            .with_runtime_clock(clock.clone())
            .with_scheduling_pause_retry_for_test(Duration::from_millis(REST_MS))
            .with_stuck_recovery(
                [A, B, C, D]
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
            .with_device_keys([A, B].iter().map(|alias| (ids[alias], device)).collect())
            .with_device_group_names(
                [A, B]
                    .iter()
                    .map(|alias| ((*alias).to_owned(), GROUP.to_owned()))
                    .collect(),
            );
        if blackouts {
            config = config.with_config_manifest(silence_manifest(json!({}), json!([]), &[]));
        }
        let entries = states
            .iter()
            .map(|(alias, state)| ((*alias).to_owned(), ids[alias], Arc::clone(state)))
            .collect::<Vec<_>>();
        let host = RuntimeHost::start(config, Arc::new(FakeProvider::from_entries(entries)))
            .expect("start the host");
        host.hold_monitor_loop_for_test()
            .expect("hold the resident monitor loop");
        host
    }

    /// The host closed and started again on the same state root, the clock first moved to
    /// `at_unix_ms` when given.
    fn restart(self, at_unix_ms: Option<u64>) -> Self {
        let Self {
            host,
            clock,
            ids,
            states,
            root,
            blackouts,
            ..
        } = self;
        assert!(
            host.fatal_error().expect("runtime health").is_none(),
            "the Runtime ran before its restart"
        );
        let Ok(host) = Arc::try_unwrap(host) else {
            panic!("a thread still holds the host");
        };
        host.close().expect("close the host");
        if let Some(at_unix_ms) = at_unix_ms {
            advance(&clock, at_unix_ms);
        }
        let host = Self::host(&root, &clock, &ids, &states, blackouts);
        Self {
            host: Arc::new(host),
            clock,
            ids,
            states,
            next_connection: AtomicU64::new(7_000),
            root,
            blackouts,
        }
    }

    fn now(&self) -> u64 {
        self.clock.sample().expect("the clock").unix_ms
    }

    fn advance_to(&self, at_unix_ms: u64) {
        advance(&self.clock, at_unix_ms);
    }

    fn connection(&self) -> ConnectionId {
        ConnectionId::new(self.next_connection.fetch_add(1, Ordering::AcqRel))
            .expect("a test connection")
    }

    fn request(&self, operation: RuntimeOperation) -> RuntimeRequest {
        runtime_request(&IdentifierIssuer::new().expect("issuer"), operation)
    }

    /// `operation` processed as a client's, on a connection of its own.
    fn send(&self, operation: RuntimeOperation) -> RuntimeReceipt {
        self.host
            .process_request_for_test(&self.request(operation), self.connection())
            .expect("the request's receipt")
    }

    /// `operation` processed on a thread of its own, its receipt when joined.
    fn send_aside(&self, operation: RuntimeOperation) -> thread::JoinHandle<RuntimeReceipt> {
        let host = Arc::clone(&self.host);
        let request = self.request(operation);
        let connection = self.connection();
        thread::spawn(move || {
            host.process_request_for_test(&request, connection)
                .expect("the request's receipt")
        })
    }

    /// A raw request frame whose operation is `operation` as JSON, past the request's own check,
    /// as a client of another build could send it.
    fn send_wire(&self, operation: Value) -> RuntimeReceipt {
        let mut wire =
            serde_json::to_value(self.request(RuntimeOperation::Health)).expect("request JSON");
        wire["operation"] = operation;
        let request = serde_json::from_value::<RuntimeRequest>(wire).expect("the frame decodes");
        self.host
            .process_request_for_test(&request, self.connection())
            .expect("the request's receipt")
    }

    /// A tool's hold of `alias` with the deadline `expires_at_unix_ms`.
    fn hold(&self, alias: &str, expires_at_unix_ms: u64) -> RuntimeReceipt {
        self.send(pause(
            alias,
            HOLD,
            SchedulingPauseMode::QuietOrLift,
            Some(expires_at_unix_ms),
        ))
    }

    /// The revision, stage and reason of the pause `alias` holds, if it holds one.
    fn pause_of(&self, alias: &str) -> Option<(u64, InstancePauseStage, String)> {
        self.host
            .scheduling_pauses_for_test()
            .expect("the held pauses")
            .1
            .get(alias)
            .map(|pause| {
                (
                    pause.revision,
                    pause.stage,
                    pause.pause_reason.as_str().to_owned(),
                )
            })
    }

    /// The pause of `alias` as a `Status` on a connection that is not the console's answers it.
    fn status_pause(&self, alias: &str) -> Option<InstancePauseState> {
        let receipt = self.send(RuntimeOperation::status());
        let Some(RuntimeResult::Status { status }) = receipt.result() else {
            panic!("a status: {receipt:?}");
        };
        status
            .instances()
            .iter()
            .find(|instance| instance.instance_alias() == alias)
            .and_then(|instance| instance.pause().cloned())
    }

    fn tick(&self) {
        self.host
            .pause_expiry_tick_for_test()
            .expect("one tick of the lift at a deadline");
    }

    /// A person's lease of `alias`, granted at once on the free device.
    fn person_lease(&self, alias: &str) -> PersonLease {
        let connection = self.connection();
        let lease = self
            .host
            .process_request_for_test(
                &self.request(RuntimeOperation::acquire_lease(
                    alias,
                    IdentifierIssuer::new()
                        .expect("issuer")
                        .mint_holder_id()
                        .expect("holder"),
                )),
                connection,
            )
            .expect("the lease's receipt");
        let Some(RuntimeResult::LeaseGranted { token }) = lease.result() else {
            panic!("a person's lease of {alias}: {lease:?}");
        };
        PersonLease {
            token: token.clone(),
            connection,
        }
    }

    fn end_person_lease(&self, lease: PersonLease) {
        let released = self
            .host
            .process_request_for_test(
                &self.request(RuntimeOperation::ReleaseLease { token: lease.token }),
                lease.connection,
            )
            .expect("the release's receipt");
        assert_eq!(
            released.state(),
            RuntimeReceiptState::Completed,
            "{released:?}"
        );
    }

    fn claims(&self, alias: &str) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host
            .instance_claims_for_test(alias)
            .expect("the device's claims")
    }

    /// `ConfigureSettings` of one key while the Runtime runs.
    fn configure(&self, key: &str, value: Value) {
        let receipt = self.send(RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes: vec![ConfigSettingChange {
                key: key.to_owned(),
                value: Some(value),
            }],
        });
        assert_eq!(
            receipt.state(),
            RuntimeReceiptState::Completed,
            "{receipt:?}"
        );
    }

    /// The sequence of the ledger's last record.
    fn head(&self) -> u64 {
        all_events(&self.host)
            .last()
            .map_or(0, PersistedEvent::sequence)
    }

    /// The `device_state_observed` records of `alias` carrying `code` after `after`: each one's
    /// sequence and outcome.
    fn moments_after(&self, alias: &str, code: HostCode, after: u64) -> Vec<(u64, Outcome)> {
        let events = all_events(&self.host);
        phases(&events)
            .into_iter()
            .filter(|(event, _)| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|(event, phase)| match phase {
                RuntimeLifecyclePhase::DeviceStateObserved { outcome, .. }
                    if outcome.code().as_str() == code.as_str() =>
                {
                    Some((event.sequence(), outcome))
                }
                _ => None,
            })
            .collect()
    }

    /// The reconnect preparations of `alias` recorded after `after`: each one's request and whether
    /// it passed.
    fn reconnects_after(&self, alias: &str, after: u64) -> Vec<(Option<RequestId>, bool)> {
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
                } => Some((event.links().request_id().copied(), outcome.is_none())),
                _ => None,
            })
            .collect()
    }

    /// The statuses of the device self-checks of `alias` recorded after `after`.
    fn self_checks_after(&self, alias: &str, after: u64) -> Vec<DeviceSelfCheckStatus> {
        all_events(&self.host)
            .iter()
            .filter(|event| {
                event.sequence() > after && event.links().instance_id() == Some(&self.ids[alias])
            })
            .filter_map(|event| match event.payload() {
                EventPayload::Runtime(RuntimePayload::DeviceSelfCheck(check)) => {
                    Some(check.status())
                }
                _ => None,
            })
            .collect()
    }

    /// `alias`'s hold was lifted at `deadline` after `before`: one `scheduling_pause_expired` of
    /// the stage `released`, then the instance's reconnect on a claim of the Runtime's own, which
    /// passed with its self-check, and its routine gate open.
    #[track_caller]
    fn assert_lifted_and_reconnected(&self, alias: &str, deadline: u64, before: u64) {
        let moments = self.moments_after(alias, HostCode::SchedulingPauseExpired, before);
        let [(at, moment)] = moments.as_slice() else {
            panic!("one record of the lift of {alias}: {moments:?}");
        };
        assert_expired(moment, deadline, "released");
        wait_until("the reconnect after the lift", || {
            !self.reconnects_after(alias, *at).is_empty()
        });
        let reconnects = self.reconnects_after(alias, *at);
        assert!(
            reconnects
                .iter()
                .all(|(request, passed)| *passed && request.is_some()),
            "the reconnect passed on its claim's request: {reconnects:?}"
        );
        assert!(
            self.self_checks_after(alias, *at)
                .contains(&DeviceSelfCheckStatus::Passed),
            "a passed self-check of {alias}"
        );
        assert_eq!(
            self.host
                .routine_gate_for_test(alias)
                .expect("the routine gate"),
            ClaimGate::Open,
            "{alias} is back with the scheduler"
        );
    }

    fn assert_runs(&self) {
        assert!(
            self.host.fatal_error().expect("runtime health").is_none(),
            "the Runtime keeps running"
        );
    }

    fn close(self) {
        self.assert_runs();
        let Ok(host) = Arc::try_unwrap(self.host) else {
            panic!("a thread still holds the host");
        };
        host.close().expect("close the host");
    }
}

/// Moves `clock` on to `at_unix_ms`; a clock already there (a kernel wait of a preparation moves
/// it too) is left as it is.
fn advance(clock: &ManualRuntimeClock, at_unix_ms: u64) {
    let now = clock.sample().expect("the clock").unix_ms;
    if at_unix_ms > now {
        clock.advance(at_unix_ms - now);
    }
}

fn instance_scope(alias: &str) -> SchedulingPauseScope {
    SchedulingPauseScope::Instance {
        instance_alias: alias.to_owned(),
    }
}

fn pause(
    alias: &str,
    reason: &str,
    pause_mode: SchedulingPauseMode,
    expires_at_unix_ms: Option<u64>,
) -> RuntimeOperation {
    RuntimeOperation::PauseScheduling {
        scope: instance_scope(alias),
        pause_reason: SchedulingPauseReason::new(reason).expect("pause reason"),
        drain_timeout_ms: 1_000,
        pause_mode,
        expires_at_unix_ms,
    }
}

/// Completed with no cause: the pause was quiet within its caller's time.
#[track_caller]
fn assert_quiet(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(receipt.outcome().causes().is_empty(), "{receipt:?}");
}

/// Denied with `code`.
#[track_caller]
fn assert_denied(receipt: &RuntimeReceipt, code: &str) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
}

/// The one cause of `receipt`'s success code, `code`.
#[track_caller]
fn one_cause(receipt: &RuntimeReceipt, code: HostCode) -> Outcome {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    let [cause] = receipt.outcome().causes() else {
        panic!("one cause: {receipt:?}");
    };
    let cause = cause.outcome().clone();
    assert_eq!(cause.code().as_str(), code.as_str(), "{receipt:?}");
    cause
}

/// `moment` says the hold `HOLD` with the deadline `deadline` ended in stage `stage`.
#[track_caller]
fn assert_expired(moment: &Outcome, deadline: u64, stage: &str) {
    assert_eq!(
        moment.value("pause_reason"),
        Some(&json!(HOLD)),
        "{moment:?}"
    );
    assert_eq!(
        moment.value("due_at_unix_ms"),
        Some(&json!(deadline)),
        "{moment:?}"
    );
    assert_eq!(
        moment.value("pause_stage"),
        Some(&json!(stage)),
        "{moment:?}"
    );
}

// ---- The tests.

#[test]
fn pause_expiry_t1_a_released_hold_outside_the_gate_is_lifted_and_reconnected_at_its_deadline() {
    let held = Expiring::start();
    assert!(
        !held
            .host
            .keeps_device_session_for_test(C)
            .expect("C's session gate"),
        "C is outside the multi-Nemu gate: its hand-back closes its session"
    );
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let (revision, stage, _) = held.pause_of(C).expect("C is held");
    assert_eq!(stage, InstancePauseStage::Released);
    let answered = held.status_pause(C).expect("C's pause in the status");
    assert_eq!(answered.expires_at_unix_ms, Some(deadline));
    assert_eq!(answered.pause_mode, Some(SchedulingPauseMode::QuietOrLift));
    // The console's connection is answered as a reader of revision 27 reads it.
    let mut ui = bound(&held.host, RuntimeChannel::Ui);
    let console = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    let console_pause = console
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == C)
        .and_then(|instance| instance.pause().cloned())
        .expect("C's pause in the console's status");
    assert_eq!(console_pause.expires_at_unix_ms, None);
    drop(ui);
    // One millisecond before its deadline nothing moves.
    held.advance_to(deadline - 1);
    held.tick();
    assert_eq!(
        held.pause_of(C).map(|(revision, ..)| revision),
        Some(revision)
    );
    let before = held.head();
    held.advance_to(deadline);
    wait_until("C's hold is lifted at its deadline", || {
        held.pause_of(C).is_none()
    });
    held.assert_lifted_and_reconnected(C, deadline, before);
    held.close();
}

#[test]
fn pause_expiry_t2_a_device_group_member_is_lifted_and_reconnected_once_its_device_is_free() {
    let held = Expiring::start();
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(B, deadline));
    let lease = held.person_lease(A);
    held.advance_to(deadline);
    held.tick();
    held.tick();
    assert!(
        held.pause_of(B).is_some(),
        "B waits while A holds the device"
    );
    let (holder, waiting) = held.claims(B);
    assert_eq!(holder, Some(ClaimKind::ClientLease));
    assert!(
        !waiting.contains(&ClaimKind::ResumeReconnect),
        "nothing queued behind A's lease: {waiting:?}"
    );
    let before = held.head();
    held.end_person_lease(lease);
    wait_until("B's hold is lifted once its device is free", || {
        held.pause_of(B).is_none()
    });
    held.assert_lifted_and_reconnected(B, deadline, before);
    held.close();
}

#[test]
fn pause_expiry_t3_a_hold_restored_at_a_start_is_lifted_and_reconnected_at_its_deadline() {
    let held = Expiring::start();
    let deadline = held.now() + 2 * MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let held = held.restart(None);
    let (revision, stage, reason) = held.pause_of(C).expect("C's hold is restored");
    assert_eq!(
        (revision, stage, reason.as_str()),
        (1, InstancePauseStage::Released, HOLD)
    );
    assert_eq!(
        held.status_pause(C)
            .and_then(|pause| pause.expires_at_unix_ms),
        Some(deadline),
        "restored with its deadline"
    );
    let before = held.head();
    held.advance_to(deadline);
    wait_until("the restored hold is lifted at its deadline", || {
        held.pause_of(C).is_none()
    });
    held.assert_lifted_and_reconnected(C, deadline, before);
    held.close();
}

#[test]
fn pause_expiry_t4_a_start_drops_a_hold_whose_deadline_came_and_restores_one_before_its_own() {
    let held = Expiring::start();
    let now = held.now();
    let (short, long) = (now + MINUTE_MS, now + 3 * MINUTE_MS);
    assert_quiet(&held.hold(C, short));
    assert_quiet(&held.hold(B, long));
    let held = held.restart(Some(short));
    let lines = held.host.scheduling_pause_restore().to_vec();
    let expired = lines
        .iter()
        .filter(|line| line.is(HostCode::SchedulingPauseExpired))
        .collect::<Vec<_>>();
    let [line] = expired.as_slice() else {
        panic!("one line of a hold not restored: {lines:?}");
    };
    assert_eq!(line.value("alias"), Some(&json!(C)), "{lines:?}");
    assert_expired(line, short, "released");
    assert!(
        lines
            .iter()
            .any(|line| line.is(HostCode::SchedulingPauseRestored)
                && line.value("alias") == Some(&json!(B))),
        "B's hold is restored: {lines:?}"
    );
    assert!(held.pause_of(C).is_none(), "C's hold is not restored");
    let records = held.moments_after(C, HostCode::SchedulingPauseExpired, 0);
    let [(_, record)] = records.as_slice() else {
        panic!("one record of C's hold not restored: {records:?}");
    };
    assert_expired(record, short, "released");
    assert_eq!(
        held.pause_of(B)
            .map(|(revision, stage, _)| (revision, stage)),
        Some((1, InstancePauseStage::Released))
    );
    assert_eq!(
        held.status_pause(B)
            .and_then(|pause| pause.expires_at_unix_ms),
        Some(long),
        "B's hold comes back with its deadline"
    );
    held.close();
}

#[test]
fn pause_expiry_t5_a_hold_whose_revision_and_deadline_changed_is_not_lifted_at_the_old_deadline() {
    let held = Expiring::start();
    let first = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, first));
    let resumed = held.send(RuntimeOperation::ResumeScheduling {
        scope: instance_scope(C),
        expected: None,
        person_dealt_with: false,
    });
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    let second = first + MINUTE_MS;
    assert_quiet(&held.hold(C, second));
    let (revision, ..) = held.pause_of(C).expect("C held again");
    let before = held.head();
    held.advance_to(first);
    held.tick();
    assert_eq!(
        held.pause_of(C).map(|(revision, ..)| revision),
        Some(revision),
        "nothing at the old deadline"
    );
    assert!(
        held.moments_after(C, HostCode::SchedulingPauseExpired, before)
            .is_empty()
    );
    held.advance_to(second);
    wait_until("the hold is lifted at its own deadline", || {
        held.pause_of(C).is_none()
    });
    held.assert_lifted_and_reconnected(C, second, before);
    held.close();
}

#[test]
fn pause_expiry_t6_a_blackout_holds_the_lift_until_its_first_tick_after_it() {
    let held = Expiring::start_with(true);
    let now = held.now();
    let deadline = now + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let blackout_until = deadline + MINUTE_MS;
    held.configure(
        "scheduling.blackout.host",
        json!([once("expiry.blackout", now, blackout_until)]),
    );
    held.advance_to(deadline);
    held.tick();
    held.advance_to(blackout_until - 1);
    held.tick();
    assert!(held.pause_of(C).is_some(), "no lift inside the blackout");
    let before = held.head();
    assert!(
        held.moments_after(C, HostCode::SchedulingPauseExpired, 0)
            .is_empty()
    );
    held.advance_to(blackout_until + 1);
    wait_until("the hold is lifted after the blackout", || {
        held.pause_of(C).is_none()
    });
    held.assert_lifted_and_reconnected(C, deadline, before);
    held.close();
}

#[test]
fn pause_expiry_t7_a_failed_lift_stops_nothing_and_is_tried_again_after_its_rest() {
    let held = Expiring::start();
    // One deadline for both, with room for the first hold's hand-back.
    let deadline = held.now() + 2 * MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    assert_quiet(&held.hold(D, deadline));
    held.host
        .fail_next_pause_expiries_for_test(1)
        .expect("one failure injected");
    let before = held.head();
    held.advance_to(deadline);
    // The sweep's own ticks: one lift fails, the other goes on.
    wait_until("one hold lifted beside the failed lift", || {
        [C, D]
            .iter()
            .filter(|alias| held.pause_of(alias).is_none())
            .count()
            == 1
    });
    let failed = if held.pause_of(C).is_some() { C } else { D };
    let lifted = if failed == C { D } else { C };
    held.assert_lifted_and_reconnected(lifted, deadline, before);
    held.assert_runs();
    // Within its rest (the clock has not moved on) the failed lift is not tried again, tick after
    // tick.
    for _ in 0..3 {
        held.tick();
    }
    assert!(held.pause_of(failed).is_some(), "{failed} rests");
    held.assert_runs();
    // After its rest the sweep, still running, lifts it.
    held.advance_to(held.now() + REST_MS);
    wait_until("the failed lift is tried again by the sweep", || {
        held.pause_of(failed).is_none()
    });
    held.assert_lifted_and_reconnected(failed, deadline, before);
    held.close();
}

#[test]
fn pause_expiry_t8_a_deadline_is_refused_where_it_is_not_taken() {
    let held = Expiring::start();
    let now = held.now();
    assert_denied(
        &held.send_wire(json!({
            "operation": "pause_scheduling",
            "scope": {"kind": "global"},
            "pause_reason": HOLD,
            "drain_timeout_ms": 1_000,
            "pause_mode": "quiet_or_lift",
            "expires_at_unix_ms": now + MINUTE_MS,
        })),
        "invalid_scheduling_pause_expiry_scope",
    );
    assert_denied(
        &held.send_wire(json!({
            "operation": "pause_scheduling",
            "scope": {"kind": "instance", "instance_alias": C},
            "pause_reason": HOLD,
            "drain_timeout_ms": 1_000,
            "pause_mode": "stand",
            "expires_at_unix_ms": now + MINUTE_MS,
        })),
        "invalid_scheduling_pause_expiry_mode",
    );
    // One millisecond inside either bound, each read off the clock just before its request.
    let below = held.now() + MINUTE_MS - 1;
    assert_denied(&held.hold(C, below), "invalid_scheduling_pause_expiry");
    let above = held.now() + DAY_MS + 1;
    assert_denied(&held.hold(C, above), "invalid_scheduling_pause_expiry");
    let (global, instances) = held.host.scheduling_pauses_for_test().expect("pauses");
    assert!(
        global.is_none() && instances.is_empty(),
        "nothing was paused"
    );
    // Both bounds are taken, each read off the clock just before its request.
    let earliest = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, earliest));
    let latest = held.now() + DAY_MS;
    assert_quiet(&held.hold(D, latest));
    // A held instance meets a hold with a deadline as before, whatever holds it.
    assert_denied(
        &held.hold(C, held.now() + 2 * MINUTE_MS),
        "scheduling_already_paused",
    );
    assert_quiet(&held.send(pause(A, "person.stop", SchedulingPauseMode::Stand, None)));
    assert_denied(
        &held.hold(A, held.now() + 2 * MINUTE_MS),
        "scheduling_already_paused",
    );
    assert_eq!(
        held.pause_of(A).map(|(_, _, reason)| reason),
        Some("person.stop".to_owned())
    );
    held.close();
}

#[test]
fn pause_expiry_t9_a_pause_without_a_deadline_displaces_a_released_hold() {
    let held = Expiring::start();
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let (revision, ..) = held.pause_of(C).expect("C is held");
    let before = held.head();
    let displacing = held.send(pause(C, "person.stop", SchedulingPauseMode::Stand, None));
    let cause = one_cause(&displacing, HostCode::SchedulingPauseDisplaced);
    assert_expired(&cause, deadline, "released");
    let Some(RuntimeResult::SchedulingPaused {
        revision: answered,
        drained,
        ..
    }) = displacing.result()
    else {
        panic!("a pause: {displacing:?}");
    };
    assert_eq!(*answered, revision + 1);
    assert_eq!(
        *drained,
        Some(SchedulingDrainSummary {
            finished: 0,
            cancelled: 0,
        })
    );
    assert_eq!(
        held.pause_of(C),
        Some((
            revision + 1,
            InstancePauseStage::Released,
            "person.stop".to_owned()
        ))
    );
    let status = held.status_pause(C).expect("C's pause in the status");
    assert_eq!(
        (status.pause_mode, status.expires_at_unix_ms),
        (Some(SchedulingPauseMode::Stand), None)
    );
    let records = held.moments_after(C, HostCode::SchedulingPauseDisplaced, before);
    let [(_, record)] = records.as_slice() else {
        panic!("one record of the displacement: {records:?}");
    };
    assert_expired(record, deadline, "released");
    held.advance_to(deadline + MINUTE_MS);
    held.tick();
    assert_eq!(
        held.pause_of(C).map(|(revision, ..)| revision),
        Some(revision + 1),
        "nothing lifts the person's pause"
    );
    assert!(
        held.moments_after(C, HostCode::SchedulingPauseExpired, before)
            .is_empty()
    );
    held.close();
}

/// T10, T11: a pause of `mode` without a deadline displaces C's hold while it still hands its
/// device back (a person's lease of C holds the device).
fn displace_a_hold_handing_back(mode: SchedulingPauseMode) {
    let held = Expiring::start();
    let lease = held.person_lease(C);
    let deadline = held.now() + 2 * MINUTE_MS;
    let hold = held.send_aside(pause(
        C,
        HOLD,
        SchedulingPauseMode::QuietOrLift,
        Some(deadline),
    ));
    wait_until("the hold hands the device back", || {
        held.pause_of(C)
            .is_some_and(|(_, stage, _)| stage == InstancePauseStage::Paused)
    });
    let (revision, ..) = held.pause_of(C).expect("C is held");
    let displacing = held.send_aside(pause(C, "displacing.stop", mode, None));
    let displaced = hold.join().expect("the hold's thread");
    let cause = one_cause(&displaced, HostCode::SchedulingPauseDisplaced);
    assert_expired(&cause, deadline, "paused");
    wait_until("the displacing pause holds C", || {
        held.pause_of(C).is_some_and(|(held_revision, _, reason)| {
            held_revision == revision + 1 && reason == "displacing.stop"
        })
    });
    held.end_person_lease(lease);
    let answered = displacing.join().expect("the displacing pause's thread");
    let cause = one_cause(&answered, HostCode::SchedulingPauseDisplaced);
    assert_expired(&cause, deadline, "paused");
    assert_eq!(
        held.pause_of(C),
        Some((
            revision + 1,
            InstancePauseStage::Released,
            "displacing.stop".to_owned()
        ))
    );
    let status = held.status_pause(C).expect("C's pause in the status");
    assert_eq!(
        (status.pause_mode, status.expires_at_unix_ms),
        (Some(mode), None)
    );
    held.advance_to(deadline + MINUTE_MS);
    held.tick();
    assert_eq!(
        held.pause_of(C).map(|(revision, ..)| revision),
        Some(revision + 1),
        "nothing lifts the displacing pause at the old deadline"
    );
    assert!(
        held.moments_after(C, HostCode::SchedulingPauseExpired, 0)
            .is_empty()
    );
    held.close();
}

#[test]
fn pause_expiry_t10_a_persons_pause_displaces_a_hold_still_handing_its_device_back() {
    displace_a_hold_handing_back(SchedulingPauseMode::Stand);
}

#[test]
fn pause_expiry_t11_a_tools_hold_without_a_deadline_displaces_a_hold_still_handing_its_device_back()
{
    displace_a_hold_handing_back(SchedulingPauseMode::QuietOrLift);
}
