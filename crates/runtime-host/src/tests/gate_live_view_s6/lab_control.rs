// SPDX-License-Identifier: AGPL-3.0-only

// The Lab's probe of a device window's control (since 0.12.205; contracts/lab-two-entries.md §9.3, "A
// probe of a window's control"): the row's own code (`lab_ops::live_view_probe::control`), connected as
// the command line connects, against a real host and this gate's fakes. What is counted is what
// reached the device. The row's clock is a count that only its pauses move, the host's is its manual
// one; the host's threads take their own time, so a pause lasts until the row's window is live.
// - s6_l1: one call presses the phone once, at the pixel given, on the frame its own refresh took: one
//   intent and one commit in the ledger, under the ids the answer names; the device is free again and a
//   person's earlier pause is as it was. A point outside the phone is refused by the Runtime: nothing
//   more reaches the phone, and it is handed back too.
// - s6_l2: a phone another window holds, or a task has, is left to them: the row fails, nothing reaches
//   the phone, the other's claim stands and nothing of the row stays in the queue. Once the phone is
//   free the same call presses it once. Under a pause with a deadline it is refused, the pause as it
//   was.
// - s6_l3: a discovered emulator, the Runtime's check of its name and port for the window's video held:
//   the row asks for nothing meanwhile. Once the window is live it holds the device, and both its
//   refreshes pass the Runtime's own check of the target and capture from the emulator. A row that took
//   over at once is refused there, before any capture. The fake's frames are no paired session's, so
//   the Runtime calls both stale: no third refresh, no press, the emulator handed back.

use super::*;
use actingcommand_contract::{InstancePauseStage, SchedulingPauseMode, SchedulingPauseReason};
use actingcommand_lab_ops::front::{self, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::live_view_probe::{Failure, ProbeClock, control as lab};
use actingcommand_runtime_client::RuntimeClient;
use serde_json::Map;
use std::cell::Cell;

/// The phone's screen: longer than the longest edge of a window's picture, 1280 × 576.
const PHONE: (u32, u32) = (2_400, 1_080);
/// A point of it, and the pixel of the picture the host presses there.
const POINT: (u32, u32) = (1_201, 541);
const PICTURE: (u32, u32) = (641, 289);

/// The row's clock: milliseconds only its pauses add, and what happens beside the row in each.
struct Counted<'a> {
    ms: Cell<u64>,
    beside: &'a dyn Fn(),
}

impl ProbeClock for Counted<'_> {
    fn now_ms(&self) -> u64 {
        self.ms.get()
    }

    fn pause(&self, ms: u64) {
        self.ms.set(self.ms.get() + ms);
        (self.beside)();
    }
}

/// Waits until the window `view_id` of `host` is live.
fn window_live(host: &RuntimeHost, ids: &IdentifierIssuer, view_id: u64) {
    let shown = || status_of(host, ids, connection(4_699), view_id);
    wait_until_or(
        "the row's window to be live",
        || shown().state == LiveViewState::Live,
        || format!("{:?}", shown()),
    );
}

/// A host of the phone, its screen [`PHONE`].
fn phone(console: u64) -> Managed {
    let managed = Managed::start_on(console, json!({}), true);
    *managed
        .state
        .physical_task_extent
        .lock()
        .expect("phone size") = Some(PHONE);
    managed
}

/// `live-view control` at `(x, y)` on the host of `root`, on a connection of its own that ends with the
/// call; `beside` runs in each pause of the row.
fn row_at(
    root: &TempDir,
    (x, y): (u32, u32),
    wait_seconds: u64,
    beside: &dyn Fn(),
) -> Result<Map<String, Value>, Failure> {
    let client = RuntimeClient::connect(front::config(
        Front::Actinglab(Initiator::LabCli),
        root.path(),
    ))
    .expect("the Lab connects");
    let asked = lab::Asked { x, y, wait_seconds };
    let ms = Cell::new(0);
    lab::control(&client, ALIAS, asked, &Counted { ms, beside })
}

/// [`row_at`] on the phone. Its window is the host's `view_id`th, and each pause lasts until it is live.
fn lab_taps(
    managed: &Managed,
    view_id: u64,
    point: (u32, u32),
    wait_seconds: u64,
) -> Result<Map<String, Value>, Failure> {
    row_at(&managed.root, point, wait_seconds, &|| {
        window_live(&managed.host, &managed.ids, view_id);
    })
}

/// What reached the phone, in order.
fn inputs(managed: &Managed) -> Vec<InputAction> {
    managed
        .state
        .input_actions
        .lock()
        .expect("the phone's inputs")
        .clone()
}

fn tap_at((x, y): (u32, u32)) -> InputAction {
    let pixel = |at: u32| i32::try_from(at).expect("a pixel of the phone");
    InputAction::Tap {
        x: pixel(x),
        y: pixel(y),
    }
}

/// The failed row's code and what it says it did.
fn failed(failure: Failure) -> (String, Map<String, Value>) {
    (
        failure.outcome.code().as_str().to_owned(),
        failure.answer.expect("what the row did"),
    )
}

#[test]
fn s6_l1_the_lab_taps_the_phone_once_where_it_is_told_and_hands_it_back() {
    let managed = phone(4_690);
    let host = &managed.host;
    let paused = pause(host, instance_scope(ALIAS), 4_691);
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let before = host.scheduling_pauses_for_test().expect("the pause");
    assert!(before.1.contains_key(ALIAS));

    let tapped = lab_taps(&managed, 1, POINT, 0).expect("the row taps");
    assert_eq!(inputs(&managed), [tap_at(POINT)]);
    assert_eq!(tapped["view_id"], 1);
    assert_eq!(tapped["video"]["state"], "live", "{tapped:?}");
    assert_eq!(tapped["refreshes"], 1);
    assert_eq!(tapped["takeover"]["state"], "held", "{tapped:?}");
    assert_eq!(
        (&tapped["taps_sent"], &tapped["handed_back"]),
        (&json!(1), &json!(true)),
        "{tapped:?}"
    );
    let (press, frame) = (&tapped["press"], &tapped["frame"]);
    assert_eq!(press["state"], "completed");
    assert_eq!(press["image"], json!({"x": PICTURE.0, "y": PICTURE.1}));
    assert_eq!(press["device"], json!({"x": POINT.0, "y": POINT.1}));
    assert_eq!(
        (
            &frame["width"],
            &frame["height"],
            &frame["device_width"],
            &frame["device_height"]
        ),
        (&json!(1_280), &json!(576), &json!(PHONE.0), &json!(PHONE.1))
    );
    assert_eq!(managed.claims(), (None, vec![]));
    assert_eq!(host.scheduling_pauses_for_test().expect("pause"), before);

    // The ledger holds that one tap, on the frame and under the action the answer names.
    let records = || {
        host.query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger")
            .into_iter()
            .filter(|event| matches!(event.payload(), EventPayload::Input(_)))
            .collect::<Vec<_>>()
    };
    let written = records();
    let [intent, committed] = written.as_slice() else {
        panic!("one intent and one outcome: {written:?}");
    };
    let EventPayload::Input(InputPayload::Intent(data)) = intent.payload() else {
        panic!("the intent: {intent:?}");
    };
    let basis = data.provenance().expect("the tap's basis").before_frame_id;
    assert_eq!(json!(basis), frame["frame_id"]);
    assert_eq!(json!(intent.links().action_id()), press["action_id"]);
    assert_eq!(json!(committed.links().action_id()), press["action_id"]);
    assert_eq!(committed.event_type(), EventType::InputCommitted);
    assert_eq!(json!(committed.sequence()), press["terminal_sequence"]);

    // Past the phone's right edge: sent as given, refused by the Runtime.
    let outside = lab_taps(&managed, 2, (PHONE.0, 0), 0).expect_err("no such point");
    let (code, did) = failed(outside);
    assert_eq!(code, "live_view_control_point_outside");
    assert_eq!(did["press"]["state"], "denied", "{did:?}");
    assert!(did["press"].get("device").is_none(), "{did:?}");
    assert_eq!(did["handed_back"], true);
    assert_eq!(inputs(&managed), [tap_at(POINT)], "nothing more");
    assert_eq!(records().len(), 2);
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");
}

#[test]
fn s6_l2_a_phone_somebody_else_has_is_left_to_them_and_not_pressed() {
    let managed = phone(4_692);
    let host = &managed.host;

    // Another window holds it: refused at once, however long the row may wait.
    let peer = managed.window(managed.console);
    let control_id = held(&managed.command(peer.view_id, Control::TakeOver {}));
    let (code, did) = failed(lab_taps(&managed, 2, POINT, 30).expect_err("it is held"));
    assert_eq!(code, "live_view_control_busy");
    assert_eq!(did["takeover"]["state"], "refused", "{did:?}");
    assert_eq!(did["takeover"]["polls"], 0);
    assert_eq!(
        (&did["taps_sent"], &did["handed_back"]),
        (&json!(0), &json!(true))
    );
    assert_eq!(managed.claims(), (Some(ClaimKind::ClientLease), vec![]));
    assert_eq!(
        held(&managed.command(peer.view_id, Control::Poll { control_id })),
        control_id,
        "the other window still holds it"
    );
    managed.close(&peer);
    assert_eq!(managed.claims(), (None, vec![]));

    // A task has it: asked for, waited for as long as the row may, then left.
    let task = host
        .request_host_claim_for_test(ALIAS, ClaimKind::DirectTaskRun)
        .expect("the task");
    let token = task.granted.as_ref().expect("the task has the phone");
    let (code, did) = failed(lab_taps(&managed, 3, POINT, 3).expect_err("the task goes on"));
    assert_eq!(code, "lab_live_view_tap_not_sent");
    assert_eq!(did["takeover"]["state"], "waiting", "{did:?}");
    assert_eq!(did["takeover"]["polls"], 3);
    assert_eq!(
        (&did["taps_sent"], &did["handed_back"]),
        (&json!(0), &json!(true))
    );
    assert_eq!(
        managed.claims(),
        (Some(ClaimKind::DirectTaskRun), vec![]),
        "the task keeps it, and nothing of the row waits for it"
    );
    assert!(inputs(&managed).is_empty());

    // The task gives it back: nobody else gets it, and the same call now presses it once.
    host.release_host_claim_for_test(&task, token)
        .expect("the task ends");
    assert_eq!(managed.claims(), (None, vec![]));
    let tapped = lab_taps(&managed, 4, POINT, 3).expect("the phone is free");
    assert_eq!(tapped["press"]["state"], "completed", "{tapped:?}");
    assert_eq!(inputs(&managed), [tap_at(POINT)]);
    assert_eq!(managed.claims(), (None, vec![]));

    // A tool's hold with a deadline, as a takeover places one: the window opens, the takeover is refused.
    let now = managed.clock.sample().expect("time").unix_ms;
    let paused = send(
        host,
        &managed.ids,
        connection(4_693),
        RuntimeOperation::PauseScheduling {
            scope: instance_scope(ALIAS),
            pause_reason: SchedulingPauseReason::new("agent.hold").expect("pause reason"),
            drain_timeout_ms: 5_000,
            pause_mode: SchedulingPauseMode::QuietOrLift,
            expires_at_unix_ms: Some(now + 600_000),
        },
    );
    assert_eq!(paused.state(), RuntimeReceiptState::Completed, "{paused:?}");
    let before = host.scheduling_pauses_for_test().expect("the hold");
    assert_eq!(before.1[ALIAS].stage, InstancePauseStage::Released);
    let (code, did) = failed(lab_taps(&managed, 5, POINT, 3).expect_err("it is held"));
    assert_eq!(code, "live_view_control_unavailable");
    assert_eq!(did["video"]["state"], "live", "{did:?}");
    assert_eq!(did["takeover"]["state"], "refused", "{did:?}");
    assert_eq!(
        (&did["taps_sent"], &did["handed_back"]),
        (&json!(0), &json!(true))
    );
    assert_eq!(host.scheduling_pauses_for_test().expect("the hold"), before);
    assert_eq!(inputs(&managed), [tap_at(POINT)], "nothing more");
    assert_eq!(managed.claims(), (None, vec![]));
    managed.host.close().expect("close host");
}

#[test]
fn s6_l3_an_emulator_is_asked_for_once_its_windows_own_check_is_over() {
    let displays = FakeDisplays::default();
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let (state, host) = paired_emulator(&root, &clock, &displays);
    let ids = IdentifierIssuer::new().expect("issuer");
    let claims = || host.instance_claims_for_test(ALIAS).expect("claims");
    // The same emulator answers the window's own check and the one each refresh makes.
    for _ in 0..3 {
        state
            .emulator
            .script_read(emulator_controller::running_state(FAKE_EMULATOR_ADB_PORT));
    }
    let (began, in_check) = mpsc::channel();
    let (answer_it, go_on) = mpsc::channel();
    *state.state_read_hold.lock().expect("hold the check") = Some((began, go_on));
    let checking = Cell::new(true);
    let captures = || state.capture_count.load(Ordering::Acquire);
    let before = captures();

    let refused = row_at(&root, (1, 1), 0, &|| {
        if checking.replace(false) {
            in_check
                .recv_timeout(GATE_WAIT)
                .expect("the window's own check runs");
            assert_eq!(claims(), (None, vec![]), "the emulator is not asked for");
            answer_it.send(()).expect("the check goes on");
        }
        window_live(&host, &ids, 1);
    })
    .expect_err("the fake's frames are no paired session's");

    assert!(!checking.get(), "the row waited for the check");
    let (code, did) = failed(refused);
    assert_eq!(code, "live_view_control_frame_stale", "{did:?}");
    assert_eq!(did["video"]["state"], "live", "{did:?}");
    assert_eq!(did["takeover"]["state"], "held", "{did:?}");
    assert_eq!(did["refreshes"], 2);
    assert_eq!(captures() - before, 2, "both reached the emulator");
    assert_eq!(
        (&did["taps_sent"], &did["handed_back"]),
        (&json!(0), &json!(true))
    );
    assert!(
        !host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("the ledger")
            .iter()
            .any(|event| event.event_type() == EventType::InputIntent)
    );
    assert_eq!(claims(), (None, vec![]));
    host.close().expect("close host");
}
