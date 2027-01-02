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
// Since 0.12.206, the same row on the window's live video (`--on-video`; "On the live video" there), the
// phone's video a little smaller than its screen:
// - s6_l4: the corners reach the phone one after another where the picture of the frame named shows them,
//   and each answer has what the ledger holds of it: the points, the sizes, the lag and the age, and both
//   pictures. On a screen that stood still the five share the first one, and after each there is none,
//   with why; a tap on a screen that changed has its own, under its action. A plan of the corners before
//   them named the same pixels of the phone, and nothing reached it.
// - s6_l5: a phone turned by half a turn and a video that ended between two taps: the second is refused,
//   the answer says which part, how long the hold still is and, where the press was on its way, what it
//   was made on and its picture. No tap comes after it, and the phone is handed back.

use super::super::instance_workers::wait_until;
use super::*;
use actingcommand_contract::{
    CaptureRotation, InstancePauseStage, SchedulingPauseMode, SchedulingPauseReason,
};
use actingcommand_device::InputScreenState;
use actingcommand_lab_ops::front::{self, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::live_view_probe::control::video as on_video;
use actingcommand_lab_ops::live_view_probe::{Failure, ProbeClock, control as lab};
use actingcommand_runtime_client::RuntimeClient;
use serde_json::Map;
use std::cell::Cell;

/// The phone's screen: longer than the longest edge of a window's picture, 1280 × 576.
const PHONE: (u32, u32) = (2_400, 1_080);
/// A point of it, and the pixel of the picture the host presses there.
const POINT: (u32, u32) = (1_201, 541);
const PICTURE: (u32, u32) = (641, 289);
/// The phone's video: its screen without four rows above and four below.
const VIDEO: (u32, u32) = (2_400, 1_072);
/// The shipped `live_view.control.picture_after_ms`.
const AFTER_MS: u64 = 400;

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

/// `live-view control --on-video` with `taps` on the phone, whose window is the host's `view_id`th. In
/// each pause of the row the time of a later picture goes by and every picture due is stored; until the
/// first tap it lasts until the window is live, and `after_first` happens in the first one behind it.
fn lab_taps_on_video(
    managed: &Managed,
    view_id: u64,
    taps: on_video::Taps,
    after_first: &dyn Fn(),
) -> Result<Map<String, Value>, Failure> {
    lab_on_video(managed, view_id, (taps, false), after_first)
}

/// [`lab_taps_on_video`], or only the plan of `taps`.
fn lab_on_video(
    managed: &Managed,
    view_id: u64,
    (taps, plan): (on_video::Taps, bool),
    after_first: &dyn Fn(),
) -> Result<Map<String, Value>, Failure> {
    let host = &managed.host;
    let before = gestures(managed).len();
    let tapped = Cell::new(false);
    let beside = || {
        if !tapped.get() {
            if gestures(managed).len() > before {
                tapped.set(true);
                after_first();
            } else {
                window_live(host, &managed.ids, view_id);
            }
        }
        managed.clock.advance(AFTER_MS);
        wait_until("the pictures of the taps to be stored", || {
            host.press_pictures_settled_for_test()
                .expect("the pictures of the taps")
        });
    };
    let client = RuntimeClient::connect(front::config(
        Front::Actinglab(Initiator::LabCli),
        managed.root.path(),
    ))
    .expect("the Lab connects");
    let asked = on_video::Asked {
        taps,
        plan,
        wait_seconds: 0,
        settings: on_video::Settings {
            pause_ms: 100,
            ..on_video::Settings::default()
        },
    };
    let clock = Counted {
        ms: Cell::new(0),
        beside: &beside,
    };
    on_video::control(&client, ALIAS, asked, &clock)
}

/// The phone of [`phone`], its video [`VIDEO`].
fn filmed_phone(console: u64) -> Managed {
    let managed = phone(console);
    managed.displays.script().cropped = Some((VIDEO, PHONE));
    managed
}

/// The `width` and `height` of `size`.
fn sides(size: &Value) -> (u32, u32) {
    let side = |name: &str| {
        let length = size[name].as_u64().expect("a picture's size");
        u32::try_from(length).expect("a picture's size")
    };
    (side("width"), side("height"))
}

/// The record a stored picture's reference names.
fn stored(managed: &Managed, picture: &Value) -> PersistedEvent {
    assert_eq!(picture["kind"], "stored", "{picture}");
    let reference = picture["ref"].as_str().expect("its reference");
    let sequence = reference
        .split(':')
        .next()
        .and_then(|sequence| sequence.parse::<u64>().ok())
        .expect("the record's place in the ledger");
    let event = managed
        .host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the ledger")
        .into_iter()
        .find(|event| event.sequence() == sequence)
        .expect("the record at its reference");
    assert_eq!(event.event_type(), EventType::ArtifactVerified);
    assert_eq!(json!(event.links().frame_id()), picture["frame_id"]);
    event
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

#[test]
fn s6_l4_the_corners_on_the_video_land_where_its_picture_shows_them_and_the_answer_says_so() {
    let managed = filmed_phone(4_694);
    let host = &managed.host;
    let corners = on_video::Taps::Corners;
    let planned =
        lab_on_video(&managed, 1, (corners, true), &|| {}).expect("where the corners would land");
    assert_eq!(
        (&planned["taps_sent"], &planned["handed_back"]),
        (&json!(0), &json!(true)),
        "{planned:?}"
    );
    assert_eq!(planned["takeover"]["state"], "not_asked");
    assert!(gestures(&managed).is_empty(), "only told");
    let (picture, plan) = (sides(&planned["picture"]), &planned["plan"]);
    assert_eq!(sides(&plan["screen"]), PHONE);

    let tapped = lab_taps_on_video(&managed, 2, corners, &|| {}).expect("the corners are tapped");
    assert_eq!(
        (
            &tapped["taps_sent"],
            &tapped["handed_back"],
            &tapped["presences"]
        ),
        (&json!(5), &json!(true), &json!([])),
        "{tapped:?}"
    );
    assert!(tapped.get("records_unread").is_none(), "{tapped:?}");
    assert_eq!(managed.claims(), (None, vec![]));

    let taps = tapped["taps"].as_array().expect("the taps");
    let mut landed = Vec::new();
    for (tap, spot) in taps.iter().zip(on_video::Spot::ALL) {
        assert_eq!(tap["spot"], json!(spot));
        assert_eq!(tap["state"], "completed", "{tap}");
        let frame = &tap["frame"];
        let (width, height) = sides(frame);
        assert_eq!((width, height), picture);
        assert_eq!(width, 1_280, "the window's picture is a smaller one");
        assert_eq!(frame["orientation"], "landscape");
        // The pixel of the video's own picture, and of the phone, whose screen begins four rows above.
        let (x, y) = spot.on((width, height), 10);
        let in_video = (x * VIDEO.0 / width, y * VIDEO.1 / height);
        let on_phone = (in_video.0, in_video.1 + 4);
        assert_eq!(
            plan["points"][landed.len()],
            json!({
                "spot": spot, "image": {"x": x, "y": y},
                "device": {"x": on_phone.0, "y": on_phone.1},
            }),
            "the plan named the pixel the phone is tapped at"
        );
        landed.push(tap_at(on_phone));
        assert_eq!(tap["image"], json!({"x": x, "y": y}));
        let made_on = &tap["made_on"];
        assert_eq!(
            made_on["on_pictures"],
            json!({"x": in_video.0, "y": in_video.1})
        );
        assert_eq!(
            made_on["press_points"],
            json!([{
                "image_x": x, "image_y": y, "device_x": on_phone.0, "device_y": on_phone.1,
            }])
        );
        for (member, value) in [
            ("frame_seq", &frame["frame_seq"]),
            ("geometry_seq", &frame["geometry_seq"]),
            ("video_width", &json!(VIDEO.0)),
            ("video_height", &json!(VIDEO.1)),
            ("screen_width", &json!(PHONE.0)),
            ("screen_height", &json!(PHONE.1)),
            ("crop_left", &json!(0)),
            ("crop_top", &json!(4)),
            ("video_lag_ms", &json!(0)),
        ] {
            assert_eq!(&made_on[member], value, "{member}: {tap}");
        }
        assert!(made_on["frame_age_ms"].is_u64(), "{tap}");
        // The hold is the whole of it, which no tap had to renew.
        assert!(tap["expires_at_unix_ms"].is_u64(), "{tap}");
        assert_eq!(tap["renewed"], false);
        // Nothing moved on the screen: one picture for all, and none after any of them.
        assert_eq!(tap["before"], taps[0]["before"]);
        assert_eq!(tap["after"]["kind"], "absent", "{tap}");
        assert_eq!(
            tap["after"]["outcome"]["values"]["live_view_picture_absence"],
            "unchanged"
        );
    }
    assert_eq!(landed.len(), 5);
    assert_eq!(gestures(&managed), landed);
    let first = stored(&managed, &taps[0]["before"]);
    assert_eq!(
        json!(first.links().request_id()),
        taps[0]["request_id"],
        "stored once, for the first tap on the frame"
    );
    assert!(first.links().action_id().is_none());

    // The screen changes behind a tap: what came of it is a picture of its own, under its action.
    let changes = || {
        managed.displays.stream().publish(VIDEO, 90);
    };
    let point = on_video::Taps::At {
        x: PICTURE.0,
        y: PICTURE.1,
        picture: Some(picture),
    };
    let tapped = lab_taps_on_video(&managed, 3, point, &changes).expect("one tap");
    let [tap] = tapped["taps"].as_array().expect("the tap").as_slice() else {
        panic!("one tap: {tapped:?}");
    };
    assert_eq!(tap["image"], json!({"x": PICTURE.0, "y": PICTURE.1}));
    let (before, after) = (
        stored(&managed, &tap["before"]),
        stored(&managed, &tap["after"]),
    );
    assert_ne!(tap["before"]["ref"], tap["after"]["ref"]);
    assert!(before.links().action_id().is_none());
    assert_eq!(json!(after.links().action_id()), tap["action_id"]);
    for picture in [&before, &after] {
        assert_eq!(json!(picture.links().request_id()), tap["request_id"]);
    }
    assert_eq!(gestures(&managed).len(), 6);
    assert_eq!(managed.claims(), (None, vec![]));
    assert!(host.fatal_error().expect("health").is_none());
    managed.host.close().expect("close host");
}

#[test]
fn s6_l5_a_tap_on_the_video_that_is_refused_says_why_and_is_the_last() {
    let managed = filmed_phone(4_695);
    let host = &managed.host;
    let refused = |view_id: u64, happens: &dyn Fn()| {
        let taps = gestures(&managed).len();
        let failure = lab_taps_on_video(&managed, view_id, on_video::Taps::Corners, happens)
            .expect_err("the second tap is refused");
        let (code, did) = failed(failure);
        assert_eq!(did["taps_sent"], 2, "{did:?}");
        assert_eq!(did["taps"].as_array().map(Vec::len), Some(2), "{did:?}");
        assert_eq!(did["taps"][0]["state"], "completed");
        assert_eq!(did["taps"][0]["before"]["kind"], "stored");
        assert_eq!(did["handed_back"], true);
        assert!(did.get("records_unread").is_none(), "{did:?}");
        assert_eq!(gestures(&managed).len(), taps + 1, "the first one alone");
        assert_eq!(managed.claims(), (None, vec![]));
        let tap = did["taps"][1].clone();
        assert_eq!(tap["state"], "denied", "{tap}");
        assert_eq!(tap["outcome"]["code"], json!(code));
        // The window had the phone until the row handed it back, as long as before.
        assert!(tap["expires_at_unix_ms"].is_u64(), "{tap}");
        assert_eq!(tap["renewed"], false);
        assert!(tap.get("hold_unread").is_none(), "{tap}");
        assert!(tap.get("after").is_none(), "{tap}");
        (code, tap)
    };
    let lands_on = |screen: Option<InputScreenState>| {
        *managed
            .state
            .input_screen
            .lock()
            .expect("the touch's screen") = screen;
    };

    // Half a turn, which the phone's touch meets just before the finger.
    let (code, tap) = refused(1, &|| {
        lands_on(Some(InputScreenState {
            width: PHONE.0,
            height: PHONE.1,
            rotation: Some(CaptureRotation::R180),
            display_id: Some(0),
            main_display: true,
        }));
    });
    assert_eq!(code, "live_view_control_geometry_changed");
    assert_eq!(
        tap["outcome"]["values"]["live_view_geometry_part"],
        "rotation"
    );
    assert_eq!(tap["window"]["state"], "live");
    assert_eq!(tap["made_on"]["screen_width"], PHONE.0, "{tap}");
    stored(&managed, &tap["before"]);
    lands_on(None);

    // No video any more. The frame it left is named all the same, and the Runtime refuses it.
    let (code, tap) = refused(2, &|| {
        managed.displays.stream().end();
        let shown = || status_of(host, &managed.ids, connection(4_699), 2);
        wait_until_or(
            "the row's window to lose its video",
            || shown().state != LiveViewState::Live,
            || format!("{:?}", shown()),
        );
    });
    assert_eq!(code, "live_view_control_video_unusable");
    assert_eq!(
        tap["outcome"]["values"]["live_view_video_problem"],
        "not_live"
    );
    assert_eq!(tap["window"]["state"], "paused");
    for absent in ["made_on", "before"] {
        assert!(tap.get(absent).is_none(), "{absent}: {tap}");
    }
    assert!(host.fatal_error().expect("health").is_none());
    managed.host.close().expect("close host");
}
