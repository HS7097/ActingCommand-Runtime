// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 LADDER-FRONT (0.12.205; `contracts/device-group.md`, "Where the switch runs";
//! `contracts/emulator-control.md`, "Rungs", `return_home`): on a member of a device group of
//! several the ladder's return-home package runs only with the member's own application in front,
//! read before every run of it; otherwise the rung is skipped and the application restart, which
//! switches, recovers the member. Where the device does not say, what the ladder knows in front under
//! the lease it holds stands.
//!
//! A, B and D are one device group and C is alone on its own device, each with its own application
//! and the neutral startup package, whose one step restarts the application and whose home is the
//! fake device's first frame. The startup package's request binds the return-home package, which a
//! ladder without a failed run runs: a page graph from any page, `home` (that same first frame) to
//! `terminal`, by one press. A ladder is a person's device drill, which climbs as a trigger's does.
//! What is in front of the one device is what the climbing member's fake answers: the test's word
//! until the member's application took a command, its own application from then on; its captures
//! likewise. The Runtime clock is manual: only the kernel's waits, the fakes and the test move it.
//! Tests 11 and 15 build a host of their own, whose ladder a scheduled run's failure starts. Neutral
//! names only.

use super::gate_369_s6c::{head, instance_scope, pause, resume, send};
use super::gate_387_d1c::ladder_manifest;
use super::gate_398_rd1b::resolved_handset;
use super::gate_403::unconfirmed_input_failure;
use super::gate_411_b37::{busy_config, busy_return_home_package};
use super::gate_479_f3a::bound_ios;
use super::gate_479_ios_entry::{self as handset, comparable, home_package};
use super::gate_480_pg2b::{hold_next_rung_step, instance_pause_as, pause_stage};
use super::gate_ladder_renewal::admit_x;
use super::instance_workers::{
    all_events, ladder_end_code, ladder_finished, ladder_setup, phases, rung_outcomes,
    wait_for_ladder_end, wait_until,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    InstancePauseStage, RecoveryDrillMode, RecoveryLadderOutcome, RecoveryRung,
    RecoveryRungOutcome, RecoveryRungPlan, RecoveryRungState, RecoveryTriggerStage, RequestId,
    RuntimeLifecyclePhase, SchedulingPauseMode, SchedulingPauseScope,
};
use actingcommand_scheduler::{ClaimKind, DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS};
use serde_json::{Value, json};

const A: &str = "front.member.a";
const B: &str = "front.member.b";
const D: &str = "front.member.d";
/// Alone on its own device, beside the group.
const C: &str = "front.lone.c";
const GROUP: &str = "device.front";
const APP_A: &str = "neutral.member.a";
const APP_B: &str = "neutral.member.b";
const LAUNCHER: &str = "neutral.launcher";
const STARTUP_DEADLINE_MS: u64 = 60_000;
/// Bounds a broken run only.
const GATE_WAIT: Duration = Duration::from_secs(120);
/// A first pixel that is no page of any package here but the busy one's activity page.
const NO_PAGE: [u8; 3] = [1, 2, 3];
/// The return-home package's target page.
const TERMINAL: [u8; 3] = [0, 0, 255];
const RECHECK_MS: u64 = 40_000;
const MAX_WAIT_MS: u64 = 100_000;

/// The busy return-home package's page it leaves by one press.
const BUSY_ERROR: [u8; 3] = [255, 255, 0];

/// A finished rung as [`rung_outcomes`] reads it, then what the skip of a rung kept back is caused by
/// (empty for every other rung).
type Rung = (
    RecoveryRung,
    RecoveryRungOutcome,
    Option<String>,
    Vec<Value>,
);

/// What A's device answers the read before a rerun.
#[derive(Debug, Clone, Copy)]
enum Answer {
    /// A's own application is in front.
    Own,
    /// It does not say.
    Nothing,
    /// The read fails.
    Failure,
}

// ---- The fixture.

/// The return-home package: from any page of it, `home` to `terminal` by one press.
fn return_home_package() -> Vec<u8> {
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "any",
        "target_page": "terminal",
        "operations": [{
            "id": "open_terminal",
            "from": "home",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true,
            "retryable": false
        }]
    });
    neutral_contained_task_package_with_task(
        true,
        &serde_json::to_vec(&task).expect("return-home task JSON"),
    )
}

/// The moving part of a frame: eight pixels of its second row, outside every page's region, white
/// on every odd capture.
fn moving_row(capture: usize) -> Vec<(usize, [u8; 3])> {
    if capture.is_multiple_of(2) {
        return Vec::new();
    }
    (16..24).map(|index| (index, [248, 248, 248])).collect()
}

/// The fake device of an instance assigned `application`: its opens pass a self-check, and the press
/// of a page graph's package reaches `terminal`.
fn device_of(application: &str) -> Arc<FakeState> {
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    state
        .transition_capture_after_input
        .store(true, Ordering::Release);
    *state.application_id.lock().expect("fake application id") = Some(application.to_owned());
    state
}

/// A host of A, B, D and C, and each instance's fake device.
struct Bench {
    host: RuntimeHost,
    clock: Arc<ManualRuntimeClock>,
    ids: BTreeMap<&'static str, InstanceId>,
    states: BTreeMap<&'static str, Arc<FakeState>>,
    _root: TempDir,
}

impl Bench {
    /// The fixture with its packages under `packages` and the `recovery_ladder` members `section`
    /// names over the shipped defaults.
    fn start(packages: &TempDir, section: Value) -> Self {
        Self::start_with(packages, section, &return_home_package())
    }

    /// [`Self::start`] with `return_home` as the return-home package.
    fn start_with(packages: &TempDir, section: Value, return_home: &[u8]) -> Self {
        let startup = home_package(packages.path());
        Self::start_from(packages, section, return_home, &startup)
    }

    /// [`Self::start_with`] with the package at `startup` as the startup package.
    fn start_from(packages: &TempDir, section: Value, return_home: &[u8], startup: &Path) -> Self {
        let root = TempDir::new().expect("tempdir");
        let bound = packages.path().join("return-home.zip");
        fs::write(&bound, return_home).expect("write the return-home package");
        let startup = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
            .and_then(|request| request.with_response_deadline_ms(STARTUP_DEADLINE_MS))
            .and_then(|request| {
                request.with_recovery(ContainedTaskRecoveryBinding::new(
                    bound.to_string_lossy().into_owned(),
                )?)
            })
            .expect("the startup package's request");
        let members = [
            (A, APP_A),
            (B, APP_B),
            (D, "neutral.member.d"),
            (C, "neutral.lone.c"),
        ];
        let ids = members
            .iter()
            .map(|(alias, _)| (*alias, instance_id()))
            .collect::<BTreeMap<_, _>>();
        let states = members
            .iter()
            .map(|(alias, application)| (*alias, device_of(application)))
            .collect::<BTreeMap<_, _>>();
        let device = ids[A].min(ids[B]).min(ids[D]);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host_config = config(&root)
            .with_runtime_clock(clock.clone())
            .with_startup_packages(
                members
                    .iter()
                    .map(|(alias, _)| ((*alias).to_owned(), startup.clone()))
                    .collect(),
            )
            .with_config_manifest(ladder_manifest(section))
            .with_device_keys([A, B, D].map(|alias| (ids[alias], device)).into())
            .with_device_group_names(
                [A, B, D]
                    .map(|alias| (alias.to_owned(), GROUP.to_owned()))
                    .into(),
            );
        let entries = members
            .iter()
            .map(|(alias, _)| ((*alias).to_owned(), ids[alias], Arc::clone(&states[alias])))
            .collect::<Vec<_>>();
        let host = RuntimeHost::start(host_config, Arc::new(FakeProvider::from_entries(entries)))
            .expect("start the fixture's host");
        Self {
            host,
            clock,
            ids,
            states,
            _root: root,
        }
    }

    fn state(&self, alias: &str) -> &FakeState {
        &self.states[alias]
    }

    /// `alias`'s device answers `front` in front until `alias`'s application took a command, and
    /// that application from then on.
    fn front_until_started(&self, alias: &str, front: Option<&'static str>) {
        let own = self.state(alias).assigned_application();
        *self
            .state(alias)
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, commands: usize| {
            if commands == 0 {
                front.map(str::to_owned)
            } else {
                Some(own.clone())
            }
        }));
    }

    /// The next read of what is in front of `alias`'s device fails.
    fn fail_front_read(&self, alias: &str) {
        *self
            .state(alias)
            .foreground_error_once
            .lock()
            .expect("one-shot foreground error") =
            Some(DeviceError::transient("fixture foreground query failed"));
    }

    /// `alias`'s captures show `first` as their first pixel, over a moving row with `moving`, until
    /// `alias`'s application took a command, and the startup package's home, still, from then on.
    fn screen_until_started(&self, alias: &str, first: Option<[u8; 3]>, moving: bool) {
        let device = Arc::downgrade(&self.states[alias]);
        *self.state(alias).pixel_script.lock().expect("pixel script") =
            Some(Arc::new(move |capture: usize, _: usize| {
                let started = device
                    .upgrade()
                    .is_some_and(|live| live.application_count.load(Ordering::Acquire) > 0);
                if started {
                    return Vec::new();
                }
                let mut pixels = first
                    .map(|first| (0, first))
                    .into_iter()
                    .collect::<Vec<_>>();
                if moving {
                    pixels.extend(moving_row(capture));
                }
                pixels
            }));
    }

    /// The foreground reads `alias`'s device answered.
    fn front_reads(&self, alias: &str) -> usize {
        self.state(alias).foreground_reads.load(Ordering::Acquire)
    }

    /// Every application command that reached `alias`'s device.
    fn actions(&self, alias: &str) -> Vec<ApplicationLifecycleAction> {
        self.state(alias)
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    }

    /// Every input sent through any member: the device's.
    fn inputs(&self) -> Vec<InputAction> {
        [A, B, D]
            .into_iter()
            .flat_map(|alias| {
                self.state(alias)
                    .input_actions
                    .lock()
                    .expect("fake input actions")
                    .clone()
            })
            .collect()
    }

    /// The kind of claim that holds `alias`'s device, and those queued on it.
    fn claims(&self, alias: &str) -> (Option<ClaimKind>, Vec<ClaimKind>) {
        self.host
            .instance_claims_for_test(alias)
            .expect("the device's claims")
    }

    /// A person's device drill of `alias`'s ladder, asked on `connection`: the ladder's request.
    fn drill(&self, alias: &str, connection: u64) -> RequestId {
        let receipt = send(
            &self.host,
            RuntimeOperation::DrillRecoveryLadder {
                instance_alias: alias.to_owned(),
                mode: RecoveryDrillMode::Device,
            },
            connection,
        );
        let Some(RuntimeResult::RecoveryLadderDrillQueued { drill }) = receipt.result() else {
            panic!("the drill's ladder is queued: {receipt:?}");
        };
        drill.ladder_request_id
    }

    /// The facts of the ladder `ladder`, in order.
    fn ladder(&self, ladder: RequestId) -> Vec<PersistedEvent> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                request_id: Some(ladder),
                ..EventQuery::default()
            })
            .expect("the ladder's records")
    }

    /// The ladder `ladder` of `alias` ended and let its key go, whoever holds the device next: its
    /// rungs, its result and how many rungs it tried.
    fn ended(&self, alias: &str, ladder: RequestId) -> (Vec<Rung>, RecoveryLadderOutcome, u8) {
        wait_until("the ladder's end and its release", || {
            ladder_finished(&self.ladder(ladder)).is_some()
                && self.claims(alias).0 != Some(ClaimKind::Ladder)
        });
        let facts = self.ladder(ladder);
        let (_, result, tried) = ladder_finished(&facts).expect("the ladder's end");
        (finished_rungs(&facts), result, tried)
    }

    /// The ladder `ladder` recorded `count` rungs so far and has not ended.
    #[track_caller]
    fn await_hold(&self, ladder: RequestId, count: usize) {
        wait_until("the rung's record", || {
            rung_outcomes(&self.ladder(ladder)).len() >= count
        });
        assert!(ladder_finished(&self.ladder(ladder)).is_none(), "it holds");
    }

    /// A drill of `alias`'s ladder on `connection`, to its end ([`Self::ended`]).
    fn climb(&self, alias: &str, connection: u64) -> (Vec<Rung>, RecoveryLadderOutcome, u8) {
        let ladder = self.drill(alias, connection);
        self.ended(alias, ladder)
    }

    /// B holds the device, A's ladder waits for it and a claim of D behind that; then B lets the
    /// device go. `at` runs in between. The ladder's request.
    fn hand_over_from_b(&self, at: impl FnOnce()) -> RequestId {
        let holder = IdentifierIssuer::new().expect("identifier issuer");
        let held = send(
            &self.host,
            RuntimeOperation::acquire_lease(B, holder.mint_holder_id().expect("holder")),
            4_371,
        );
        let Some(RuntimeResult::LeaseGranted { token }) = held.result() else {
            panic!("B holds the device: {held:?}");
        };
        let ladder = self.drill(A, 4_372);
        assert_eq!(
            self.claims(A),
            (Some(ClaimKind::ClientLease), vec![ClaimKind::Ladder]),
            "A's ladder waits for B"
        );
        let queued = send(
            &self.host,
            RuntimeOperation::queue_lease(
                D,
                holder.mint_holder_id().expect("holder"),
                LeaseQueuePolicy::new(LeasePriority::Normal, DEFAULT_MAXIMUM_QUEUE_TIMEOUT_MS)
                    .expect("queue policy"),
            ),
            4_373,
        );
        assert!(
            matches!(queued.result(), Some(RuntimeResult::LeaseQueued { .. })),
            "D waits behind them: {queued:?}"
        );
        at();
        let released = send(
            &self.host,
            RuntimeOperation::ReleaseLease {
                token: token.clone(),
            },
            4_371,
        );
        assert_eq!(
            released.state(),
            RuntimeReceiptState::Completed,
            "{released:?}"
        );
        ladder
    }

    /// D's claim, queued behind A's ladder, gets the device the ladder let go (after the close of
    /// A's session, where one was open).
    fn await_d_goes_on(&self) {
        wait_until(
            "the claim queued behind the ladder holds the device",
            || self.claims(D) == (Some(ClaimKind::ClientLease), Vec::new()),
        );
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close the fixture's host");
    }
}

/// The finished rungs among `events`, in order.
fn finished_rungs(events: &[PersistedEvent]) -> Vec<Rung> {
    let causes = phases(events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryRungFinished { outcome, .. } => Some(outcome),
            _ => None,
        })
        .map(|outcome| {
            outcome
                .filter(|outcome| outcome.is(HostCode::RecoveryRungSkippedNotInFront))
                .map_or_else(Vec::new, |skipped| {
                    skipped
                        .causes()
                        .iter()
                        .map(|link| {
                            json!({
                                "relation": link.relation().as_str(),
                                "code": link.outcome().code().as_str(),
                                "values": link.outcome().values(),
                            })
                        })
                        .collect()
                })
        });
    rung_outcomes(events)
        .into_iter()
        .zip(causes)
        .map(|((rung, result, code), causes)| (rung, result, code, causes))
        .collect()
}

fn rung(rung: RecoveryRung, result: RecoveryRungOutcome, code: Option<HostCode>) -> Rung {
    (
        rung,
        result,
        code.map(|code| code.as_str().to_owned()),
        Vec::new(),
    )
}

/// The return-home rung kept back by a device that said that something else is in front: nothing
/// hangs under the skip.
fn kept_back() -> Rung {
    rung(
        RecoveryRung::ReturnHome,
        RecoveryRungOutcome::Skipped,
        Some(HostCode::RecoveryRungSkippedNotInFront),
    )
}

/// The return-home rung kept back because the device did not say what is in front: the skip is caused
/// by `application_foreground_unknown` with `values`, why it did not say where the read gave that.
fn kept_back_untold(values: &Value) -> Rung {
    let (rung, result, code, _) = kept_back();
    let cause = json!({
        "relation": "caused_by",
        "code": HostCode::ApplicationForegroundUnknown.as_str(),
        "values": values,
    });
    (rung, result, code, vec![cause])
}

fn recovered(which: RecoveryRung) -> Rung {
    rung(which, RecoveryRungOutcome::Recovered, None)
}

/// The return-home rung held with `code`, to run again.
fn held(code: HostCode) -> Rung {
    rung(
        RecoveryRung::ReturnHome,
        RecoveryRungOutcome::Failed,
        Some(code),
    )
}

/// The rung `which` ended by a pause before it did anything.
fn paused_at(which: RecoveryRung) -> Rung {
    rung(
        which,
        RecoveryRungOutcome::Failed,
        Some(HostCode::RecoveryAdmissionDenied),
    )
}

/// The application restart as the rung makes it: its stop, then its startup package's restart.
const RESTARTED: [ApplicationLifecycleAction; 2] = [
    ApplicationLifecycleAction::Stop,
    ApplicationLifecycleAction::Restart,
];

/// The settle gate's values, its other members as shipped.
fn screen_hold() -> Value {
    json!({
        "poll_ms": 100,
        "screen": {
            "probe_frames": 3,
            "probe_interval_ms": 500,
            "recheck_ms": RECHECK_MS,
            "max_wait_ms": MAX_WAIT_MS
        }
    })
}

/// The sequence of the first record of `event_type` under `instance` among `events`.
#[track_caller]
fn first_of(events: &[PersistedEvent], event_type: EventType, instance: InstanceId) -> u64 {
    events
        .iter()
        .find(|event| {
            event.event_type() == event_type && event.links().instance_id() == Some(&instance)
        })
        .map(PersistedEvent::sequence)
        .unwrap_or_else(|| panic!("a record of {event_type:?}"))
}

// ---- The tests.

/// The costly mistake: B is another server's client of A's game, so its screens are pages A's
/// return-home package knows. A's ladder gets the device with B in front: nothing is pressed in B;
/// the rung is skipped, B's application is stopped and A's restarted, which recovers A. The control:
/// with A's own application in front the same package presses on the same screen, once, and recovers.
#[test]
fn ladder_front_1_nothing_is_pressed_in_another_members_application_whose_pages_match() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(&packages, json!({}));
    bench.front_until_started(A, Some(APP_B));
    assert_eq!(
        bench.climb(A, 4_370),
        (
            vec![kept_back(), recovered(RecoveryRung::ApplicationRestart)],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    assert!(bench.inputs().is_empty(), "nothing is pressed");
    assert_eq!(bench.actions(B), [ApplicationLifecycleAction::Stop]);
    assert!(bench.actions(D).is_empty(), "D was not in front");
    assert_eq!(bench.actions(A), RESTARTED);
    bench.close();

    let bench = Bench::start(&packages, json!({}));
    bench.front_until_started(A, Some(APP_A));
    assert_eq!(
        bench.climb(A, 4_370),
        (
            vec![recovered(RecoveryRung::ReturnHome)],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    assert_eq!(bench.inputs(), [InputAction::Tap { x: 1, y: 0 }]);
    bench.close();
}

/// The records of the one ladder among `events`, from its start to its end: its facts, its rungs'
/// steps and runs, and its startup run's.
fn ladder_records(events: Vec<PersistedEvent>) -> Vec<PersistedEvent> {
    let of = |wanted: fn(&RuntimeLifecyclePhase) -> bool| {
        phases(&events)
            .into_iter()
            .filter(|(_, phase)| wanted(phase))
            .map(|(event, _)| (event.sequence(), event.links().causation_id().copied()))
            .collect::<Vec<_>>()
    };
    let started = of(|phase| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderStarted { .. }));
    let finished =
        of(|phase| matches!(phase, RuntimeLifecyclePhase::RecoveryLadderFinished { .. }));
    let startup =
        of(|phase| matches!(phase, RuntimeLifecyclePhase::StartupPackageScheduled { .. }));
    let ([(from, _)], [(to, _)]) = (started.as_slice(), finished.as_slice()) else {
        panic!("one ladder");
    };
    let (from, to) = (*from, *to);
    let causes = started
        .iter()
        .chain(&startup)
        .filter_map(|(_, causation)| *causation)
        .collect::<Vec<_>>();
    events
        .into_iter()
        .filter(|event| {
            (from..=to).contains(&event.sequence())
                && event
                    .links()
                    .causation_id()
                    .is_some_and(|causation| causes.contains(causation))
        })
        .collect()
}

/// An instance alone on its device: what is in front is never read, though another application is
/// there, and the ladder's records are those of a host on which the switch and everything around it
/// is off, one by one (type, severity, whole payload, ids, times and durations normalised): a climb
/// its return-home rung recovers, on a screen that shows the package's target, and one that starts
/// at the application restart. A rerun after a hold, where the key has less than a claim's time left,
/// reads nothing either, and nothing renews the key between the hold and that run. An iOS handset
/// alone is no such member either, though its scheduled runs switch.
#[test]
fn ladder_front_2_an_instance_alone_on_its_device_reads_nothing_and_climbs_as_before() {
    let packages = TempDir::new().expect("tempdir");
    for (start_rung, screen, expected, commands) in [
        (
            1,
            Some(TERMINAL),
            vec![recovered(RecoveryRung::ReturnHome)],
            Vec::new(),
        ),
        (
            2,
            None,
            vec![
                rung(
                    RecoveryRung::ReturnHome,
                    RecoveryRungOutcome::Skipped,
                    Some(HostCode::RecoveryRungSkippedBeforeStartRung),
                ),
                recovered(RecoveryRung::ApplicationRestart),
            ],
            RESTARTED.to_vec(),
        ),
    ] {
        let climbs = [false, true].map(|off| {
            let bench = Bench::start(
                &packages,
                json!({"trigger_defaults": {"start_rung": start_rung}}),
            );
            bench
                .host
                .switch_off_for_test(off)
                .expect("the test-only switch");
            bench.front_until_started(C, Some(APP_B));
            bench.screen_until_started(C, screen, false);
            let before = head(&bench.host);
            assert_eq!(
                bench.climb(C, 4_370),
                (expected.clone(), RecoveryLadderOutcome::Recovered, 1),
                "start rung {start_rung}, off {off}"
            );
            assert_eq!(
                bench.front_reads(C),
                0,
                "start rung {start_rung}, off {off}"
            );
            assert_eq!(bench.actions(C), commands, "off {off}");
            for alias in [A, B, D] {
                assert!(bench.actions(alias).is_empty(), "{alias}, off {off}");
            }
            let after = all_events(&bench.host)
                .into_iter()
                .filter(|event| event.sequence() > before)
                .collect();
            let records = comparable(&ladder_records(after));
            bench.close();
            records
        });
        let [with, without] = &climbs;
        assert!(!with.is_empty(), "the climb has records");
        assert_eq!(with.len(), without.len(), "{with:#?} {without:#?}");
        let differing = with
            .iter()
            .zip(without)
            .enumerate()
            .filter(|(_, (on, off))| on != off)
            .collect::<Vec<_>>();
        assert!(
            differing.is_empty(),
            "start rung {start_rung}: these records differ: {differing:#?}"
        );
    }

    let bench = Bench::start(&packages, json!({"busy": screen_hold()}));
    bench.front_until_started(C, Some(APP_B));
    bench.screen_until_started(C, Some(NO_PAGE), true);
    let ladder = bench.drill(C, 4_370);
    bench.await_hold(ladder, 1);
    bench.screen_until_started(C, Some(TERMINAL), false);
    bench.clock.advance(RECHECK_MS);
    assert_eq!(
        bench.ended(C, ladder),
        (
            vec![
                held(HostCode::RecoveryRungScreenChanging),
                recovered(RecoveryRung::ReturnHome)
            ],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    assert_eq!(bench.front_reads(C), 0, "after a hold");
    let events = all_events(&bench.host);
    let hold = phases(&events)
        .into_iter()
        .find_map(|(event, phase)| {
            matches!(phase, RuntimeLifecyclePhase::RecoveryRungFinished { .. })
                .then(|| event.sequence())
        })
        .expect("the hold's record");
    let after_hold = events
        .into_iter()
        .filter(|event| event.sequence() > hold)
        .collect::<Vec<_>>();
    let rerun = first_of(&after_hold, EventType::TaskRequested, bench.ids[C]);
    assert!(
        !after_hold.iter().any(|event| {
            event.event_type() == EventType::LeaseRenewed && event.sequence() < rerun
        }),
        "nothing renewed between the hold and the rerun"
    );
    bench.close();

    let phone = handset::Lone::start(handset::Device::Ios, true, None);
    for (asked, applies) in [
        (
            phone.host.switches_before_run_for_test(handset::ALIAS),
            true,
        ),
        (phone.host.switch_applies_for_test(handset::ALIAS), false),
    ] {
        assert_eq!(asked.expect("the registry"), applies);
    }
    phone.close();
}

/// The case it was found in: A's ladder waited while B held the device, with a claim of D queued
/// behind it; B's screen is no page of A's package and keeps moving. On B's release the ladder's
/// first look at the device is what is in front: no frame is taken and no package run before B's
/// application is stopped, and nothing is waited for. A is recovered and in front, and the device
/// goes to D's claim.
#[test]
fn ladder_front_3_a_ladder_behind_another_member_neither_runs_nor_waits_on_its_screen() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(&packages, json!({}));
    bench.front_until_started(A, Some(APP_B));
    bench.screen_until_started(A, Some(NO_PAGE), true);
    let before = head(&bench.host);

    let ladder = bench.hand_over_from_b(|| {});
    assert_eq!(
        bench.ended(A, ladder),
        (
            vec![kept_back(), recovered(RecoveryRung::ApplicationRestart)],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    bench.await_d_goes_on();
    assert_eq!(
        bench.front_reads(A),
        2,
        "once before the return-home package, once by the restart's switch"
    );
    assert!(bench.inputs().is_empty());
    assert_eq!(bench.actions(B), [ApplicationLifecycleAction::Stop]);
    assert!(bench.actions(D).is_empty());
    assert_eq!(bench.actions(A), RESTARTED);
    assert_eq!(
        bench
            .host
            .device_front_for_test(A)
            .expect("the member in front")
            .as_deref(),
        Some(A)
    );
    let events = all_events(&bench.host)
        .into_iter()
        .filter(|event| event.sequence() > before)
        .collect::<Vec<_>>();
    let stopped = first_of(&events, EventType::ApplicationCompleted, bench.ids[B]);
    for event_type in [EventType::CaptureCompleted, EventType::TaskRequested] {
        assert!(
            first_of(&events, event_type, bench.ids[A]) > stopped,
            "{event_type:?} comes after B's stop"
        );
    }
    bench.close();
}

/// Nobody's application is named in front: no resumed activity, which is also what every answer of
/// an iOS handset but "in front" reads as (`gate_479_g3`), or the home screen. The rung is skipped,
/// and only the skip of a device that did not say is caused by `application_foreground_unknown`; the
/// restart stops each other member once and starts A. Nothing is pressed.
#[test]
fn ladder_front_4_with_no_member_named_in_front_every_other_one_is_stopped_once() {
    let packages = TempDir::new().expect("tempdir");
    for (front, skipped) in [
        (None, kept_back_untold(&json!({}))),
        (Some(LAUNCHER), kept_back()),
    ] {
        let bench = Bench::start(&packages, json!({}));
        bench.front_until_started(A, front);
        assert_eq!(
            bench.climb(A, 4_370),
            (
                vec![skipped, recovered(RecoveryRung::ApplicationRestart)],
                RecoveryLadderOutcome::Recovered,
                1
            ),
            "{front:?}"
        );
        for other in [B, D] {
            assert_eq!(
                bench.actions(other),
                [ApplicationLifecycleAction::Stop],
                "{front:?}: {other}"
            );
        }
        assert_eq!(bench.actions(A), RESTARTED, "{front:?}");
        assert!(bench.inputs().is_empty(), "{front:?}");
        bench.close();
    }
}

/// What is in front cannot be read, for either rung: each fails with its own code, nothing is
/// waited for, and neither an input, a frame nor an application command reaches the device. The
/// ladder ends `exhausted` and the device goes to D's claim, queued behind it.
#[test]
fn ladder_front_5_a_front_that_cannot_be_read_sends_nothing_and_lets_the_device_go() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(&packages, json!({}));
    bench.screen_until_started(A, Some(NO_PAGE), true);
    let captures = bench.state(A).capture_count.load(Ordering::Acquire);
    // The restart rung's holding check, right before its own read.
    let (at, go) = hold_next_rung_step(&bench.host);

    let ladder = bench.hand_over_from_b(|| bench.fail_front_read(A));
    at.recv_timeout(GATE_WAIT)
        .expect("the restart rung is about to switch");
    bench.fail_front_read(A);
    go.send(()).expect("the rung goes on");

    assert_eq!(
        bench.ended(A, ladder),
        (
            vec![
                rung(
                    RecoveryRung::ReturnHome,
                    RecoveryRungOutcome::Failed,
                    Some(HostCode::ApplicationForegroundUnknown)
                ),
                rung(
                    RecoveryRung::ApplicationRestart,
                    RecoveryRungOutcome::Failed,
                    Some(HostCode::ApplicationSwitchFailed)
                ),
                rung(
                    RecoveryRung::EmulatorRestart,
                    RecoveryRungOutcome::Skipped,
                    Some(HostCode::RecoveryRungSkippedNoEmulatorControl)
                ),
            ],
            RecoveryLadderOutcome::Exhausted,
            2
        )
    );
    bench.await_d_goes_on();
    for alias in [A, B, D] {
        assert!(bench.actions(alias).is_empty(), "{alias}");
    }
    assert!(bench.inputs().is_empty());
    assert_eq!(
        bench.state(A).capture_count.load(Ordering::Acquire),
        captures,
        "no frame"
    );
    bench.close();
}

/// A's ladder twice in a row, A's own application in front: one read before each run of the
/// return-home package, which recovers A both times, and no application command at all.
#[test]
fn ladder_front_6_with_its_own_application_in_front_the_rung_runs_after_one_read() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(
        &packages,
        json!({"trigger_defaults": {"respect_cooldown": false}}),
    );
    bench.front_until_started(A, Some(APP_A));
    for climbs in 1..=2 {
        assert_eq!(
            bench.climb(A, 4_370),
            (
                vec![recovered(RecoveryRung::ReturnHome)],
                RecoveryLadderOutcome::Recovered,
                1
            ),
            "climb {climbs}"
        );
        assert_eq!(bench.front_reads(A), climbs, "climb {climbs}");
    }
    for alias in [A, B, D] {
        assert!(bench.actions(alias).is_empty(), "{alias}");
    }
    bench.close();
}

/// Seen in front once, A's own application is read again before each of the three reruns after a hold,
/// once. Still in front, the rerun goes on, and a rung that is busy again holds again; so it does
/// where the device does not say (as an iOS handset at times does not) and where the read fails,
/// since A was seen there under the same lease. No application command is sent, and the return-home
/// rung recovers A.
#[test]
fn ladder_front_7_a_rerun_after_a_hold_reads_once_and_no_answer_leaves_what_was_seen() {
    let packages = TempDir::new().expect("tempdir");
    let busy = busy_config(RECHECK_MS, MAX_WAIT_MS, "stop");
    // What each recheck's screen shows: its first pixel, and whether it moves.
    for (case, hold, return_home, moving, code, rechecks) in [
        (
            "settled",
            screen_hold(),
            return_home_package(),
            true,
            HostCode::RecoveryRungScreenChanging,
            vec![(Some(TERMINAL), false)],
        ),
        (
            "an entry page on a moving screen",
            screen_hold(),
            return_home_package(),
            true,
            HostCode::RecoveryRungScreenChanging,
            vec![(None, true)],
        ),
        (
            "after two busy ends",
            busy,
            busy_return_home_package(),
            false,
            HostCode::RecoveryRungBusyOutcome,
            vec![(Some(NO_PAGE), false), (None, false)],
        ),
    ] {
        for answer in [Answer::Own, Answer::Nothing, Answer::Failure] {
            let bench = Bench::start_with(&packages, json!({"busy": hold}), &return_home);
            bench.front_until_started(A, Some(APP_A));
            bench.screen_until_started(A, Some(NO_PAGE), moving);
            let ladder = bench.drill(A, 4_370);
            let mut expected = Vec::new();
            for &(first, still_moving) in &rechecks {
                expected.push(held(code));
                bench.await_hold(ladder, expected.len());
                assert_eq!(
                    finished_rungs(&bench.ladder(ladder)),
                    expected,
                    "{case}, {answer:?}"
                );
                match answer {
                    Answer::Own => {}
                    Answer::Nothing => bench.front_until_started(A, None),
                    Answer::Failure => bench.fail_front_read(A),
                }
                bench.screen_until_started(A, first, still_moving);
                bench.clock.advance(RECHECK_MS);
            }
            expected.push(recovered(RecoveryRung::ReturnHome));
            assert_eq!(
                bench.ended(A, ladder),
                (expected, RecoveryLadderOutcome::Recovered, 1),
                "{case}, {answer:?}"
            );
            assert_eq!(
                bench.front_reads(A),
                1 + rechecks.len(),
                "{case}, {answer:?}: once before each run"
            );
            for alias in [A, B, D] {
                assert!(
                    bench.actions(alias).is_empty(),
                    "{case}, {answer:?}: {alias}"
                );
            }
            bench.close();
        }
    }
}

/// After a hold no more than `hold.margin_ms` is left of the key, and the read before the rerun takes
/// 20 s: the key is renewed first, so the rerun has it and recovers A, seen in front before the hold
/// or not yet seen there under this lease (its first read failed, with a code whose class the settle
/// gate is set to hold on here). Not yet seen, a device that does not say has A not in front: the
/// rerun is kept back, nothing is pressed, and the application restart recovers A.
#[test]
fn ladder_front_8_the_key_is_renewed_before_a_slow_read_after_a_hold() {
    const READ_MS: u64 = 20_000;
    let packages = TempDir::new().expect("tempdir");
    let mut busy = screen_hold();
    busy["screen"]["classes"] = json!(["pack_logic_mismatch", "environment_fault"]);
    let rerun = || (vec![recovered(RecoveryRung::ReturnHome)], 1, 2);
    for (case, seen, front, (rungs, tried, reads)) in [
        ("seen before the hold", true, Some(APP_A), rerun()),
        ("not seen yet", false, Some(APP_A), rerun()),
        (
            "not seen yet, and no answer",
            false,
            None,
            (
                vec![
                    kept_back_untold(&json!({})),
                    recovered(RecoveryRung::ApplicationRestart),
                ],
                2,
                3,
            ),
        ),
    ] {
        // A claim's time below the hold's, so that the hold renews the key and ends with the margin.
        let bench = Bench::start(
            &packages,
            json!({"hold": {"claim_ttl_ms": RECHECK_MS}, "busy": busy}),
        );
        if !seen {
            bench.fail_front_read(A);
        }
        let clock = Arc::clone(&bench.clock);
        *bench
            .state(A)
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
            clock.advance(READ_MS);
            front.map(str::to_owned)
        }));
        bench.screen_until_started(A, Some(NO_PAGE), true);
        let ladder = bench.drill(A, 4_370);
        // The hold renews the key after its record and before it waits: until then the clock stands.
        wait_until("the hold's renewal of the key", || {
            let events = all_events(&bench.host);
            let held = phases(&events).into_iter().find_map(|(event, phase)| {
                matches!(phase, RuntimeLifecyclePhase::RecoveryRungFinished { .. })
                    .then(|| event.sequence())
            });
            held.is_some_and(|held| {
                events.iter().any(|event| {
                    event.sequence() > held && event.event_type() == EventType::LeaseRenewed
                })
            })
        });
        bench.screen_until_started(A, None, false);
        bench.clock.advance(RECHECK_MS);
        let mut expected = vec![held(HostCode::RecoveryRungScreenChanging)];
        expected.extend(rungs);
        assert_eq!(
            bench.ended(A, ladder),
            (expected, RecoveryLadderOutcome::Recovered, tried),
            "{case}"
        );
        assert_eq!(bench.front_reads(A), reads, "{case}");
        assert_eq!(bench.inputs().is_empty(), front.is_none(), "{case}");
        bench.close();
    }
}

/// The application restart rung: B's stop takes a minute of the key, which is renewed again before
/// A's own stop. A climb that starts at that rung reads what is in front once, for its switch.
#[test]
fn ladder_front_9_the_restart_renews_the_key_between_the_others_stop_and_its_own() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(&packages, json!({"trigger_defaults": {"start_rung": 2}}));
    bench.front_until_started(A, Some(APP_B));
    *bench.state(B).paired.lock().expect("fake paired device") = Some(Arc::new(SlowCommands {
        clock: Arc::clone(&bench.clock),
        each_ms: 60_000,
    }));
    let before = head(&bench.host);
    assert_eq!(
        bench.climb(A, 4_370),
        (
            vec![
                rung(
                    RecoveryRung::ReturnHome,
                    RecoveryRungOutcome::Skipped,
                    Some(HostCode::RecoveryRungSkippedBeforeStartRung)
                ),
                recovered(RecoveryRung::ApplicationRestart)
            ],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    assert_eq!(bench.front_reads(A), 1);
    let events = all_events(&bench.host)
        .into_iter()
        .filter(|event| event.sequence() > before)
        .collect::<Vec<_>>();
    let stopped = first_of(&events, EventType::ApplicationCompleted, bench.ids[B]);
    let own = first_of(&events, EventType::ApplicationIntent, bench.ids[A]);
    assert!(
        events.iter().any(|event| {
            event.event_type() == EventType::LeaseRenewed
                && (stopped..own).contains(&event.sequence())
        }),
        "renewed after B's stop and before A's"
    );
    bench.close();
}

/// The configured rungs hold no application restart: the kept-back rung is the climb's last, and
/// the ladder ends `exhausted` on it, nothing sent and the device free.
#[test]
fn ladder_front_10_without_a_restart_rung_the_ladder_ends_on_the_rung_kept_back() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(
        &packages,
        json!({
            "rungs": [{"action": "return_home"}],
            "triggers": [
                {"id": "pack_logic", "stages": ["task"], "classes": ["pack_logic_mismatch"]}
            ]
        }),
    );
    bench.front_until_started(A, Some(APP_B));
    let ladder = bench.drill(A, 4_370);
    assert_eq!(
        bench.ended(A, ladder),
        (vec![kept_back()], RecoveryLadderOutcome::Exhausted, 0)
    );
    let facts = bench.ladder(ladder);
    let (end, ..) = ladder_finished(&facts).expect("the ladder's end");
    assert_eq!(
        ladder_end_code(end),
        Some(HostCode::RecoveryLadderExhausted.as_str())
    );
    let outcome = end.payload().outcome().expect("the end's outcome");
    assert_eq!(
        outcome.causes().first().map(|cause| (
            cause.outcome().code().as_str(),
            cause.outcome().causes().len()
        )),
        Some((HostCode::RecoveryRungSkippedNotInFront.as_str(), 0)),
        "the device said that B is in front, so nothing hangs under the skip"
    );
    for alias in [A, B, D] {
        assert!(bench.actions(alias).is_empty(), "{alias}");
    }
    assert!(bench.inputs().is_empty());
    wait_until("the device is free", || {
        bench.claims(A) == (None, Vec::new())
    });
    bench.close();
}

/// The ladder of a resource fence on a member skips the return-home rung by its plan, as before
/// (`gate_403`'s case, on a member): the fixture's scheduled run, A's own application in front, ends
/// with an unconfirmed input close. What is in front is read by the run's switch and by the
/// restart's, and not for the rung the climb skips; the restart recovers the member.
#[test]
fn ladder_front_11_a_fences_ladder_on_a_member_skips_the_rung_as_before() {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    // The policy's configured identities are the registered aliases; only the first is available.
    let mut facts = policy_facts();
    let mut other_identity = facts.instances[0].clone();
    other_identity.instance_id = B.to_owned();
    other_identity.available = false;
    facts.instances.push(other_identity);
    let (member, other) = (instance_id(), instance_id());
    let device = member.min(other);
    let state = device_of(APP_A);
    let host = RuntimeHost::start(
        host_config
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
            .with_device_keys([member, other].map(|instance| (instance, device)).into())
            .with_device_group_names(
                [POLICY_INSTANCE_ALIAS, B]
                    .map(|alias| (alias.to_owned(), GROUP.to_owned()))
                    .into(),
            ),
        Arc::new(
            FakeProvider::from_entries([
                (POLICY_INSTANCE_ALIAS.to_owned(), member, Arc::clone(&state)),
                (B.to_owned(), other, device_of(APP_B)),
            ])
            .with_device_endpoints(),
        ),
    )
    .expect("the group's host");
    let context = admit_x(&host, &facts, &request);
    *state.input_error_once.lock().expect("one-shot input error") =
        Some(unconfirmed_input_failure());
    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert_eq!(failed.code(), HostCode::InstanceResourcesFenced.as_str());
    wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&host);
    let stages = phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => Some(trigger.stage),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(stages, [RecoveryTriggerStage::ResourceFence]);
    assert_eq!(
        finished_rungs(&events),
        [
            rung(
                RecoveryRung::ReturnHome,
                RecoveryRungOutcome::Skipped,
                Some(HostCode::RecoveryRungSkippedResourceFence)
            ),
            recovered(RecoveryRung::ApplicationRestart),
        ]
    );
    assert_eq!(state.foreground_reads.load(Ordering::Acquire), 2);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the group's host");
}

/// A pause that comes while what is in front is being read, a person's and a tool's hold (which
/// asks no run to stop): the read answers A's own application, on a screen the package would press
/// on, and nothing starts. No package runs, nothing is pressed, commanded or captured; the rung and
/// the climb end interrupted by the pause, which is released.
#[test]
fn ladder_front_12_a_pause_that_comes_during_the_read_lets_nothing_start() {
    let packages = TempDir::new().expect("tempdir");
    for (case, mode) in [
        ("a person's pause", SchedulingPauseMode::Stand),
        ("a tool's hold", SchedulingPauseMode::QuietOrLift),
    ] {
        let bench = Bench::start(&packages, json!({}));
        let (reading, at) = mpsc::channel::<()>();
        let (go, answers) = mpsc::channel::<()>();
        let answers = std::sync::Mutex::new(answers);
        *bench
            .state(A)
            .foreground_script
            .lock()
            .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
            let _ = reading.send(());
            let _ = answers
                .lock()
                .expect("the held read")
                .recv_timeout(GATE_WAIT);
            Some(APP_A.to_owned())
        }));
        let captures = bench.state(A).capture_count.load(Ordering::Acquire);
        let before = head(&bench.host);
        let ladder = bench.drill(A, 4_370);
        at.recv_timeout(GATE_WAIT)
            .expect("what is in front is being read");
        let request = instance_pause_as(A, mode);
        let paused = thread::scope(|scope| {
            let pausing = scope.spawn(|| {
                bench.host.process_request_for_test(
                    &request,
                    ConnectionId::new(4_374).expect("connection"),
                )
            });
            wait_until("the pause holds A", || {
                pause_stage(&bench.host, A).is_some()
            });
            go.send(()).expect("the read answers");
            pausing
                .join()
                .expect("the pause's thread")
                .expect("the pause's receipt")
        });
        // Any further read answers at once.
        drop(go);

        assert_eq!(
            bench.ended(A, ladder),
            (
                vec![
                    paused_at(RecoveryRung::ReturnHome),
                    paused_at(RecoveryRung::ApplicationRestart)
                ],
                RecoveryLadderOutcome::Exhausted,
                1
            ),
            "{case}"
        );
        let facts = bench.ladder(ladder);
        let (end, ..) = ladder_finished(&facts).expect("the ladder's end");
        assert_eq!(
            ladder_end_code(end),
            Some(HostCode::RecoveryLadderInterrupted.as_str()),
            "{case}"
        );
        assert!(
            !all_events(&bench.host).iter().any(|event| {
                event.sequence() > before && event.event_type() == EventType::TaskRequested
            }),
            "{case}: no package runs"
        );
        assert_eq!(bench.front_reads(A), 1, "{case}");
        assert!(bench.inputs().is_empty(), "{case}");
        for alias in [A, B, D] {
            assert!(bench.actions(alias).is_empty(), "{case}: {alias}");
        }
        assert_eq!(
            bench.state(A).capture_count.load(Ordering::Acquire),
            captures,
            "{case}: no frame"
        );
        assert_eq!(
            paused.state(),
            RuntimeReceiptState::Completed,
            "{case}: {paused:?}"
        );
        assert_eq!(
            pause_stage(&bench.host, A),
            Some(InstancePauseStage::Released),
            "{case}"
        );
        bench.close();
    }
}

/// What a ladder knows in front it knows under its own lease only. A's ladder saw A in front and
/// holds on a moving screen when "pause all" ends it. B gets the device next, its screen is A's home,
/// which A's package would press on, and the device does not say what is in front. To A's
/// return-home rung, run again by the ladder that gets the device back after B, what was seen before
/// stands for nothing: it is kept back, nothing is pressed in B, and the application restart
/// recovers A.
#[test]
fn ladder_front_13_a_rerun_after_the_device_changed_hands_reads_anew() {
    let packages = TempDir::new().expect("tempdir");
    let bench = Bench::start(
        &packages,
        json!({
            "trigger_defaults": {"respect_cooldown": false},
            "busy": screen_hold()
        }),
    );
    bench.front_until_started(A, Some(APP_A));
    bench.screen_until_started(A, Some(NO_PAGE), true);
    let holding = bench.drill(A, 4_370);
    bench.await_hold(holding, 1);
    let all = pause(&bench.host, SchedulingPauseScope::Global, 4_374);
    assert_eq!(all.state(), RuntimeReceiptState::Completed, "{all:?}");
    assert_eq!(
        bench.ended(A, holding),
        (
            vec![
                held(HostCode::RecoveryRungScreenChanging),
                paused_at(RecoveryRung::ReturnHome)
            ],
            RecoveryLadderOutcome::Exhausted,
            1
        )
    );
    assert_eq!(bench.front_reads(A), 1, "the first ladder's one read");
    wait_until("the device is free", || {
        bench.claims(A) == (None, Vec::new())
    });
    let on = resume(&bench.host, SchedulingPauseScope::Global, 4_375);
    assert_eq!(on.state(), RuntimeReceiptState::Completed, "{on:?}");

    let ladder = bench.hand_over_from_b(|| {
        bench.front_until_started(A, None);
        bench.screen_until_started(A, None, false);
    });
    assert_eq!(
        bench.ended(A, ladder),
        (
            vec![
                kept_back_untold(&json!({})),
                recovered(RecoveryRung::ApplicationRestart)
            ],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    bench.await_d_goes_on();
    assert_eq!(
        bench.front_reads(A),
        3,
        "once more before the return-home package, once by the restart's switch"
    );
    assert!(bench.inputs().is_empty(), "nothing is pressed");
    assert_eq!(bench.actions(B), [ApplicationLifecycleAction::Stop]);
    assert_eq!(bench.actions(A), RESTARTED);
    bench.close();
}

/// The application restart rung ends busy itself: B, in front at first, was stopped and A's startup
/// package ended on its activity page, so A is known in front, which stands for the one read before
/// the return-home rerun, where the device does not say. The ladder waits and recovers A, where a
/// rung kept back would have left the climb with no rung to go on to. The startup package here is the
/// busy one itself, which starts nothing, so the rung's stop is A's one command.
#[test]
fn ladder_front_14_a_restart_that_ends_busy_is_held_and_rerun_without_an_answer() {
    let packages = TempDir::new().expect("tempdir");
    let startup = packages.path().join("busy-startup.zip");
    fs::write(&startup, busy_return_home_package()).expect("write the startup package");
    let bench = Bench::start_from(
        &packages,
        json!({"busy": busy_config(RECHECK_MS, MAX_WAIT_MS, "stop")}),
        &busy_return_home_package(),
        &startup,
    );
    let reads = AtomicUsize::new(0);
    *bench
        .state(A)
        .foreground_script
        .lock()
        .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
        (reads.fetch_add(1, Ordering::AcqRel) < 2).then(|| APP_B.to_owned())
    }));
    *bench.state(A).pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|_: usize, _: usize| vec![(0, NO_PAGE)]));
    let ladder = bench.drill(A, 4_370);
    bench.await_hold(ladder, 2);
    let mut expected = vec![
        kept_back(),
        rung(
            RecoveryRung::ApplicationRestart,
            RecoveryRungOutcome::Failed,
            Some(HostCode::RecoveryRungBusyOutcome),
        ),
    ];
    assert_eq!(finished_rungs(&bench.ladder(ladder)), expected);

    *bench.state(A).pixel_script.lock().expect("pixel script") = None;
    bench.clock.advance(RECHECK_MS);
    expected.push(recovered(RecoveryRung::ReturnHome));
    assert_eq!(
        bench.ended(A, ladder),
        (expected, RecoveryLadderOutcome::Recovered, 2)
    );
    assert_eq!(
        bench.front_reads(A),
        3,
        "before the return-home package, by the restart's switch and before the rerun"
    );
    assert!(bench.inputs().is_empty());
    assert_eq!(bench.actions(B), [ApplicationLifecycleAction::Stop]);
    assert!(bench.actions(D).is_empty(), "D was not in front");
    assert_eq!(bench.actions(A), [ApplicationLifecycleAction::Stop]);
    bench.close();
}

/// A whole climb on a phone that does not answer: A, B and D are three applications of one iOS
/// handset, on which a drill is refused, so A's scheduled run fails on a screen it does not know and
/// hands its key to the ladder, which climbs the handset's profile of two rungs. What is in front
/// answered for A to the run's own switch and answers nothing until A is started: the return-home
/// rung is skipped, caused by what the phone did not say and why, B and D are stopped once each, A is
/// restarted once and recovers, and nothing is pressed.
#[test]
fn ladder_front_15_a_phone_that_does_not_answer_skips_the_rung_and_restarts_the_application() {
    let root = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup(root.path());
    let startup = home_package(root.path());
    let startup = ContainedTaskRequest::new(startup.to_string_lossy().into_owned())
        .expect("the startup package's request");
    let members = [
        (POLICY_INSTANCE_ALIAS, APP_A),
        (B, APP_B),
        (D, "neutral.member.d"),
    ]
    .map(|(alias, application)| (alias, instance_id(), device_of(application)));
    let device = members
        .iter()
        .map(|(_, instance, _)| *instance)
        .min()
        .expect("three members");
    // The policy's configured identities are the registered aliases; only the first is available.
    let mut facts = policy_facts();
    for (alias, ..) in &members[1..] {
        let mut other = facts.instances[0].clone();
        other.instance_id = (*alias).to_owned();
        other.available = false;
        facts.instances.push(other);
    }
    let mut provider = FakeProvider::from_entries(
        members
            .iter()
            .map(|(alias, instance, state)| ((*alias).to_owned(), *instance, Arc::clone(state))),
    );
    for (alias, instance, _) in &members {
        provider =
            provider.with_resolved_for(alias, resolved_handset(alias, *instance, bound_ios()));
    }
    let host = RuntimeHost::start(
        host_config
            .with_policy_inputs(PolicyInputSnapshot::new(facts.clone(), policy_resources()))
            .with_startup_packages(
                members
                    .iter()
                    .map(|(alias, ..)| ((*alias).to_owned(), startup.clone()))
                    .collect(),
            )
            .with_device_keys(
                members
                    .iter()
                    .map(|(_, instance, _)| (*instance, device))
                    .collect(),
            )
            .with_device_group_names(
                members
                    .iter()
                    .map(|(alias, ..)| ((*alias).to_owned(), GROUP.to_owned()))
                    .collect(),
            ),
        Arc::new(provider),
    )
    .expect("the phone's host");
    let context = admit_x(&host, &facts, &request);

    let [(_, _, a), (_, _, b), (_, _, d)] = &members;
    let answered = AtomicUsize::new(0);
    *a.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |_: usize, commands: usize| {
            (commands > 0 || answered.fetch_add(1, Ordering::AcqRel) == 0).then(|| APP_A.to_owned())
        }));
    let phone = Arc::downgrade(a);
    *a.pixel_script.lock().expect("pixel script") = Some(Arc::new(move |_: usize, _: usize| {
        let started = phone
            .upgrade()
            .is_some_and(|live| live.application_count.load(Ordering::Acquire) > 0);
        if started {
            Vec::new()
        } else {
            vec![(0, NO_PAGE)]
        }
    }));
    let reads = a.foreground_reads.load(Ordering::Acquire);
    let failed = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");
    assert!(!failed.is_fatal(), "{}", failed.code());
    wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);

    let events = all_events(&host);
    let (rungs, profile) = phases(&events)
        .into_iter()
        .find_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { rungs, profile, .. } => {
                Some((rungs, profile))
            }
            _ => None,
        })
        .expect("the ladder's start");
    assert_eq!(profile.as_deref(), Some("handset"));
    assert_eq!(
        rungs,
        [RecoveryRung::ReturnHome, RecoveryRung::ApplicationRestart].map(|rung| {
            RecoveryRungPlan {
                rung,
                state: RecoveryRungState::Pending,
                reason: None,
            }
        })
    );
    assert_eq!(
        finished_rungs(&events),
        [
            kept_back_untold(&json!({"ios_front_problem": "ios_state_unheard"})),
            recovered(RecoveryRung::ApplicationRestart)
        ]
    );
    let (_, result, tried) = ladder_finished(&events).expect("the ladder's end");
    assert_eq!((result, tried), (RecoveryLadderOutcome::Recovered, 1));
    assert_eq!(
        a.foreground_reads.load(Ordering::Acquire) - reads,
        3,
        "by the run's switch, before the return-home package and by the restart's switch"
    );
    let commands = [a, b, d].map(|state| {
        state
            .application_actions
            .lock()
            .expect("fake application actions")
            .clone()
    });
    assert_eq!(
        commands,
        [
            RESTARTED.to_vec(),
            vec![ApplicationLifecycleAction::Stop],
            vec![ApplicationLifecycleAction::Stop]
        ]
    );
    for state in [a, b, d] {
        assert!(
            state
                .input_actions
                .lock()
                .expect("fake input actions")
                .is_empty(),
            "nothing is pressed"
        );
    }
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the phone's host");
}

/// A person takes over another member of the device while A's ladder waits. A was seen in front; its
/// return-home package met a screen that still moved, or ended busy, and runs again after the hold.
/// Meanwhile B is paused, which has no work of its own on the device and is handed back at once, and
/// opened by hand: another server's client of A's game, on a page A's package leaves by a press. The
/// rerun reads B in front: the rung is skipped and nothing is pressed in B. The climb goes on to its
/// next rung.
#[test]
fn ladder_front_16_another_member_opened_by_hand_during_a_hold_keeps_the_rerun_back() {
    let packages = TempDir::new().expect("tempdir");
    for (case, hold, return_home, moving, code, shown) in [
        (
            "a moving screen",
            screen_hold(),
            return_home_package(),
            true,
            HostCode::RecoveryRungScreenChanging,
            None,
        ),
        (
            "a busy end",
            busy_config(RECHECK_MS, MAX_WAIT_MS, "stop"),
            busy_return_home_package(),
            false,
            HostCode::RecoveryRungBusyOutcome,
            Some(BUSY_ERROR),
        ),
    ] {
        let bench = Bench::start_with(&packages, json!({"busy": hold}), &return_home);
        bench.front_until_started(A, Some(APP_A));
        bench.screen_until_started(A, Some(NO_PAGE), moving);
        let ladder = bench.drill(A, 4_370);
        bench.await_hold(ladder, 1);
        let paused = pause(&bench.host, instance_scope(B), 4_374);
        assert_eq!(
            paused.state(),
            RuntimeReceiptState::Completed,
            "{case}: {paused:?}"
        );
        assert_eq!(
            pause_stage(&bench.host, B),
            Some(InstancePauseStage::Released),
            "{case}"
        );
        bench.front_until_started(A, Some(APP_B));
        bench.screen_until_started(A, shown, false);
        bench.clock.advance(RECHECK_MS);
        assert_eq!(
            bench.ended(A, ladder),
            (
                vec![
                    held(code),
                    kept_back(),
                    recovered(RecoveryRung::ApplicationRestart)
                ],
                RecoveryLadderOutcome::Recovered,
                2
            ),
            "{case}"
        );
        assert!(bench.inputs().is_empty(), "{case}: nothing is pressed");
        assert_eq!(
            bench.front_reads(A),
            3,
            "{case}: before each run of the package, and by the restart's switch"
        );
        bench.close();
    }
}

/// A fake device each of whose application commands takes `each_ms` on the manual Runtime clock;
/// nothing else of it changes.
struct SlowCommands {
    clock: Arc<ManualRuntimeClock>,
    each_ms: u64,
}

impl FakePairedDevice for SlowCommands {
    fn open(
        &self,
        _instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<()> {
        Ok(())
    }

    fn switch(
        &self,
        _instance_alias: &str,
        _touch: actingcommand_device::TouchBackendChoice,
        _capture: actingcommand_device::CaptureBackendChoice,
    ) -> DeviceResult<Option<u32>> {
        Ok(None)
    }

    fn resolved_index(&self, _instance_alias: &str) -> Option<u32> {
        None
    }

    fn application(&self, _action: ApplicationLifecycleAction) {
        self.clock.advance(self.each_ms);
    }

    fn capture(&self) -> DeviceResult<()> {
        Ok(())
    }
}
