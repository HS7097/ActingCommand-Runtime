// SPDX-License-Identifier: AGPL-3.0-only

//! PAUSE-EXPIRY (`contracts/scheduling-pause.md`, "Persistence and expiry"; `runtime-client` 28):
//! a tool's instance hold that its request gave a deadline is lifted by the Runtime at that
//! deadline, on the Runtime's clock, by the lease sweep.
//!
//! The fixture: instances A and B are one device group of several (`device.one`), C and D are each
//! alone on a device and capture through the Nemu IPC, so both are outside the multi-Nemu gate (a
//! hand-back closes their session); every instance on a bound device endpoint of its own, as a
//! configured instance is (fix round 1: so a preparation writes its `device.self_check` records,
//! which an instance without one never gets); a manual Runtime clock that moves only when a test
//! moves it (and a preparation's kernel waits); stuck recovery off; the fake's opens report a passed
//! native open, so a preparation's self-check passes; the resident monitor loop held; a failed lift
//! rests an hour of the clock (fix round 1: far past whatever a preparation's kernel waits move
//! it). A person's lease held while a test moves the clock is renewed as its holder renews it, in
//! steps shorter than the test configuration's lease time to live (fix round 1: unrenewed, it
//! lapsed). The lease sweep runs on its own beside the ticks a test runs
//! (`pause_expiry_tick_for_test`).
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
//! - T8: refusals: a deadline on the global scope, on a person's pause, out of its bounds (fix
//!   round 1: the deadline given and both bounds in its values), on an instance a person's pause
//!   holds; both bounds are taken.
//! - T9 (fix round 1): a person's pause displaces C's released hold while a person's lease uses C:
//!   it runs its own stages and waits for the lease (`paused`, not `released` at once), one
//!   `scheduling_pause_displaced` record, then answers Completed with no cause; the new reason,
//!   mode and revision, no deadline, nothing lifted at the old deadline.
//! - T10: a person's pause displaces C's hold still handing its device back: the hold's request
//!   answers Completed with `scheduling_pause_displaced` (`pause_stage` paused), the person's pause
//!   runs its own stages to `released` once the device is free and answers with no cause, and
//!   nothing lifts it at the old deadline.
//! - T11 (fix round 1): a tool's pause, with a deadline or without one, of C held with a deadline:
//!   Denied `scheduling_pause_held_until_deadline`, the hold's reason and deadline its values on a
//!   connection not bound to the console and none on the console's; the hold unchanged.
//! - T12 (fix round 1, the review's F1): C's first hold waits in its hand-back; its deadline lifts
//!   it, a second hold takes C and a person's pause displaces that one; then the first hold's
//!   request goes on: it answers `scheduling_pause_expired`, the second `scheduling_pause_displaced`,
//!   the person's pause no cause; the Runtime keeps running and D is held as usual.
//! - T13 (fix round 1, the review's F4): a person's pause displaces C's hold while that hold's
//!   hand-back closes C's session; a person's resume of it then takes the reconnect path (its claim
//!   waits behind the close) and reconnects C (fix round 2: the reconnect opened C's session again,
//!   which its claim's lease end closes once more outside the multi-Nemu gate).
//! - T14 (fix round 2, the review's G2 (a)), C keeping its session: a person's pause copies the
//!   table while C's hold waits in its hand-back; before it takes the table itself the hold's
//!   stages reach `released` and its request ends quiet: no end is noted, and the record of the
//!   displacement says `released`.
//! - T15 (fix round 2, the review's G2 (b)), C keeping its session: the lift at the deadline looks
//!   at the table while C's hold waits in its hand-back; before it lifts the pause the hold's stages
//!   reach `released` and its request ends quiet: no end is noted, and the record says `released`.
//! - T16 (fix round 2, the review's G3): a Lab connection that came through the console reads C's
//!   deadline, which a recording's start reads to refuse the pause, and the pause it would send is
//!   refused with the holding pause's values. A console gets deadlines only on the Status that
//!   asks for them (revision 49); a takeover-like reason does not give a person's pause one.

use super::gate_386_sr4a3::{once, silence_manifest};
use super::gate_511_hostdesk1::{bound, status_asked, status_of};
use super::instance_workers::{all_events, phases, wait_until};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    ChannelVia, ConfigSettingChange, DeviceSelfCheckStatus, InstancePauseStage, InstancePauseState,
    InstanceStuckRecovery, RecoveryTriggerStage, RequestId, RuntimeChannel,
    RuntimeControlPlaneStatus, RuntimeLifecyclePhase, RuntimePayload, SchedulingDrainSummary,
    SchedulingPauseMode, SchedulingPauseReason, SchedulingPauseScope,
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
/// A failed lift's rest in these tests (`SCHEDULING_PAUSE_RETRY_INTERVAL`'s test seam). Fix round
/// 1: an hour, so that whatever a preparation's kernel waits move the clock while T7's ticks within
/// the rest run, the rest has not passed (a minute could pass).
const REST_MS: u64 = 3_600_000;
/// The reason of every hold with a deadline here.
const HOLD: &str = "agent.hold";
/// Fix round 1: the reason of T12's second hold.
const SECOND: &str = "agent.second";
/// Fix round 1: how far the clock moves at most between two renewals of a person's lease, below the
/// 5 s lease time to live of the test configuration (`support::startup::config`).
const LEASE_STEP_MS: u64 = 2_000;
/// Test plan v2.2 §2.1 guard 3: the one bound of a cross-thread wait in this file, the longest a
/// hook holds a thread and a test waits for a hook to be reached (fix round 2: the guard's name).
const GATE_WAIT: Duration = Duration::from_secs(60);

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
        Self::start_on(blackouts, true)
    }

    /// Fix round 2 (the review's G2): the fixture with no instance capturing through the Nemu IPC,
    /// so that C and D, each alone on its device, keep their sessions (the multi-Nemu gate's other
    /// side): a hold's hand-back with nothing in its way reaches `released` at once, without the
    /// close a mark of a lift could hold back.
    fn start_keeping_sessions() -> Self {
        Self::start_on(false, false)
    }

    /// The fixture, C and D capturing through the Nemu IPC when `nemu`.
    fn start_on(blackouts: bool, nemu: bool) -> Self {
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
        if nemu {
            for alias in [C, D] {
                *states[alias].backends.lock().expect("fake backends") =
                    Some(("adb_shell_input".to_owned(), "nemu_ipc".to_owned()));
            }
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
        // Fix round 1: each on a bound device endpoint, as a configured instance is, so its
        // preparations write `device.self_check` and its availability follows them.
        let host = RuntimeHost::start(
            config,
            Arc::new(FakeProvider::from_entries(entries).with_device_endpoints()),
        )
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

    /// Fix round 1: the renewal of `lease` on its own connection, as its holder renews it; the
    /// renewed token takes the old one's place.
    fn renew(&self, lease: &mut PersonLease) {
        let renewed = self
            .host
            .process_request_for_test(
                &self.request(RuntimeOperation::RenewLease {
                    token: lease.token.clone(),
                }),
                lease.connection,
            )
            .expect("the renewal's receipt");
        let Some(RuntimeResult::LeaseRenewed { token }) = renewed.result() else {
            panic!("a renewed lease: {renewed:?}");
        };
        lease.token = token.clone();
    }

    /// Fix round 1 (the CI run of 3017098f, T2: a person's lease held while the clock moved a
    /// minute lapsed, its release refused `lease_expired`): the clock moved on to `at_unix_ms` while
    /// a person holds `lease`, as in production its holder keeps it: in steps of at most
    /// [`LEASE_STEP_MS`], below the lease's time to live, the lease renewed after each.
    fn advance_holding(&self, lease: &mut PersonLease, at_unix_ms: u64) {
        while self.now() < at_unix_ms {
            self.advance_to(at_unix_ms.min(self.now() + LEASE_STEP_MS));
            self.renew(lease);
        }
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
        // The lift takes the pause out of the table first and writes its record after it, both
        // under the persist gate (`lift_expired_pause`), which a reader of the table does not
        // take: a caller that saw the pause gone on another thread than the lift's (the sweep's,
        // or the device worker's for a `released` hold) can read the ledger before that record is
        // in it (T7 on CI: the lifted hold of D gone from the table, no record of its lift yet).
        // So the record is waited for, as the reconnect below is.
        wait_until(&format!("the record of the lift of {alias}"), || {
            !self
                .moments_after(alias, HostCode::SchedulingPauseExpired, before)
                .is_empty()
        });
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
        // Fix round 1: written by the reconnect's opens, for an instance on a device endpoint.
        wait_until(&format!("a passed self-check of {alias}"), || {
            self.self_checks_after(alias, *at)
                .contains(&DeviceSelfCheckStatus::Passed)
        });
        // The availability that self-check gates follows it.
        wait_until(&format!("{alias} back with the scheduler"), || {
            self.host
                .routine_gate_for_test(alias)
                .expect("the routine gate")
                == ClaimGate::Open
        });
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

/// Fix round 1 (the review's F7): the refusal of a deadline out of its bounds says the deadline
/// given (`due_at_unix_ms`) and the earliest and latest deadline taken at `now_unix_ms`, the
/// Runtime's clock when the request was taken.
#[track_caller]
fn assert_window(receipt: &RuntimeReceipt, given: u64, now_unix_ms: u64) {
    let outcome = receipt.outcome();
    assert_eq!(
        (
            outcome.value("due_at_unix_ms"),
            outcome.value("window_start_unix_ms"),
            outcome.value("window_end_unix_ms"),
        ),
        (
            Some(&json!(given)),
            Some(&json!(now_unix_ms + MINUTE_MS)),
            Some(&json!(now_unix_ms + DAY_MS)),
        ),
        "{receipt:?}"
    );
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
    let mut lease = held.person_lease(A);
    // Fix round 1: the person keeps A's lease renewed while the clock moves on.
    held.advance_holding(&mut lease, deadline);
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
    // One millisecond inside either bound, each read off the clock just before its request. Fix
    // round 1: the refusal's values say the deadline given and both bounds, so the side it passed
    // shows.
    let now = held.now();
    let below = now + MINUTE_MS - 1;
    let refused = held.hold(C, below);
    assert_denied(&refused, "invalid_scheduling_pause_expiry");
    assert_window(&refused, below, now);
    let now = held.now();
    let above = now + DAY_MS + 1;
    let refused = held.hold(C, above);
    assert_denied(&refused, "invalid_scheduling_pause_expiry");
    assert_window(&refused, above, now);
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
    // An instance a pause without a deadline holds meets a hold with a deadline as before (fix
    // round 1: one a hold with a deadline holds is T11's).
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
fn pause_expiry_t9_a_persons_pause_displaces_a_released_hold_and_runs_its_own_stages() {
    let held = Expiring::start();
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let (revision, ..) = held.pause_of(C).expect("C is held");
    // A person's lease of C, which the hold lets pass (an operator's), uses the device.
    let lease = held.person_lease(C);
    let before = held.head();
    let displacing = held.send_aside(pause(C, "person.stop", SchedulingPauseMode::Stand, None));
    // Fix round 1 (the review's F3): the person's pause runs its own stages and waits for the
    // lease; it is not `released` at once because the hold it displaced was.
    wait_until("the person's pause waits for the lease", || {
        held.pause_of(C)
            == Some((
                revision + 1,
                InstancePauseStage::Paused,
                "person.stop".to_owned(),
            ))
    });
    let records = held.moments_after(C, HostCode::SchedulingPauseDisplaced, before);
    let [(_, record)] = records.as_slice() else {
        panic!("one record of the displacement: {records:?}");
    };
    assert_expired(record, deadline, "released");
    held.end_person_lease(lease);
    let displacing = displacing.join().expect("the person's pause's thread");
    // Fix round 1 (the review's F2): its answer is a person's pause's on a free instance.
    assert_quiet(&displacing);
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

/// T10: a person's pause displaces C's hold while it still hands its device back (a person's lease
/// of C holds the device). Fix round 1: only a person's pause displaces one (T11 is a tool's).
#[test]
fn pause_expiry_t10_a_persons_pause_displaces_a_hold_still_handing_its_device_back() {
    let mode = SchedulingPauseMode::Stand;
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
    // Fix round 1 (the review's F2): no cause of the displacement on the person's answer.
    assert_quiet(&answered);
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

/// T11's refusal: Denied `scheduling_pause_held_until_deadline`, with the holding pause's reason
/// and deadline as its values (`Some`), or with neither of them (`None`).
#[track_caller]
fn assert_held_until(receipt: &RuntimeReceipt, values: Option<u64>) {
    assert_denied(receipt, "scheduling_pause_held_until_deadline");
    let outcome = receipt.outcome();
    let answered = (
        outcome.value("pause_reason"),
        outcome.value("due_at_unix_ms"),
    );
    match values {
        Some(deadline) => assert_eq!(
            answered,
            (Some(&json!(HOLD)), Some(&json!(deadline))),
            "{receipt:?}"
        ),
        None => assert_eq!(answered, (None, None), "{receipt:?}"),
    }
}

#[test]
fn pause_expiry_t11_a_tools_pause_of_a_held_instance_is_refused_and_changes_nothing() {
    let held = Expiring::start();
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    let shown = held.pause_of(C).expect("C is held");
    // A tool's pause without a deadline, and one with a deadline, on connections not bound to the
    // console: refused with the holding pause's reason and deadline.
    assert_held_until(
        &held.send(pause(
            C,
            "tool.hold",
            SchedulingPauseMode::QuietOrLift,
            None,
        )),
        Some(deadline),
    );
    assert_held_until(&held.hold(C, held.now() + 2 * MINUTE_MS), Some(deadline));
    // The console's connection is refused the same way, and answered no deadline.
    let mut ui = bound(&held.host, RuntimeChannel::Ui);
    let status = status_asked(
        &mut ui,
        EventActor::Ui,
        EventSource::Ui,
        RuntimeOperation::status_with_pause_expiry(false),
    );
    assert_eq!(
        pause_in(&status, C).expect("C is held").expires_at_unix_ms,
        Some(deadline)
    );
    let request = ui.request(pause(
        C,
        "tool.hold",
        SchedulingPauseMode::QuietOrLift,
        None,
    ));
    let refused = ui.send(&request);
    assert_held_until(&refused, None);
    drop(ui);
    // Nothing changed: the same pause, revision and deadline.
    assert_eq!(held.pause_of(C), Some(shown));
    assert_eq!(
        held.status_pause(C)
            .and_then(|pause| pause.expires_at_unix_ms),
        Some(deadline)
    );
    held.close();
}

#[test]
fn pause_expiry_t12_a_hold_whose_pause_two_other_ends_followed_ends_its_request_and_stops_nothing()
{
    let held = Expiring::start();
    // A person's lease of C keeps the first hold's hand-back waiting; the hook holds that hold's
    // request there, after its check, until the test lets it go on.
    let mut lease = held.person_lease(C);
    let (met_tx, met_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    held.host
        .run_when_pause_release_meets_a_lease_for_test(Box::new(move || {
            let _ = met_tx.send(());
            let _ = go_rx.recv_timeout(GATE_WAIT);
        }))
        .expect("the hand-back's hook");
    let first_deadline = held.now() + MINUTE_MS;
    let first = held.send_aside(pause(
        C,
        HOLD,
        SchedulingPauseMode::QuietOrLift,
        Some(first_deadline),
    ));
    met_rx
        .recv_timeout(GATE_WAIT)
        .expect("the first hold's hand-back meets the lease");
    let (first_revision, stage, _) = held.pause_of(C).expect("C is held");
    assert_eq!(stage, InstancePauseStage::Paused);
    // 1. The first hold's deadline lifts it midway.
    held.advance_holding(&mut lease, first_deadline);
    wait_until("the first hold is lifted at its deadline", || {
        held.pause_of(C).is_none()
    });
    // 2. A second hold takes C. Fix round 2 (the review's G5): two minutes ahead, so a kernel wait
    // of a preparation that moves the clock before the request is taken leaves it in its bounds.
    let second_deadline = held.now() + 2 * MINUTE_MS;
    let second = held.send_aside(pause(
        C,
        SECOND,
        SchedulingPauseMode::QuietOrLift,
        Some(second_deadline),
    ));
    wait_until("the second hold holds C", || {
        held.pause_of(C)
            .is_some_and(|(_, _, reason)| reason == SECOND)
    });
    let (second_revision, ..) = held.pause_of(C).expect("C is held again");
    assert_eq!(second_revision, first_revision + 2);
    // 3. A person's pause displaces the second hold.
    let person = held.send_aside(pause(C, "person.stop", SchedulingPauseMode::Stand, None));
    wait_until("the person's pause holds C", || {
        held.pause_of(C).is_some_and(|(revision, _, reason)| {
            revision == second_revision + 1 && reason == "person.stop"
        })
    });
    // 4. The first hold's request goes on, finds its pause gone, and answers how it ended.
    go_tx.send(()).expect("the first hold goes on");
    let first = first.join().expect("the first hold's thread");
    let cause = one_cause(&first, HostCode::SchedulingPauseExpired);
    assert_expired(&cause, first_deadline, "paused");
    held.assert_runs();
    let second = second.join().expect("the second hold's thread");
    let cause = one_cause(&second, HostCode::SchedulingPauseDisplaced);
    assert_eq!(
        (cause.value("pause_reason"), cause.value("due_at_unix_ms")),
        (Some(&json!(SECOND)), Some(&json!(second_deadline))),
        "{second:?}"
    );
    held.end_person_lease(lease);
    assert_quiet(&person.join().expect("the person's pause's thread"));
    assert_eq!(
        held.pause_of(C),
        Some((
            second_revision + 1,
            InstancePauseStage::Released,
            "person.stop".to_owned()
        ))
    );
    // Another instance is held as usual.
    assert_quiet(&held.hold(D, held.now() + MINUTE_MS));
    held.close();
}

#[test]
fn pause_expiry_t13_a_close_the_displaced_hold_began_makes_a_persons_resume_reconnect() {
    let held = Expiring::start();
    // As `gate_480_pg2c`'s Nemu host: an observation leaves C's session open, which the hold's
    // hand-back closes (C is outside the multi-Nemu gate).
    let state = &held.states[C];
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    let observed = held.send(RuntimeOperation::ObserveReadonly {
        instance_alias: C.to_owned(),
    });
    assert_eq!(
        observed.state(),
        RuntimeReceiptState::Completed,
        "{observed:?}"
    );
    assert!(
        held.host
            .holds_device_session_for_test(C)
            .expect("C's session"),
        "the observation left C's session open"
    );
    let (closing_tx, closing_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    held.host
        .run_before_next_resource_close_for_test(Box::new(move || {
            let _ = closing_tx.send(());
            let _ = go_rx.recv_timeout(GATE_WAIT);
        }))
        .expect("the close's hook");
    let deadline = held.now() + MINUTE_MS;
    let hold = held.send_aside(pause(
        C,
        HOLD,
        SchedulingPauseMode::QuietOrLift,
        Some(deadline),
    ));
    closing_rx
        .recv_timeout(GATE_WAIT)
        .expect("the hold's hand-back closes C's session");
    let (revision, stage, _) = held.pause_of(C).expect("C is held");
    assert_eq!(stage, InstancePauseStage::Paused);
    // A person's pause displaces the hold while its close runs.
    let person = held.send_aside(pause(C, "person.stop", SchedulingPauseMode::Stand, None));
    wait_until("the person's pause holds C", || {
        held.pause_of(C).is_some_and(|(held_revision, _, reason)| {
            held_revision == revision + 1 && reason == "person.stop"
        })
    });
    // A person resumes C before that pause is `released`: the close the hold began is still
    // marked, so the resume takes the reconnect path, its claim waiting behind the close.
    let resume = held.send_aside(RuntimeOperation::ResumeScheduling {
        scope: instance_scope(C),
        expected: None,
        person_dealt_with: false,
    });
    wait_until(
        "the resume's reconnect claim waits behind the close",
        || held.claims(C).1.contains(&ClaimKind::ResumeReconnect),
    );
    // Fix round 2 (the CI run of 11d512d1): C is outside the multi-Nemu gate, so the reconnect's
    // claim closes C's session again when its lease ends, as every lease end there does: what shows
    // the reconnect is the session it opened, as `gate_480_pg2c`'s resume behind a close shows it.
    let opened_before = held.states[C].capture_open_count.load(Ordering::Acquire);
    go_tx.send(()).expect("the close goes on");
    let resumed = resume.join().expect("the resume's thread");
    assert_eq!(
        resumed.state(),
        RuntimeReceiptState::Completed,
        "{resumed:?}"
    );
    assert!(
        resumed.outcome().causes().is_empty(),
        "no resume without a reconnect: {resumed:?}"
    );
    let Some(RuntimeResult::SchedulingResumed {
        selfcheck: Some(selfcheck),
        ..
    }) = resumed.result()
    else {
        panic!("a resume that reconnected: {resumed:?}");
    };
    assert!(
        selfcheck.capture.ok && selfcheck.touch.ok,
        "its self-check passed: {resumed:?}"
    );
    let displaced = hold.join().expect("the hold's thread");
    let cause = one_cause(&displaced, HostCode::SchedulingPauseDisplaced);
    assert_expired(&cause, deadline, "paused");
    let person = person.join().expect("the person's pause's thread");
    assert_eq!(person.state(), RuntimeReceiptState::Completed, "{person:?}");
    assert!(held.pause_of(C).is_none(), "the resume lifted C's pause");
    assert!(
        held.states[C].capture_open_count.load(Ordering::Acquire) > opened_before,
        "the reconnect opened C's session again"
    );
    held.close();
}

/// Fix round 2: a hook a test sets on the host.
type Hook = Box<dyn FnOnce() + Send>;

/// Fix round 2: a hook that, once reached, says so on the first channel and holds its thread until
/// the test lets it go on the second (at most [`GATE_WAIT`]).
fn hold_there() -> (Hook, mpsc::Receiver<()>, mpsc::Sender<()>) {
    let (reached_tx, reached_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let hook: Hook = Box::new(move || {
        let _ = reached_tx.send(());
        let _ = go_rx.recv_timeout(GATE_WAIT);
    });
    (hook, reached_rx, go_tx)
}

/// Fix round 2: C's hold sent aside and held in its hand-back: its thread, the person's lease of C
/// that keeps the hand-back waiting, the hook's way on, and the hold's revision.
struct WaitingHold {
    thread: thread::JoinHandle<RuntimeReceipt>,
    lease: PersonLease,
    go: mpsc::Sender<()>,
    revision: u64,
}

/// Fix round 2: on the fixture that keeps C's session, C's hold with `deadline` sent aside, its
/// hand-back held at its check by a person's lease of C and the hook, in stage `paused`.
fn hold_waiting_in_its_hand_back(held: &Expiring, deadline: u64) -> WaitingHold {
    let lease = held.person_lease(C);
    let (hook, reached, go) = hold_there();
    held.host
        .run_when_pause_release_meets_a_lease_for_test(hook)
        .expect("the hand-back's hook");
    let thread = held.send_aside(pause(
        C,
        HOLD,
        SchedulingPauseMode::QuietOrLift,
        Some(deadline),
    ));
    reached
        .recv_timeout(GATE_WAIT)
        .expect("the hold's hand-back meets the lease");
    let (revision, stage, _) = held.pause_of(C).expect("C is held");
    assert_eq!(stage, InstancePauseStage::Paused);
    WaitingHold {
        thread,
        lease,
        go,
        revision,
    }
}

#[test]
fn pause_expiry_t14_a_displacement_notes_no_end_for_a_hold_that_reached_released_meanwhile() {
    let held = Expiring::start_keeping_sessions();
    let deadline = held.now() + MINUTE_MS;
    let WaitingHold {
        thread: hold,
        lease,
        go: hold_go,
        revision,
    } = hold_waiting_in_its_hand_back(&held, deadline);
    // 1. A person's pause copies the table (the hold `paused`) and records its rows; it is held
    //    there, before it takes the table itself.
    let (hook, copied, take) = hold_there();
    held.host
        .run_before_displacement_takes_the_table_for_test(hook)
        .expect("the displacement's hook");
    let before = held.head();
    let person = held.send_aside(pause(C, "person.stop", SchedulingPauseMode::Stand, None));
    copied
        .recv_timeout(GATE_WAIT)
        .expect("the person's pause copied the table");
    // 2. Meanwhile the hold's own stages reach `released` (C keeps its session) and its request
    //    ends quiet.
    held.end_person_lease(lease);
    hold_go.send(()).expect("the hold goes on");
    assert_quiet(&hold.join().expect("the hold's thread"));
    assert_eq!(
        held.pause_of(C),
        Some((revision, InstancePauseStage::Released, HOLD.to_owned()))
    );
    // 3. The person's pause takes the table: no end is noted for stages that are over, and the
    //    record of the displacement says the stage the hold had reached.
    take.send(()).expect("the person's pause goes on");
    assert_quiet(&person.join().expect("the person's pause's thread"));
    assert_eq!(
        held.host
            .noted_pause_ends_for_test()
            .expect("the noted ends"),
        0,
        "no end is noted that no request takes"
    );
    let moments = held.moments_after(C, HostCode::SchedulingPauseDisplaced, before);
    let [(_, moment)] = moments.as_slice() else {
        panic!("one record of the displacement: {moments:?}");
    };
    assert_expired(moment, deadline, "released");
    assert_eq!(
        held.pause_of(C),
        Some((
            revision + 1,
            InstancePauseStage::Released,
            "person.stop".to_owned()
        ))
    );
    held.close();
}

#[test]
fn pause_expiry_t15_a_lift_at_a_deadline_notes_no_end_for_a_hold_that_reached_released_meanwhile() {
    let held = Expiring::start_keeping_sessions();
    let deadline = held.now() + MINUTE_MS;
    let WaitingHold {
        thread: hold,
        mut lease,
        go: hold_go,
        revision,
    } = hold_waiting_in_its_hand_back(&held, deadline);
    // 1. The deadline comes: the lift looks at the table (the hold `paused`, its mark taken) and is
    //    held there, before the lock that lifts the pause.
    let (hook, looked, lift) = hold_there();
    held.host
        .run_in_midway_expiry_lift_for_test(hook)
        .expect("the lift's hook");
    let before = held.head();
    held.advance_holding(&mut lease, deadline);
    looked
        .recv_timeout(GATE_WAIT)
        .expect("the lift at the deadline looked at the table");
    // 2. Meanwhile the hold's own stages reach `released` (C keeps its session, which the mark
    //    does not stop) and its request ends quiet.
    held.end_person_lease(lease);
    hold_go.send(()).expect("the hold goes on");
    assert_quiet(&hold.join().expect("the hold's thread"));
    assert_eq!(
        held.pause_of(C),
        Some((revision, InstancePauseStage::Released, HOLD.to_owned()))
    );
    // 3. The lift goes on and lifts the pause: no end is noted for stages that are over, and its
    //    record says the stage the hold had reached.
    lift.send(()).expect("the lift goes on");
    wait_until("the hold is lifted at its deadline", || {
        held.pause_of(C).is_none()
    });
    assert_eq!(
        held.host
            .noted_pause_ends_for_test()
            .expect("the noted ends"),
        0,
        "no end is noted that no request takes"
    );
    let moments = held.moments_after(C, HostCode::SchedulingPauseExpired, before);
    let [(_, moment)] = moments.as_slice() else {
        panic!("one record of the lift: {moments:?}");
    };
    assert_expired(moment, deadline, "released");
    held.close();
}

/// Fix round 2 (the review's G3): a connection of the Lab channel that came `via` the UI, as
/// `actinglab --via ui` binds every connection of its process.
fn through_the_console(host: &RuntimeHost) -> TestClient {
    let mut client = TestClient::connect(host);
    let bind = client.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Lab,
        via: Some(ChannelVia::Ui),
        initiator: None,
    });
    let bound = client.send(&bind);
    assert_eq!(bound.state(), RuntimeReceiptState::Completed, "{bound:?}");
    client
}

/// `operation` on `client`'s connection with the Lab's envelope.
fn lab_request(client: &TestClient, operation: RuntimeOperation) -> RuntimeRequest {
    RuntimeRequest::new(
        client.ids.mint_request_id().expect("request id"),
        client.ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        operation,
    )
    .expect("runtime request")
}

/// The pause of `alias` in `status`.
fn pause_in(status: &RuntimeControlPlaneStatus, alias: &str) -> Option<InstancePauseState> {
    status
        .instances()
        .iter()
        .find(|instance| instance.instance_alias() == alias)
        .and_then(|instance| instance.pause().cloned())
}

#[test]
fn pause_expiry_t16_a_recording_started_through_the_console_reads_the_deadline_and_is_refused() {
    let held = Expiring::start();
    let deadline = held.now() + MINUTE_MS;
    assert_quiet(&held.hold(C, deadline));
    // A person's pause can be borrowed. Its reason alone proves no deadline.
    assert_quiet(&held.send(pause(
        D,
        &format!("lab-takeover-{deadline}"),
        SchedulingPauseMode::Stand,
        None,
    )));
    let shown = held.pause_of(C).expect("C is held");
    // The Lab's connection that came through the console reads the deadline, which a recording's
    // start reads to refuse the pause before it sends anything.
    let mut lab = through_the_console(&held.host);
    let status = status_of(&mut lab, EventActor::Lab, EventSource::Lab);
    let answered = pause_in(&status, C).expect("C's pause on the Lab's connection");
    assert_eq!(answered.expires_at_unix_ms, Some(deadline));
    // The pause such a recording would send on it is refused, with the holding pause's values.
    let request = lab_request(
        &lab,
        pause(C, "lab-record-1", SchedulingPauseMode::QuietOrLift, None),
    );
    assert_held_until(&lab.send(&request), Some(deadline));
    drop(lab);
    // A connection bound to `ui` still reads no deadline unless that particular Status asks.
    let mut ui = bound(&held.host, RuntimeChannel::Ui);
    let console = status_of(&mut ui, EventActor::Cli, EventSource::Cli);
    let console_pause = pause_in(&console, C).expect("C's pause in the console's status");
    assert_eq!(console_pause.expires_at_unix_ms, None);
    // With no BindChannel, the source of the first request still supplies the channel.
    let mut legacy = TestClient::connect(&held.host);
    let implicit = status_of(&mut legacy, EventActor::Ui, EventSource::Ui);
    assert_eq!(pause_in(&implicit, C).as_ref(), Some(&console_pause));
    drop(legacy);
    for with_move in [false, true] {
        let status = status_asked(
            &mut ui,
            EventActor::Ui,
            EventSource::Ui,
            RuntimeOperation::status_with_pause_expiry(with_move),
        );
        assert_eq!(pause_in(&status, C).as_ref(), Some(&answered));
        let manual = pause_in(&status, D).expect("D's pause");
        assert_eq!(manual.expires_at_unix_ms, None);
        assert!(
            serde_json::to_value(manual)
                .expect("a pause")
                .get("expires_at_unix_ms")
                .is_none()
        );
    }
    let old = status_asked(
        &mut ui,
        EventActor::Ui,
        EventSource::Ui,
        RuntimeOperation::status_with_pending_move(),
    );
    assert_eq!(pause_in(&old, C), Some(console_pause));
    drop(ui);
    // Nothing changed.
    assert_eq!(held.pause_of(C), Some(shown));
    held.close();
}
