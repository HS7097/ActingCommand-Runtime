// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #437 LADDER-FRONT (0.12.205; `contracts/device-group.md`, "Where the switch runs";
//! `contracts/emulator-control.md`, "Rungs", `return_home`): on a member of a device group of
//! several the ladder's return-home package runs only with the member's own application in front,
//! read right before every run of it; otherwise the rung is skipped and the application restart,
//! which switches, recovers the member.
//!
//! A, B and D are one device group and C is alone on its own device, each with its own application
//! and the neutral startup package, whose one step restarts the application and whose home is the
//! fake device's first frame. The startup package's request binds the return-home package, which a
//! ladder without a failed run runs: a page graph from any page, `home` (that same first frame) to
//! `terminal`, by one press. A ladder is a person's device drill, which climbs as a trigger's does.
//! What is in front of the one device is what the climbing member's fake answers: the test's word
//! until the member's application took a command, its own application from then on; its captures
//! likewise. The Runtime clock is manual: only the kernel's waits, the fakes and the test move it.
//! Neutral names only.

use super::gate_369_s6c::{head, send};
use super::gate_387_d1c::ladder_manifest;
use super::gate_403::unconfirmed_input_failure;
use super::gate_411_b37::{busy_config, busy_return_home_package};
use super::gate_479_ios_entry::{self as handset, comparable, home_package};
use super::gate_480_pg2b::hold_next_rung_step;
use super::gate_ladder_renewal::admit_x;
use super::instance_workers::{
    all_events, ladder_end_code, ladder_finished, ladder_setup, phases, rung_outcomes,
    wait_for_ladder_end, wait_until,
};
use super::*;
use crate::codes::HostCode;
use actingcommand_contract::{
    RecoveryDrillMode, RecoveryLadderOutcome, RecoveryRung, RecoveryRungOutcome,
    RecoveryTriggerStage, RequestId, RuntimeLifecyclePhase,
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

/// A finished rung as [`rung_outcomes`] reads it.
type Rung = (RecoveryRung, RecoveryRungOutcome, Option<String>);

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
        let root = TempDir::new().expect("tempdir");
        let startup = home_package(packages.path());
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
        (rung_outcomes(&facts), result, tried)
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

fn rung(rung: RecoveryRung, result: RecoveryRungOutcome, code: Option<HostCode>) -> Rung {
    (rung, result, code.map(|code| code.as_str().to_owned()))
}

/// The return-home rung kept back: the member's application is not in front.
fn kept_back() -> Rung {
    rung(
        RecoveryRung::ReturnHome,
        RecoveryRungOutcome::Skipped,
        Some(HostCode::RecoveryRungSkippedNotInFront),
    )
}

fn recovered(which: RecoveryRung) -> Rung {
    rung(which, RecoveryRungOutcome::Recovered, None)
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
/// at the application restart. An iOS handset alone is no such member either, though its scheduled
/// runs switch.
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
/// an iOS handset but "in front" reads as (`gate_479_g3`), or the home screen. The rung is skipped;
/// the restart stops each other member once and starts A. Nothing is pressed.
#[test]
fn ladder_front_4_with_no_member_named_in_front_every_other_one_is_stopped_once() {
    let packages = TempDir::new().expect("tempdir");
    for front in [None, Some(LAUNCHER)] {
        let bench = Bench::start(&packages, json!({}));
        bench.front_until_started(A, front);
        assert_eq!(
            bench.climb(A, 4_370),
            (
                vec![kept_back(), recovered(RecoveryRung::ApplicationRestart)],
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
    let fail_next_read = || {
        *bench
            .state(A)
            .foreground_error_once
            .lock()
            .expect("one-shot foreground error") =
            Some(DeviceError::transient("fixture foreground query failed"));
    };
    let captures = bench.state(A).capture_count.load(Ordering::Acquire);
    // The restart rung's holding check, right before its own read.
    let (at, go) = hold_next_rung_step(&bench.host);

    let ladder = bench.hand_over_from_b(fail_next_read);
    at.recv_timeout(GATE_WAIT)
        .expect("the restart rung is about to switch");
    fail_next_read();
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

/// Every rerun of the return-home package asks anew. A's own application is in front at first and
/// the rung holds as before: on a moving screen no package knows, and on the package's activity
/// page. B's application is in front once the hold is over, its screen still, moving but on a page
/// the package knows, or still on home: each of the three reruns is kept back, nothing is pressed
/// and the application restart recovers A.
#[test]
fn ladder_front_7_a_rerun_after_a_hold_is_kept_back_too() {
    let packages = TempDir::new().expect("tempdir");
    let busy = busy_config(RECHECK_MS, MAX_WAIT_MS, "stop");
    for (case, hold, return_home, moving, held, later) in [
        (
            "settled",
            screen_hold(),
            return_home_package(),
            true,
            HostCode::RecoveryRungScreenChanging,
            (Some(NO_PAGE), false),
        ),
        (
            "an entry page on a moving screen",
            screen_hold(),
            return_home_package(),
            true,
            HostCode::RecoveryRungScreenChanging,
            (None, true),
        ),
        (
            "after a busy end",
            busy,
            busy_return_home_package(),
            false,
            HostCode::RecoveryRungBusyOutcome,
            (None, false),
        ),
    ] {
        let bench = Bench::start_with(&packages, json!({"busy": hold}), &return_home);
        bench.front_until_started(A, Some(APP_A));
        bench.screen_until_started(A, Some(NO_PAGE), moving);
        let ladder = bench.drill(A, 4_370);
        wait_until("the rung's first record", || {
            !rung_outcomes(&bench.ladder(ladder)).is_empty()
        });
        let held = rung(
            RecoveryRung::ReturnHome,
            RecoveryRungOutcome::Failed,
            Some(held),
        );
        let facts = bench.ladder(ladder);
        assert_eq!(rung_outcomes(&facts), [held.clone()], "{case}: it holds");
        assert!(ladder_finished(&facts).is_none(), "{case}: it holds");
        assert_eq!(bench.front_reads(A), 1, "{case}");

        let (first, still_moving) = later;
        bench.front_until_started(A, Some(APP_B));
        bench.screen_until_started(A, first, still_moving);
        bench.clock.advance(RECHECK_MS);
        assert_eq!(
            bench.ended(A, ladder),
            (
                vec![
                    held,
                    kept_back(),
                    recovered(RecoveryRung::ApplicationRestart)
                ],
                RecoveryLadderOutcome::Recovered,
                2
            ),
            "{case}"
        );
        assert_eq!(bench.front_reads(A), 3, "{case}");
        assert!(bench.inputs().is_empty(), "{case}");
        assert_eq!(
            bench.actions(B),
            [ApplicationLifecycleAction::Stop],
            "{case}"
        );
        assert_eq!(bench.actions(A), RESTARTED, "{case}");
        bench.close();
    }
}

/// After a hold no more than `hold.margin_ms` is left of the key, and the read of what is in front
/// before the rerun takes 20 s: the key is renewed first, so the rerun has it and recovers A.
#[test]
fn ladder_front_8_the_key_is_renewed_before_a_slow_read_after_a_hold() {
    const READ_MS: u64 = 20_000;
    let packages = TempDir::new().expect("tempdir");
    // A claim's time below the hold's, so that the hold renews the key and ends with the margin.
    let bench = Bench::start(
        &packages,
        json!({"hold": {"claim_ttl_ms": RECHECK_MS}, "busy": screen_hold()}),
    );
    let (clock, reads) = (Arc::clone(&bench.clock), AtomicUsize::new(0));
    *bench
        .state(A)
        .foreground_script
        .lock()
        .expect("foreground script") = Some(Arc::new(move |_: usize, _: usize| {
        if reads.fetch_add(1, Ordering::AcqRel) == 1 {
            clock.advance(READ_MS);
        }
        Some(APP_A.to_owned())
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
    assert_eq!(
        bench.ended(A, ladder),
        (
            vec![
                rung(
                    RecoveryRung::ReturnHome,
                    RecoveryRungOutcome::Failed,
                    Some(HostCode::RecoveryRungScreenChanging)
                ),
                recovered(RecoveryRung::ReturnHome),
            ],
            RecoveryLadderOutcome::Recovered,
            1
        )
    );
    assert_eq!(bench.front_reads(A), 2);
    bench.close();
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
        outcome
            .causes()
            .first()
            .map(|cause| cause.outcome().code().as_str()),
        Some(HostCode::RecoveryRungSkippedNotInFront.as_str())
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
        rung_outcomes(&events),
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
