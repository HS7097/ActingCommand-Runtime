// SPDX-License-Identifier: AGPL-3.0-only

// 0.12.185 (the owner's decision of 12-24; the coordinator's rulings of 12-25 on the foreground
// gate; contracts/application-lifecycle.md, "The foreground gate"): no input of an emulator or an
// Android handset is refused by the application in front or by the window that holds the focus, and
// none reads either; the ledger records every input. Through the host's own request entry and runs
// on a fake device that counts each foreground and each window focus query:
// - s1: an emulator with another application in front: a tap, a long tap, a swipe, two drags and
//   the back key are each sent, each with its intent and its commit, no `command.rejected`, and
//   nothing in front is asked for.
// - s2: an Android handset whose default display's focus is another package's window, a system
//   window, nothing, no block of it, or cannot be read: a tap and the back key are sent, and the
//   focus is never read.
// - s3: with adb answering nothing an input is sent all the same: `device.connected`,
//   `application.foreground` and `task.page` stay and the instance is not fenced.
// - s5: a scheduled run whose tap leaves a screen its package does not know, another application in
//   front throughout, ends with the arrival wait's own code, and the shipped trigger item
//   `pack_logic` starts one ladder for it.
// - s6: the switch before an iOS handset's run records no `application.foreground`, its application
//   in front or behind (an emulator's, and the values it writes, are `gate_mapp2b`'s
//   `fg_gate_gone_s6`).
// - s7: a store update package's own run on an Android handset with another application in front
//   throughout and its window holding the focus completes, its store step's tap sent, nothing in
//   front asked for; with no store allowed the run is refused at its start, before any capture.
// The Lab's half (a tap while the application does not run is sent and its record says performed)
// is `gate_hs5`'s. An iOS handset's coordinate input reads its orientation alone since 0.12.196
// (`gate_479_ios_run`); s1, s2, s5 and s7 count that nobody else's does. The packages are made up, the
// serial is a neutral fake; nothing sleeps but
// bounded waits (s7's run waits on the system clock as STORE-FG-2's T9 does).

use super::gate_369_s6c::send;
use super::gate_398_rd1b::{bound, resolved_handset};
use super::gate_403::status_fence;
use super::gate_479_ios_entry::{Device, Lone, completed_run, startup_scheduled};
use super::gate_store_fg2::{ListingText, STORE, allowing, manifest, pixels, store_package};
use super::instance_workers::{
    admit_ladder_run, all_events, ladder_setup_with_package, phases, wait_for_ladder_end,
    wait_until,
};
use super::*;
use actingcommand_contract::{
    APPLICATION_FOREGROUND_FACT_KEY, DisplayFocusView, RecoveryTriggerStage, RequestId,
    RuntimeFactRecord, RuntimeFactScope, RuntimeLifecyclePhase, RuntimePayload, WindowFocusKind,
};
use actingcommand_execution_kernel::ExecutionKernelCode;
use serde_json::json;

const ALIAS: &str = "neutral.instance.free";
const SERIAL: &str = "TESTSERIAL5159";
/// The instance's assigned application (the registration's and the fake's).
const GAME: &str = "neutral.application";
/// A package whose window holds the focus over the resumed application: a dialog's.
const DIALOG: &str = "com.example.dialog";
/// Another application, resumed in front.
const OTHER: &str = "com.example.other";
/// A first pixel the scheduled run's package knows no page by.
const ELSEWHERE: [u8; 3] = [0, 128, 0];

/// What one window focus query of the fake device answers.
type FocusAnswer = DeviceResult<Vec<DisplayFocusView>>;

fn application(display_id: u32, package: &str) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::Application,
        package: Some(package.to_owned()),
        window: None,
        user: Some(0),
    }
}

fn system_window(display_id: u32, word: &str) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::SystemWindow,
        package: None,
        window: Some(word.to_owned()),
        user: Some(0),
    }
}

fn no_focus(display_id: u32) -> DisplayFocusView {
    DisplayFocusView {
        display_id,
        focus: WindowFocusKind::NoFocus,
        package: None,
        window: None,
        user: None,
    }
}

fn back() -> InputAction {
    InputAction::Key {
        key: "back".to_owned(),
    }
}

/// `state`'s device reports `package` resumed in front from now on.
fn put_in_front(state: &FakeState, package: &'static str) {
    *state.foreground_script.lock().expect("foreground script") =
        Some(Arc::new(move |_inputs: usize, _applications: usize| {
            Some(package.to_owned())
        }));
}

/// A started host and its one instance's fake device.
struct Fixture {
    _root: TempDir,
    host: RuntimeHost,
    state: Arc<FakeState>,
    id: InstanceId,
}

/// A host whose one instance `ALIAS` is an Android handset bound to `SERIAL` (`handset` true) or an
/// emulator.
fn fixture(handset: bool) -> Fixture {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    let id = instance_id();
    let provider = FakeProvider::one(ALIAS, id, Arc::clone(&state));
    let provider = if handset {
        provider.with_resolved_for(ALIAS, resolved_handset(ALIAS, id, bound(ALIAS, SERIAL)))
    } else {
        provider
    };
    let host = RuntimeHost::start(config(&root), Arc::new(provider)).expect("runtime host");
    Fixture {
        _root: root,
        host,
        state,
        id,
    }
}

/// A person's lease on `ALIAS`, on `connection`.
fn lease(host: &RuntimeHost, connection: u64) -> LeaseToken {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let granted = send(
        host,
        RuntimeOperation::acquire_lease(ALIAS, ids.mint_holder_id().expect("holder")),
        connection,
    );
    let Some(RuntimeResult::LeaseGranted { token }) = granted.result() else {
        panic!("a lease on {ALIAS}: {granted:?}");
    };
    token.clone()
}

/// `action` under `token` on `connection`, with no frame.
fn input(
    host: &RuntimeHost,
    token: &LeaseToken,
    action: InputAction,
    connection: u64,
) -> RuntimeReceipt {
    send(
        host,
        RuntimeOperation::Input {
            token: token.clone(),
            action,
            frame: None,
        },
        connection,
    )
}

/// How many of the records linked to `request` are of `event_type`.
fn records_of(host: &RuntimeHost, request: RequestId, event_type: EventType) -> usize {
    host.query_persisted_events_for_test(EventQuery {
        request_id: Some(request),
        event_type: Some(event_type),
        ..EventQuery::default()
    })
    .expect("the request's records")
    .len()
}

/// The input was sent: its request completed with one intent and one commit, and nothing of it was
/// rejected.
#[track_caller]
fn assert_sent(host: &RuntimeHost, receipt: &RuntimeReceipt, case: &str) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{case}: {receipt:?}"
    );
    let request = receipt.request_id();
    assert_eq!(
        (
            records_of(host, request, EventType::InputIntent),
            records_of(host, request, EventType::InputCommitted),
            records_of(host, request, EventType::CommandRejected),
        ),
        (1, 1, 0),
        "{case}: one intent, one commit, no refusal"
    );
}

/// Every `application.foreground` among `events`, in order: the package each names.
fn foreground_records(events: &[PersistedEvent]) -> Vec<ContractFactValue> {
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(recorded))
                if recorded.record().key == APPLICATION_FOREGROUND_FACT_KEY =>
            {
                Some(recorded.record().value.clone())
            }
            _ => None,
        })
        .collect()
}

impl Fixture {
    /// How many foreground and how many window focus queries of the instance were asked, and (since
    /// 0.12.196) how many reads of an iOS handset's orientation.
    fn reads(&self) -> (usize, usize, usize) {
        (
            self.state.foreground_reads.load(Ordering::Acquire),
            self.state.window_focus_reads.load(Ordering::Acquire),
            self.state.ios_orientation_reads.load(Ordering::Acquire),
        )
    }

    /// Every action the device's input backend took one by one, in order.
    fn actions(&self) -> Vec<InputAction> {
        self.state
            .input_actions
            .lock()
            .expect("fake input actions lock")
            .clone()
    }

    /// How many segmented plans (drags) the device's input backend took.
    fn drags(&self) -> usize {
        self.state
            .segmented_swipe_plans
            .lock()
            .expect("fake segmented swipe plans lock")
            .len()
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

// s1: an emulator with another application in front: every kind of input the removed gate held is
// sent, nothing in front asked for.
#[test]
fn fg_gate_gone_s1_an_emulator_sends_every_input_with_another_application_in_front() {
    let run = fixture(false);
    put_in_front(&run.state, OTHER);
    let token = lease(&run.host, 5181);
    let reads = run.reads();
    let taken = run.actions().len();
    let direct = [
        InputAction::Tap { x: 4, y: 3 },
        InputAction::LongTap {
            x: 4,
            y: 3,
            duration_ms: 500,
        },
        InputAction::Swipe {
            x1: 1,
            y1: 2,
            x2: 3,
            y2: 4,
            duration_ms: 200,
        },
        back(),
    ];
    let drags = [
        InputAction::SingleTouchDragWithVerticalBrakeV1 {
            x1: 1091,
            y1: 355,
            x2: 119,
            y2: 363,
            x3: 119,
            y3: 263,
            horizontal_duration_ms: 200,
            corner_hold_ms: 150,
            brake_distance_px: 100,
            brake_duration_ms: 200,
            slope_in: 2,
            slope_out: 0,
        },
        InputAction::SingleTouchDragWithPauseAndBrakeV1 {
            x1: 1000,
            y1: 360,
            x2: 200,
            y2: 360,
            drag_duration_ms: 400,
            pause_ms: 150,
            x3: 200,
            y3: 260,
            brake_duration_ms: 200,
        },
    ];

    for action in direct.iter().chain(&drags) {
        let receipt = input(&run.host, &token, action.clone(), 5181);
        assert_sent(&run.host, &receipt, &format!("{action:?}"));
    }

    assert_eq!(
        run.actions()[taken..],
        direct,
        "each reached the device as it is"
    );
    assert_eq!(run.drags(), drags.len(), "and each drag, one plan each");
    assert_eq!(run.reads(), reads, "nothing in front was asked for");
    run.close();
}

// s2: an Android handset whose default display's focus is not its application's window, however it
// reads: a tap and the back key are sent, the focus never read.
#[test]
fn fg_gate_gone_s2_an_android_handset_sends_whatever_window_holds_the_focus() {
    let run = fixture(true);
    put_in_front(&run.state, OTHER);
    let token = lease(&run.host, 5182);
    let reads = run.reads();
    let taken = run.actions().len();
    let cases: [(&str, FocusAnswer); 5] = [
        ("another package's window", Ok(vec![application(0, DIALOG)])),
        (
            "a system window",
            Ok(vec![system_window(0, "NotificationShade")]),
        ),
        ("no focus", Ok(vec![no_focus(0)])),
        (
            "no block of the default display",
            Ok(vec![application(2, GAME)]),
        ),
        (
            "a read that would fail",
            Err(DeviceError::fatal(
                "synthetic window focus query: dumpsys exited with status 1",
            )),
        ),
    ];
    let sent = cases.len() * 2;
    for (case, focus) in cases {
        *run.state.window_focus.lock().expect("window focus") = Some(focus);
        for action in [InputAction::Tap { x: 4, y: 3 }, back()] {
            let receipt = input(&run.host, &token, action, 5182);
            assert_sent(&run.host, &receipt, case);
        }
    }
    assert_eq!(run.actions().len(), taken + sent, "each reached the device");
    assert_eq!(
        run.reads(),
        reads,
        "neither the front nor the focus was read"
    );
    run.close();
}

// s3: with adb answering nothing (every foreground query and every baseline probe fails) an input is
// sent: no fact of the instance's connection is dropped and the instance is not fenced.
#[test]
fn fg_gate_gone_s3_an_input_is_sent_with_adb_lost_and_drops_no_fact() {
    let run = fixture(false);
    let scope = RuntimeFactScope::Instance {
        instance_id: run.id,
    };
    let observed_at_unix_ms = unix_ms_now().expect("wall clock");
    let facts = [
        ("device.connected", ContractFactValue::Boolean(true)),
        (
            APPLICATION_FOREGROUND_FACT_KEY,
            ContractFactValue::String(GAME.to_owned()),
        ),
        (
            "task.page",
            ContractFactValue::String("neutral/home".to_owned()),
        ),
    ];
    for (key, value) in &facts {
        run.host
            .record_runtime_fact_for_test(RuntimeFactRecord {
                scope: scope.clone(),
                key: (*key).to_owned(),
                value: value.clone(),
                observed_at_unix_ms,
                source: OriginModule::Runtime,
                ttl_ms: None,
            })
            .expect("record the fact");
    }
    *run.state
        .adb_lost_until_emulator_stop
        .lock()
        .expect("lost adb transport") = Some(DeviceError::fatal("synthetic adb: device offline"));
    let token = lease(&run.host, 5183);
    let reads = run.reads();

    let receipt = input(&run.host, &token, InputAction::Tap { x: 4, y: 3 }, 5183);

    assert_sent(&run.host, &receipt, "a tap with adb lost");
    for (key, value) in facts {
        assert_eq!(
            run.host
                .runtime_fact_for_test(&scope, key)
                .expect("the fact store reads")
                .map(|record| record.value),
            Some(value),
            "{key} stays"
        );
    }
    assert_eq!(status_fence(&run.host, ALIAS), None, "no fence");
    assert_eq!(run.reads(), reads, "nothing in front was asked for");
    run.close();
}

// s5: another application in front throughout; the scheduled run's tap is sent, the screen after it
// is none its package knows, and the run ends with the arrival wait's own code; its failure starts
// one ladder by the shipped item `pack_logic`.
#[test]
fn fg_gate_gone_s5_a_tap_that_leaves_an_unknown_screen_ends_at_the_arrival_wait_and_climbs() {
    let root = TempDir::new().expect("tempdir");
    let package = neutral_contained_task_package_with_task(
        true,
        br#"{
            "schema_version":"0.6",
            "task_id":"task",
            "game":"neutral",
            "server_scope":["test"],
            "coordinate_space":{"width":2,"height":1},
            "entry_page":"home",
            "target_page":"terminal",
             "operations":[{
                 "id":"open_terminal",
                 "from":"home",
                 "to":"terminal",
                 "click":{"kind":"point","x":1,"y":0},
                 "unguarded_trusted_coordinate":true,
                 "retryable":false
             }]
        }"#,
    );
    let (host_config, request) = ladder_setup_with_package(root.path(), &package);
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    put_in_front(&state, OTHER);
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|_capture: usize, inputs: usize| {
            if inputs == 0 {
                Vec::new()
            } else {
                vec![(0, ELSEWHERE)]
            }
        }));
    let host = RuntimeHost::start(
        // No startup package, so no switch reads the front before the run.
        host_config.with_startup_packages(BTreeMap::new()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("runtime host");
    wait_until("the start to let go of the instance", || {
        let (holder, queued) = host
            .instance_claims_for_test(POLICY_INSTANCE_ALIAS)
            .expect("instance claims");
        holder.is_none() && queued.is_empty()
    });
    let context = admit_ladder_run(&host, &request);

    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run fails");

    let unconfirmed = ExecutionKernelCode::ContainedTaskStepUnconfirmed.as_str();
    assert!(!error.is_fatal(), "{}", error.code());
    assert_eq!(error.code(), unconfirmed);
    wait_for_ladder_end(&host, POLICY_INSTANCE_ALIAS);
    let events = all_events(&host);
    let run_id = context.run_id();
    let of_run = |event_type: EventType| {
        events
            .iter()
            .filter(|event| {
                event.event_type() == event_type && event.links().run_id() == Some(&run_id)
            })
            .count()
    };
    assert_eq!(
        (
            of_run(EventType::InputCommitted),
            of_run(EventType::CommandRejected)
        ),
        (1, 0),
        "the run's one tap was sent"
    );
    assert_eq!(
        state.ios_orientation_reads.load(Ordering::Acquire),
        0,
        "on the frame it was decided on, no orientation read"
    );
    let ladders = phases(&events)
        .into_iter()
        .filter_map(|(_, phase)| match phase {
            RuntimeLifecyclePhase::RecoveryLadderStarted { trigger, .. } => Some(trigger),
            _ => None,
        })
        .collect::<Vec<_>>();
    let [trigger] = ladders.as_slice() else {
        panic!("one ladder: {ladders:?}");
    };
    assert_eq!(trigger.stage, RecoveryTriggerStage::Task);
    assert_eq!(trigger.rule.as_deref(), Some("pack_logic"));
    assert_eq!(trigger.failure_code.as_str(), unconfirmed);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close host");
}

// s6: the switch before an iOS handset's run (it takes a person's run of a handset alone too) reads
// its application in front, then behind with a startup run that brings it there: neither writes
// `application.foreground`.
#[test]
fn fg_gate_gone_s6_an_ios_handsets_switch_records_no_application_foreground() {
    let lone = Lone::start(Device::Ios, true, None);
    let in_front = lone.front(Some(GAME));
    completed_run(&lone.run(5186));
    assert_eq!(in_front.load(Ordering::Acquire), 1, "the switch's read");
    assert_eq!(startup_scheduled(&lone.events()), None, "nothing to start");

    let behind = lone.front(None);
    completed_run(&lone.run(5186));
    assert_eq!(behind.load(Ordering::Acquire), 1, "the switch's read");
    let events = lone.events();
    assert!(
        startup_scheduled(&events).is_some(),
        "the startup run brought it to the front"
    );
    assert!(foreground_records(&events).is_empty());
    lone.close();
}

// ---- s7: a store update package's own run, on STORE-FG-2's store update package.

/// The store run's screens, by the run's effects so far (inputs and application commands), one per
/// capture, the last repeating: the listing; after the store tap the store updating, then done;
/// after the game's restart the game's home.
const STORE_SCENE: [&[&str]; 3] = [&["listing"], &["updating", "done"], &["home"]];

/// Scripts `state`'s frames by [`STORE_SCENE`], its effects counted from now on.
fn store_scene(state: &Arc<FakeState>) {
    let before =
        state.input_count.load(Ordering::Acquire) + state.application_count.load(Ordering::Acquire);
    let device = Arc::downgrade(state);
    let shown = std::sync::Mutex::new((usize::MAX, 0_usize));
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_capture: usize, inputs: usize| {
            let applications = device
                .upgrade()
                .map_or(0, |state| state.application_count.load(Ordering::Acquire));
            let effects = (inputs + applications).saturating_sub(before);
            let screens = STORE_SCENE[effects.min(STORE_SCENE.len() - 1)];
            let mut shown = shown.lock().expect("shown screens");
            if shown.0 != effects {
                *shown = (effects, 0);
            }
            let screen = screens[shown.1.min(screens.len() - 1)];
            shown.1 += 1;
            pixels(screen)
        }));
}

/// A host whose one instance `ALIAS` is an Android handset bound to `SERIAL` that reads the store
/// listing's text (STORE-FG-2's `ListingText`), its store allowlist `stores`, the device-state
/// sampler quiet (an hour), [`OTHER`] resumed in front with its window holding the focus, its frames
/// scripted by [`store_scene`]; and the path of STORE-FG-2's store update package, written beside
/// it.
fn store_fixture(stores: &[&str]) -> (Fixture, PathBuf) {
    let root = TempDir::new().expect("tempdir");
    let state = Arc::new(FakeState::default());
    state.observed_open.store(true, Ordering::Release);
    state.physical_task_geometry.store(true, Ordering::Release);
    let id = instance_id();
    let provider = FakeProvider::one(ALIAS, id, Arc::clone(&state))
        .with_resolved_for(ALIAS, resolved_handset(ALIAS, id, bound(ALIAS, SERIAL)))
        .with_vision_provider(Arc::new(ListingText));
    let mut file = allowing(stores);
    file["device_state"] = json!({"sample_interval_ms": 3_600_000, "fact_ttl_ms": 3_600_000});
    let host = RuntimeHost::start(
        config(&root).with_config_manifest(manifest(&file)),
        Arc::new(provider),
    )
    .expect("runtime host");
    put_in_front(&state, OTHER);
    *state.window_focus.lock().expect("window focus") = Some(Ok(vec![application(0, OTHER)]));
    store_scene(&state);
    let package = root.path().join("store-update.zip");
    fs::write(&package, store_package()).expect("write the store package");
    (
        Fixture {
            _root: root,
            host,
            state,
            id,
        },
        package,
    )
}

/// The store update package at `package` run on `ALIAS`, on `connection`.
fn run_store(host: &RuntimeHost, package: &Path, connection: u64) -> RuntimeReceipt {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    send(
        host,
        RuntimeOperation::run_contained_task(
            ALIAS,
            ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
        connection,
    )
}

#[test]
fn fg_gate_gone_s7_a_store_run_reads_nothing_in_front_and_an_unlisted_store_is_refused() {
    let (run, package) = store_fixture(&[STORE]);
    let reads = run.reads();
    let taken = run.actions().len();
    let receipt = run_store(&run.host, &package, 5187);
    assert!(
        matches!(receipt.result(), Some(RuntimeResult::ContainedTaskCompleted {
            task_result: TaskOutcome::Success, final_page: Some(page), ..
        }) if page == "neutral/home"),
        "the store run completes on home: {receipt:?}"
    );
    let actions = run.actions();
    assert!(
        matches!(&actions[taken..], [InputAction::Tap { .. }]),
        "the store tap alone: {actions:?}"
    );
    assert_eq!(
        run.reads(),
        reads,
        "neither the front nor the focus was read"
    );
    assert!(foreground_records(&all_events(&run.host)).is_empty());
    run.close();

    let (run, package) = store_fixture(&[]);
    let captures = run.state.capture_count.load(Ordering::Acquire);
    let taken = run.actions().len();
    let receipt = run_store(&run.host, &package, 5188);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        "application_store_not_allowed",
        "{receipt:?}"
    );
    assert_eq!(
        run.state.capture_count.load(Ordering::Acquire),
        captures,
        "refused before any capture"
    );
    assert_eq!(run.actions().len(), taken, "nothing sent");
    run.close();
}
