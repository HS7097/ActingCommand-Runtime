// SPDX-License-Identifier: AGPL-3.0-only

// The row `live-view control` on the window's live video (`--on-video`, since 0.12.206;
// contracts/lab-two-entries.md §9.3, "A probe of a window's control", "On the live video"), on the same
// scripted Runtime and clock, every request written down. What a real host makes of the taps and what
// it records of them is `gate_live_view_s6::lab_control` of the host (s6_l4, s6_l5).
// - v1: the corners: one takeover on the video, then five presses one after another, each on the frame
//   the surface shows then and at its own corner of that picture, the last three of one that was turned
//   meanwhile; the window renewed before the takeover and before each, the pause after each, one close,
//   and the records of each asked for last. No other action, and no presence in a hold that is long.
// - v2: in a long pause presence goes once less than half of the hold is left, by the Runtime's own time,
//   again once less than half of the renewed one is, and not after one that renewed nothing.
// - v3: a tap the Runtime refuses ends the taps: its code is the row's, one poll reads the hold, nothing
//   is sent again and the window is closed. A close that fails then is beside the refusal.
// - v4: a tap whose receipt is lost is the last request: nothing after it, the records neither.
// - v5: a takeover on the video the Runtime refuses is asked once, and not the other way instead.
// - v6: what says how the tap on the video is made is refused without it, as are the point with the
//   corners, a number out of its range, a point off the picture it is said to be on, what only a tap has
//   with a plan, and a Runtime of revision 56, before the Runtime is reached; the defaults are the
//   code's one place.
// - v7: the corners and the centre of a picture on its side and of one standing up, inside by the
//   hundredths given.
// - v8: without the switch the requests are, member for member, what they were.
// - v9: a point without the size of its picture, or with another than the window's, asks nothing of the
//   device, and the failure says the size there is; where the picture turned while the takeover waited,
//   the device is handed back without a press.
// - v10: a plan answers where the corners, or the point, would land, on a video that leaves some of the
//   screen out and on one that does not, and asks nothing of the device. Of a picture that does not say
//   what it shows of the screen it says that.
// - v11: taps that were made, and a close the Runtime refuses: the row fails with its code.
// - v12: taps that were made, and a ledger that cannot be read: the row fails with that code, the device
//   is back, and the answer has the taps.

use super::*;
use crate::live_view_probe::control::video::{self, Settings, Spot, Taps};
use actingcommand_contract::{
    CaptureFrameCrop, CaptureFrameTransform, LiveViewPressPicture, LiveViewPressUnpictured,
    RuntimeReceipt, TerminalEvent,
};
use actingcommand_live_view_surface::FrameGeometry;
use actingcommand_runtime_client::test_support::ScriptedResponder;

/// The window's picture of a device lying on its side, and of one standing up.
const WIDE: (u32, u32) = (60, 40);
const TALL: (u32, u32) = (40, 60);
/// When the window shows its first picture, by the row's clock.
const LIVE_AT: u64 = 50;
/// The end of a hold that lasts longer than any of these rows, in the Runtime's time.
const LATE: u64 = 1_000_000;
const PAUSE_MS: u64 = 1_000;

fn picture((width, height): (u32, u32)) -> Step {
    Step::Frame {
        width,
        height,
        alias: A,
    }
}

/// A window that shows a picture of `size` from [`LIVE_AT`] on, with `more` steps after: the answer to
/// its open, and the row's clock.
fn window(size: (u32, u32), more: Vec<(u64, Step)>) -> (ScriptedResponder, Script) {
    let surface = writer(NO_VIDEO_YET);
    let answer_open: ScriptedResponder = Box::new(window_of(&surface));
    let mut steps = vec![
        (LIVE_AT, picture(size)),
        (LIVE_AT, Step::Status(status(ViewState::Live))),
    ];
    steps.extend(more);
    (answer_open, Script::new(Some(surface), steps))
}

/// The ledger read once, the pause `pause_ms`, and every other setting the row's own.
fn settings(pause_ms: u64) -> Settings {
    Settings {
        pause_ms,
        records_seconds: 0,
        ..Settings::default()
    }
}

/// The row's steps with `taps` on a connection of their own to the Runtime of `state`.
fn on_video(
    state: &Path,
    script: &Script,
    taps: Taps,
    pause_ms: u64,
) -> Result<Map<String, Value>, Failure> {
    let asked = video::Asked {
        taps,
        plan: false,
        wait_seconds: 0,
        settings: settings(pause_ms),
    };
    asked_on_video(state, script, asked)
}

/// The row's steps as `asked`, on such a connection.
fn asked_on_video(
    state: &Path,
    script: &Script,
    asked: video::Asked,
) -> Result<Map<String, Value>, Failure> {
    let client = RuntimeClient::connect(front::config(Front::Actinglab(Initiator::LabCli), state))
        .expect("connect to the scripted Runtime");
    video::control(&client, A, asked, script)
}

/// A plan of `taps`.
fn plan(state: &Path, script: &Script, taps: Taps) -> Result<Map<String, Value>, Failure> {
    let asked = video::Asked {
        taps,
        plan: true,
        wait_seconds: 0,
        settings: settings(PAUSE_MS),
    };
    asked_on_video(state, script, asked)
}

/// A point of a picture of `picture`.
fn point_of(picture: Option<(u32, u32)>) -> Taps {
    Taps::At {
        x: 7,
        y: 9,
        picture,
    }
}

/// The answer to a takeover on the video: the device is still somebody else's.
fn waiting_on_video(request: &RuntimeRequest) -> ScriptedAnswer {
    let (action, control_id) = instruction(request);
    assert!(matches!(action, Action::TakeOverVideo {}), "{action:?}");
    controlled(
        request,
        Answer::Waiting {
            view_id: VIEW,
            control_id,
            expires_at_unix_ms: LATE,
        },
    )
}

/// The answer to a takeover on the video, or to a poll of it: the window holds the device until `until`.
fn held_until(until: u64) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let (action, control_id) = instruction(request);
        assert!(
            matches!(action, Action::TakeOverVideo {} | Action::Poll { .. }),
            "{action:?}"
        );
        controlled(
            request,
            Answer::Held {
                view_id: VIEW,
                control_id,
                expires_at_unix_ms: until,
                capabilities: LiveViewControlCapabilities {
                    tap: true,
                    long_tap: true,
                    swipe: true,
                    back: false,
                },
            },
        )
    }
}

/// The answer to a press that was made, the hold until `until` after it. Its terminal is the input's.
fn pressed(until: u64) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let (action, control_id) = instruction(request);
        assert!(matches!(action, Action::Press { .. }), "{action:?}");
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let terminal = TerminalEvent {
            sequence: 40,
            event_id: *ids.mint_event_id().expect("event id").transport(),
        };
        let answer = Answer::Pressed {
            view_id: VIEW,
            control_id,
            action_id: *ids.mint_action_id().expect("action id").transport(),
            expires_at_unix_ms: until,
            picture: LiveViewPressPicture::None {
                reason: LiveViewPressUnpictured::Busy,
            },
        };
        let receipt = RuntimeReceipt::success(
            request,
            RuntimeReceiptState::Completed,
            Some(terminal),
            RuntimeResult::LiveViewControlled { answer },
        )
        .expect("the receipt of a press");
        ScriptedAnswer::Receipt(Box::new(receipt))
    }
}

/// The answer to a presence: whether it `renewed` the hold, and its end.
fn present(
    renewed: bool,
    until: u64,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let (action, control_id) = instruction(request);
        assert!(matches!(action, Action::Presence { .. }), "{action:?}");
        controlled(
            request,
            Answer::Present {
                view_id: VIEW,
                control_id,
                expires_at_unix_ms: until,
                renewed,
            },
        )
    }
}

/// The Runtime's refusal of an instruction with its own `code`.
fn denied(code: &'static str) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert_eq!(request.operation().kind(), Kind::LiveViewControl);
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(Outcome::relayed(code)),
        )
    }
}

/// What the row sends up to the takeover's answer, then `then`.
fn sent(then: &[Kind]) -> Vec<Kind> {
    let mut all = wire(&[
        Kind::Status,
        Kind::OpenLiveView,
        Kind::RenewLiveView,
        Kind::LiveViewControl,
    ]);
    all.extend_from_slice(then);
    all
}

/// The id of the takeover, the sixth request of a connection of [`sent`].
fn takeover(connection: &ScriptedConnectionRecord) -> RequestId {
    connection.requests[5].request_id()
}

/// A press under `control_id` on the frame `frame_seq` of the geometry `geometry_seq`.
fn press(
    control_id: RequestId,
    (frame_seq, geometry_seq): (u64, u64),
    (x, y): (u32, u32),
) -> Action {
    Action::Press {
        control_id,
        frame_seq,
        geometry_seq,
        gesture: LiveViewGesture::Tap { x, y },
    }
}

#[test]
fn probe_v1_the_corners_are_pressed_one_after_another_on_the_frame_shown_then() {
    let temp = state_root();
    // Turned between the second tap and the third.
    let turned = LIVE_AT + PAUSE_MS + PAUSE_MS / 2;
    let (answer_open, script) = window(WIDE, vec![(turned, picture(TALL))]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        let mut connection = ScriptedConnection::new()
            .request(status_of(epoch))
            .request(answer_open)
            .request(renewed)
            .request(held_until(LATE));
        for _ in Spot::ALL {
            connection = connection.request(renewed).request(pressed(LATE));
        }
        vec![connection.request(closed(2, 0)).ledger(Vec::new())]
    });

    let answer = on_video(temp.path(), &script, Taps::Corners, PAUSE_MS).expect("five taps");
    let record = runtime.finish();

    let connection = one(&record);
    let mut then = [Kind::RenewLiveView, Kind::LiveViewControl].repeat(5);
    then.push(Kind::CloseLiveView);
    then.extend([Kind::QueryEvents; 5]);
    assert_eq!(kinds(connection), sent(&then));
    let id = takeover(connection);
    assert_eq!(
        instructions(connection),
        [
            Action::TakeOverVideo {},
            press(id, (1, 1), (6, 4)),
            press(id, (1, 1), (53, 4)),
            press(id, (2, 2), (35, 53)),
            press(id, (2, 2), (4, 53)),
            press(id, (2, 2), (20, 30)),
        ]
    );
    assert_eq!(
        script.now.get(),
        LIVE_AT + 5 * PAUSE_MS,
        "a pause after each, the last one too"
    );

    assert_eq!(
        (
            &answer["on_video"],
            &answer["inset_percent"],
            &answer["taps_sent"],
            &answer["handed_back"],
            &answer["presences"],
            &answer["held_until_unix_ms"],
        ),
        (
            &json!(true),
            &json!(10),
            &json!(5),
            &json!(true),
            &json!([]),
            &json!(LATE),
        )
    );
    assert!(answer.get("point").is_none(), "{answer:?}");
    let spots = answer["taps"]
        .as_array()
        .expect("the taps")
        .iter()
        .map(|tap| tap["spot"].clone())
        .collect::<Vec<_>>();
    assert_eq!(
        json!(spots),
        json!([
            "top_left",
            "top_right",
            "bottom_right",
            "bottom_left",
            "center"
        ])
    );
    // One whole: its request, and the hold and the ledger, which said nothing of it here.
    let tap = &answer["taps"][2];
    assert!(tap["action_id"].is_string(), "{tap}");
    assert_eq!(
        *tap,
        json!({
            "spot": "bottom_right",
            "window": {"state": "live"},
            "frame": {
                "frame_seq": 2, "geometry_seq": 2, "width": TALL.0, "height": TALL.1,
                "orientation": "portrait",
            },
            "image": {"x": 35, "y": 53},
            "state": "completed",
            "answered_ms": 0,
            "request_id": connection.requests[11].request_id(),
            "action_id": tap["action_id"],
            "terminal_sequence": 40,
            "expires_at_unix_ms": LATE,
            "renewed": false,
            "after": {"kind": "not_recorded"},
        })
    );
    assert_eq!(answer["taps"][0]["frame"]["orientation"], "landscape");
}

#[test]
fn probe_v2_presence_goes_with_less_than_half_of_the_hold_left_and_not_once_it_renews_no_more() {
    /// How long the Runtime gives the device, and the end of that, first and renewed.
    const HOLD_MS: u64 = 60_000;
    const FIRST_END: u64 = FIRST_HEARTBEAT + HOLD_MS;
    // The surface's time moves each second. More than half is gone 31 seconds after the takeover, when it
    // shows 32 000, and again 31 seconds later.
    const SECOND_END: u64 = FIRST_HEARTBEAT + 31_000 + HOLD_MS;

    let temp = state_root();
    let beats = (1..=100_u64)
        .map(|second| {
            let ms = second * 1_000;
            (LIVE_AT + ms, Step::Heartbeat(FIRST_HEARTBEAT + ms))
        })
        .collect();
    let (answer_open, script) = window(WIDE, beats);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        // The window is renewed each ten seconds of the pause of a hundred, the last ten apart.
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(held_until(FIRST_END))
                .request(renewed)
                .request(pressed(FIRST_END))
                .request(renewed)
                .request(renewed)
                .request(renewed)
                .request(present(true, SECOND_END))
                .request(renewed)
                .request(renewed)
                .request(renewed)
                .request(present(false, SECOND_END))
                .request(renewed)
                .request(renewed)
                .request(renewed)
                .request(closed(1, 0))
                .ledger(Vec::new()),
        ]
    });

    let at = point_of(Some(WIDE));
    let answer = on_video(temp.path(), &script, at, 100_000).expect("one tap");
    let record = runtime.finish();

    let connection = one(&record);
    let id = takeover(connection);
    assert_eq!(
        instructions(connection),
        [
            Action::TakeOverVideo {},
            press(id, (1, 1), (7, 9)),
            Action::Presence { control_id: id },
            Action::Presence { control_id: id },
        ],
        "the point as it was given, and presence twice"
    );
    assert_eq!(
        answer["presences"],
        json!([
            {"renewed": true, "expires_at_unix_ms": SECOND_END},
            {"renewed": false, "expires_at_unix_ms": SECOND_END},
        ])
    );
    assert_eq!(answer["point"], json!({"x": 7, "y": 9}));
    assert!(answer.get("inset_percent").is_none(), "{answer:?}");
    assert!(answer["taps"][0].get("spot").is_none(), "{answer:?}");
}

#[test]
fn probe_v3_a_refused_tap_ends_the_taps_keeps_its_code_and_the_window_is_closed() {
    for close_fails in [false, true] {
        let temp = state_root();
        let (answer_open, script) = window(WIDE, Vec::new());
        let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
            let connection = ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(held_until(LATE))
                .request(renewed)
                .request(pressed(2 * LATE))
                .request(renewed)
                .request(denied("live_view_control_busy"))
                .request(held_until(2 * LATE));
            let connection = if close_fails {
                connection.request(gone)
            } else {
                connection.request(closed(1, 0))
            };
            vec![connection.ledger(Vec::new())]
        });

        let failure = on_video(temp.path(), &script, Taps::Corners, PAUSE_MS)
            .expect_err("the second tap is refused");
        let record = runtime.finish();

        let connection = one(&record);
        assert_eq!(
            kinds(connection),
            sent(&[
                Kind::RenewLiveView,
                Kind::LiveViewControl,
                Kind::RenewLiveView,
                Kind::LiveViewControl,
                Kind::LiveViewControl,
                Kind::CloseLiveView,
                Kind::QueryEvents,
                Kind::QueryEvents,
            ])
        );
        let id = takeover(connection);
        assert_eq!(
            instructions(connection),
            [
                Action::TakeOverVideo {},
                press(id, (1, 1), (6, 4)),
                press(id, (1, 1), (53, 4)),
                Action::Poll { control_id: id },
            ],
            "the spots left are not tapped, and nothing is sent again"
        );

        let outcome = envelope(&failure.outcome);
        assert_eq!(outcome["code"], "live_view_control_busy", "{outcome}");
        let answer = failure.answer.expect("what the row did");
        assert_eq!(answer["taps_sent"], 2);
        let [made, refused] = answer["taps"].as_array().expect("the taps").as_slice() else {
            panic!("two taps: {answer:?}");
        };
        assert_eq!(
            (&made["state"], &made["renewed"]),
            (&json!("completed"), &json!(true))
        );
        assert_eq!(
            (
                &refused["state"],
                &refused["outcome"]["code"],
                &refused["renewed"],
                &refused["expires_at_unix_ms"],
                &refused["request_id"],
            ),
            (
                &json!("denied"),
                &json!("live_view_control_busy"),
                &json!(false),
                &json!(2 * LATE),
                &json!(connection.requests[9].request_id()),
            )
        );
        for absent in ["action_id", "made_on", "before", "after", "hold_unread"] {
            assert!(refused.get(absent).is_none(), "{absent}: {refused}");
        }
        assert_eq!(answer["handed_back"], !close_fails);
        let text = failure.text.expect("the developer's line");
        if close_fails {
            assert_eq!(outcome["causes"][0]["relation"], "cleanup", "{outcome}");
            assert_eq!(outcome["causes"][0]["code"], "live_view_unknown");
            assert_eq!(answer["close_failed"]["code"], "live_view_unknown");
            assert!(text.contains("HAND-BACK WAS NOT CONFIRMED"), "{text}");
        } else {
            assert!(outcome.get("causes").is_none(), "{outcome}");
            assert!(answer.get("close_failed").is_none(), "{answer:?}");
        }
    }
}

#[test]
fn probe_v4_after_a_tap_whose_receipt_is_lost_nothing_is_sent() {
    let temp = state_root();
    let (answer_open, script) = window(WIDE, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(held_until(LATE))
                .request(renewed)
                .request(pressed(LATE))
                .request(renewed)
                .request(|_| ScriptedAnswer::Close),
        ]
    });

    let failure = on_video(temp.path(), &script, Taps::Corners, PAUSE_MS)
        .expect_err("the second tap's receipt never came");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(
        kinds(connection),
        sent(&[
            Kind::RenewLiveView,
            Kind::LiveViewControl,
            Kind::RenewLiveView,
            Kind::LiveViewControl,
        ]),
        "no tap, no poll, no close and no read after it"
    );
    let code = "runtime_receipt_header_failed";
    assert_eq!(envelope(&failure.outcome)["code"], code);
    let answer = failure.answer.expect("what the row did");
    let lost = connection.requests.last().expect("the tap").request_id();
    assert_eq!(
        (
            &answer["taps_sent"],
            &answer["taps"][1]["state"],
            &answer["taps"][1]["request_id"],
            &answer["handed_back"],
        ),
        (&json!(2), &json!("unknown"), &json!(lost), &json!(false))
    );
    assert_eq!(answer["close_failed"]["code"], code);
    assert_eq!(answer["records_unread"]["code"], code);
}

#[test]
fn probe_v5_a_takeover_on_the_video_that_is_refused_is_not_asked_the_other_way() {
    let temp = state_root();
    let (answer_open, script) = window(WIDE, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(denied("live_view_control_other_display"))
                .request(closed(1, 0)),
        ]
    });

    let failure = on_video(temp.path(), &script, Taps::Corners, PAUSE_MS)
        .expect_err("the application is on another display");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(kinds(connection), sent(&[Kind::CloseLiveView]));
    assert_eq!(instructions(connection), [Action::TakeOverVideo {}]);
    assert_eq!(
        envelope(&failure.outcome)["code"],
        "live_view_control_other_display"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(answer["takeover"]["state"], "refused");
    assert_eq!(
        (
            &answer["taps"],
            &answer["taps_sent"],
            &answer["handed_back"]
        ),
        (&json!([]), &json!(0), &json!(true))
    );
}

#[test]
fn probe_v6_what_is_only_the_videos_is_refused_without_it_and_out_of_its_range() {
    let table = operation_table().expect("the operation table");
    let operation = table.operation(row::ROW).expect("the row");
    let temp = state_root();
    let runtime = ScriptedRuntime::start(temp.path(), |_| Vec::new());
    let line = |params: &Value, root: Option<&Path>| {
        let place = || Place {
            state_root: Ok(temp.path().to_path_buf()),
            root: root.map(Path::to_path_buf),
        };
        let caller = Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            budget: None,
            cursor: CursorBinding::fresh(),
        };
        let params = params.as_object().expect("the parameters are an object");
        let exit = core_ops::answer(operation, params, &caller);
        assert_ne!(exit.code, 0, "{params:?}");
        exit.line.expect("the row's line")
    };
    // What each is given beside the instance, the refusal's argument and problem, and its range.
    let conflicting = "conflicting";
    let cases = [
        (json!({"corners": true}), "--corners", conflicting, None),
        (
            json!({"x": 1, "y": 1, "picture": "60x40"}),
            "--picture",
            conflicting,
            None,
        ),
        (
            json!({"x": 1, "y": 1, "plan": true}),
            "--plan",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "corners": true, "picture": "60x40"}),
            "--picture",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "x": 1, "y": 1, "picture": "60"}),
            "--picture",
            "not_recognised",
            None,
        ),
        (
            json!({"on_video": true, "x": 1, "y": 1, "picture": "60x0"}),
            "--picture",
            "not_recognised",
            None,
        ),
        (
            json!({"on_video": true, "x": 1, "y": 1, "picture": "60x+40"}),
            "--picture",
            "not_recognised",
            None,
        ),
        (
            json!({"on_video": true, "x": 1, "y": 1, "picture": 60}),
            "--picture",
            "wrong_type",
            None,
        ),
        (
            json!({"on_video": true, "x": 60, "y": 1, "picture": "60x40"}),
            "<x>",
            "out_of_range",
            Some((0, 59)),
        ),
        (
            json!({"on_video": true, "x": 1, "y": 40, "picture": "60x40"}),
            "<y>",
            "out_of_range",
            Some((0, 39)),
        ),
        (
            json!({"on_video": true, "corners": true, "plan": true, "wait_seconds": 5}),
            "--wait-seconds",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "corners": true, "plan": true, "pause_ms": 5}),
            "--pause-ms",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "corners": true, "plan": true, "records_seconds": 5}),
            "--records-seconds",
            conflicting,
            None,
        ),
        (
            json!({"x": 1, "y": 1, "pause_ms": 5}),
            "--pause-ms",
            conflicting,
            None,
        ),
        (
            json!({"x": 1, "y": 1, "live_seconds": 5}),
            "--live-seconds",
            conflicting,
            None,
        ),
        (
            json!({"x": 1, "y": 1, "records_seconds": 5}),
            "--records-seconds",
            conflicting,
            None,
        ),
        (
            json!({"x": 1, "y": 1, "inset_percent": 5}),
            "--inset-percent",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "x": 1, "y": 1, "inset_percent": 5}),
            "--inset-percent",
            conflicting,
            None,
        ),
        (
            json!({"on_video": true, "corners": true, "y": 1}),
            "<y>",
            conflicting,
            None,
        ),
        (json!({"on_video": true}), "<x>", "required", None),
        (
            json!({"on_video": true, "corners": true, "inset_percent": 50}),
            "--inset-percent",
            "out_of_range",
            Some((0, 49)),
        ),
        (
            json!({"on_video": true, "corners": true, "pause_ms": 60_001}),
            "--pause-ms",
            "out_of_range",
            Some((0, 60_000)),
        ),
        (
            json!({"on_video": true, "corners": true, "live_seconds": 0}),
            "--live-seconds",
            "out_of_range",
            Some((1, 120)),
        ),
        (
            json!({"on_video": true, "corners": true, "records_seconds": 61}),
            "--records-seconds",
            "out_of_range",
            Some((0, 60)),
        ),
    ];
    for (mut params, argument, problem, range) in cases {
        params["instance"] = json!(A);
        let line = line(&params, None);
        let outcome = &line["outcome"];
        assert_eq!(outcome["code"], "actingctl_usage_invalid", "{line}");
        let values = &outcome["values"];
        assert_eq!(
            (&values["argument"], &values["argument_problem"]),
            (&json!(argument), &json!(problem)),
            "{params}: {line}"
        );
        if let Some((minimum, maximum)) = range {
            assert_eq!(
                (&values["range_min"], &values["range_max"]),
                (&json!(minimum), &json!(maximum)),
                "{params}: {line}"
            );
        }
    }

    // A Runtime that gives a window control, and not on its video, and no root.
    let before = root_declaring(temp.path(), 56);
    assert!(row::served(Some(&before)).is_ok());
    for root in [Some(before.as_path()), None] {
        let corners = json!({"instance": A, "on_video": true, "corners": true});
        let line = line(&corners, root);
        let outcome = &line["outcome"];
        assert_eq!(outcome["code"], "runtime_operation_unsupported", "{line}");
        assert_eq!(outcome["values"]["operation"], "live_view_control");
    }
    assert!(video::served(Some(&root_declaring(temp.path(), 57))).is_ok());
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "no connection reached the Runtime"
    );

    // What the table tells of the values when none is given.
    for (name, default) in [
        ("live_seconds", Settings::default().live_seconds),
        ("pause_ms", Settings::default().pause_ms),
        ("inset_percent", Settings::default().inset_percent),
        ("records_seconds", Settings::default().records_seconds),
    ] {
        let told = format!("absent: {default}");
        let note = operation
            .params
            .iter()
            .find(|param| param.name == name)
            .and_then(|param| param.note.as_deref())
            .expect("its note");
        assert!(note.contains(&told), "{name}: {note}");
    }
}

#[test]
fn probe_v7_the_corners_lie_inside_the_picture_whichever_way_it_lies() {
    let on = |size, percent| Spot::ALL.map(|spot| spot.on(size, percent));
    assert_eq!(
        on((1_280, 720), 10),
        [(128, 72), (1_151, 72), (1_151, 647), (128, 647), (640, 360)]
    );
    assert_eq!(
        on((576, 1_280), 10),
        [(57, 128), (518, 128), (518, 1_151), (57, 1_151), (288, 640)]
    );
    // At the very edge, as far inside as it goes, and of a picture of one pixel.
    assert_eq!(
        on((1_280, 720), 0),
        [(0, 0), (1_279, 0), (1_279, 719), (0, 719), (640, 360)]
    );
    let [left, right, ..] = on((1_280, 720), video::MAX_INSET_PERCENT);
    assert!(left.0 < 640 && right.0 > 640, "{left:?} {right:?}");
    assert_eq!(on((1, 1), 49), [(0, 0); 5]);
}

#[test]
fn probe_v8_without_the_switch_the_requests_are_what_they_were() {
    let temp = state_root();
    let id = instance_id();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let frame = frame_id();
    let refresh = refreshed(surface, frame, frame);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_with(epoch, id))
                .request(answer_open)
                .request(held)
                .request(renewed)
                .request(refresh)
                .request(failed_tap)
                .request(closed(1, 0)),
        ]
    });
    tapped(temp.path(), &script, 0).expect_err("the tap failed");
    let record = runtime.finish();

    let connection = one(&record);
    let operations = connection.requests[HANDSHAKE.len()..]
        .iter()
        .map(|request| serde_json::to_value(request.operation()).expect("a request's operation"))
        .collect::<Vec<_>>();
    let control_id = connection.requests[4].request_id();
    let control = |action: Value| {
        json!({
            "operation": "live_view_control", "instance_alias": A, "view_id": VIEW,
            "action": action,
        })
    };
    let input = json!({
        "kind": "input", "control_id": control_id, "frame_id": frame, "frame_seq": 1,
        "geometry_seq": 1, "gesture": {"kind": "tap", "x": PICTURE.0, "y": PICTURE.1},
    });
    assert_eq!(operations[0]["operation"], "status");
    assert_eq!(
        operations[1..],
        [
            json!({
                "operation": "open_live_view", "instance_alias": A,
                "request": {
                    "edge": {"kind": "scaled", "max_edge": 1_280}, "max_fps": 60,
                    "ttl_ms": 30_000, "window_for": id,
                },
            }),
            control(json!({"kind": "take_over"})),
            json!({"operation": "renew_live_view", "view_id": VIEW}),
            control(json!({"kind": "refresh", "control_id": control_id})),
            control(input),
            json!({"operation": "close_live_view", "view_id": VIEW}),
        ]
    );
}

/// A point that was not sent, and why: `stop`, and the window's picture of `width` × `height`, in the
/// outcome's values, in the line for people and in the answer; the window closed.
fn not_of_the_picture(
    failure: Failure,
    stop: &str,
    (width, height): (u32, u32),
) -> Map<String, Value> {
    let outcome = envelope(&failure.outcome);
    assert_eq!(outcome["code"], "lab_live_view_tap_not_sent", "{outcome}");
    assert_eq!(
        outcome["values"],
        json!({
            "live_view_tap_stop": stop, "alias": A, "image_width": width, "image_height": height,
        }),
        "{outcome}"
    );
    let text = failure.text.expect("the developer's line");
    assert!(text.contains(&format!("{width}x{height}")), "{text}");
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        (
            &answer["taps"],
            &answer["taps_sent"],
            &answer["handed_back"]
        ),
        (&json!([]), &json!(0), &json!(true))
    );
    answer
}

#[test]
fn probe_v9_a_point_of_another_picture_than_the_windows_is_not_sent() {
    for (given, stop) in [(None, "picture_not_given"), (Some(TALL), "picture_differs")] {
        for planned in [false, true] {
            let temp = state_root();
            let (answer_open, script) = window(WIDE, Vec::new());
            let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
                vec![
                    ScriptedConnection::new()
                        .request(status_of(epoch))
                        .request(answer_open)
                        .request(closed(1, 0)),
                ]
            });
            let row = if planned {
                plan(temp.path(), &script, point_of(given))
            } else {
                on_video(temp.path(), &script, point_of(given), PAUSE_MS)
            };
            let failure = row.expect_err("the point is not of this picture");
            let record = runtime.finish();

            assert_eq!(
                kinds(one(&record)),
                wire(&[Kind::Status, Kind::OpenLiveView, Kind::CloseLiveView]),
                "nothing was asked of the device"
            );
            let answer = not_of_the_picture(failure, stop, WIDE);
            assert_eq!(
                answer["picture"],
                json!({"width": WIDE.0, "height": WIDE.1})
            );
            assert_eq!(answer["takeover"]["state"], "not_asked");
            assert!(answer.get("plan").is_none(), "{answer:?}");
        }
    }

    // The picture was the one given when the device was asked for, and turned while that waited.
    let temp = state_root();
    let turned = LIVE_AT + POLL_EVERY_MS;
    let (answer_open, script) = window(WIDE, vec![(turned, picture(TALL))]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(waiting_on_video)
                .request(held_until(LATE))
                .request(renewed)
                .request(closed(2, 0)),
        ]
    });
    let asked = video::Asked {
        taps: point_of(Some(WIDE)),
        plan: false,
        wait_seconds: 5,
        settings: settings(PAUSE_MS),
    };
    let failure = asked_on_video(temp.path(), &script, asked).expect_err("the picture was turned");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(
        kinds(connection),
        sent(&[
            Kind::LiveViewControl,
            Kind::RenewLiveView,
            Kind::CloseLiveView,
        ])
    );
    let id = takeover(connection);
    assert_eq!(
        instructions(connection),
        [Action::TakeOverVideo {}, Action::Poll { control_id: id }],
        "held, and not pressed"
    );
    let answer = not_of_the_picture(failure, "picture_differs", TALL);
    assert_eq!(answer["takeover"]["state"], "held");
}

/// A live window's surface with one picture of [`WIDE`], sampled from a video of twice its size that
/// lies on the device's screen as `geometry` says.
fn filmed(geometry: Option<FrameGeometry>) -> SurfaceWriter {
    let mut surface = writer(ViewState::Live);
    let meta = FrameMeta {
        source: FrameSource::Stream,
        source_seq: Some(1),
        captured_at_unix_ms: 20_000,
        written_at_unix_ms: 20_001,
        device: extent(WIDE.0 * 2, WIDE.1 * 2),
        image: extent(WIDE.0, WIDE.1),
        scale: ImageScale { num: 2, den: 1 },
        geometry,
        session_alias: None,
        run_id: None,
        frame_id: None,
    };
    let pixels = vec![0_u8; (WIDE.0 * WIDE.1 * 4) as usize];
    assert_eq!(surface.write_frame(&meta, &pixels), Ok(1));
    surface
}

#[test]
fn probe_v10_a_plan_says_where_the_taps_would_land_and_asks_nothing_of_the_device() {
    // The video leaves three columns of the screen out on its left and four rows above it.
    let cropped = FrameGeometry {
        logical_display: extent(130, 88),
        rotation: None,
        transform: Some(CaptureFrameTransform::Crop(CaptureFrameCrop {
            x: 3,
            y: 4,
            width: 120,
            height: 80,
        })),
        safe_insets: None,
    };
    let whole = FrameGeometry {
        logical_display: extent(120, 80),
        transform: Some(CaptureFrameTransform::Identity),
        ..cropped
    };
    // The whole of a screen it is not as large as.
    let untrue = FrameGeometry {
        logical_display: extent(130, 88),
        ..whole
    };
    let planned = |geometry: Option<FrameGeometry>, taps: Taps| {
        let temp = state_root();
        let surface = filmed(geometry);
        let answer_open = window_of(&surface);
        let script = Script::new(Some(surface), Vec::new());
        let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
            vec![
                ScriptedConnection::new()
                    .request(status_of(epoch))
                    .request(answer_open)
                    .request(closed(1, 0)),
            ]
        });
        let row = plan(temp.path(), &script, taps);
        let record = runtime.finish();
        assert_eq!(
            kinds(one(&record)),
            wire(&[Kind::Status, Kind::OpenLiveView, Kind::CloseLiveView]),
            "the window opened and closed, and nothing else"
        );
        row
    };

    let corners = json!({
        "screen": {"width": 130, "height": 88},
        "points": [
            {"spot": "top_left", "image": {"x": 6, "y": 4}, "device": {"x": 15, "y": 12}},
            {"spot": "top_right", "image": {"x": 53, "y": 4}, "device": {"x": 109, "y": 12}},
            {"spot": "bottom_right", "image": {"x": 53, "y": 35}, "device": {"x": 109, "y": 74}},
            {"spot": "bottom_left", "image": {"x": 6, "y": 35}, "device": {"x": 15, "y": 74}},
            {"spot": "center", "image": {"x": 30, "y": 20}, "device": {"x": 63, "y": 44}},
        ],
    });
    let point = json!({
        "screen": {"width": 120, "height": 80},
        "points": [{"image": {"x": 7, "y": 9}, "device": {"x": 14, "y": 18}}],
    });
    for (geometry, taps, told) in [
        (cropped, Taps::Corners, corners),
        (whole, point_of(Some(WIDE)), point),
    ] {
        let answer = planned(Some(geometry), taps).expect("a plan");
        assert_eq!(answer["plan"], told);
        assert_eq!(
            answer["picture"],
            json!({"width": WIDE.0, "height": WIDE.1})
        );
        assert_eq!(
            (
                &answer["takeover"]["state"],
                &answer["taps"],
                &answer["taps_sent"],
                &answer["handed_back"],
            ),
            (&json!("not_asked"), &json!([]), &json!(0), &json!(true))
        );
    }

    for geometry in [None, Some(untrue)] {
        let failure = planned(geometry, Taps::Corners).expect_err("it lies nowhere known");
        let outcome = envelope(&failure.outcome);
        assert_eq!(outcome["code"], "lab_live_view_tap_not_sent", "{outcome}");
        assert_eq!(
            outcome["values"],
            json!({"live_view_tap_stop": "picture_not_placed", "alias": A})
        );
        let answer = failure.answer.expect("what the row did");
        assert!(answer.get("plan").is_none(), "{answer:?}");
        assert_eq!(answer["handed_back"], true);
    }
}

#[test]
fn probe_v11_taps_that_were_made_and_a_hand_back_not_confirmed_fail_the_row() {
    let temp = state_root();
    let (answer_open, script) = window(WIDE, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(held_until(LATE))
                .request(renewed)
                .request(pressed(LATE))
                .request(gone)
                .ledger(Vec::new()),
        ]
    });

    let failure = on_video(temp.path(), &script, point_of(Some(WIDE)), PAUSE_MS)
        .expect_err("the close is refused");
    let record = runtime.finish();

    assert_eq!(
        kinds(one(&record)),
        sent(&[
            Kind::RenewLiveView,
            Kind::LiveViewControl,
            Kind::CloseLiveView,
            Kind::QueryEvents,
        ]),
        "closed once, and the tap's records are read all the same"
    );
    let outcome = envelope(&failure.outcome);
    assert_eq!(outcome["code"], "live_view_unknown", "{outcome}");
    assert!(outcome.get("causes").is_none(), "{outcome}");
    let text = failure.text.expect("the developer's line");
    assert!(
        text.contains("the taps were made") && text.contains("HAND-BACK WAS NOT CONFIRMED"),
        "{text}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        (
            &answer["taps_sent"],
            &answer["taps"][0]["state"],
            &answer["handed_back"],
            &answer["close_failed"]["code"],
        ),
        (
            &json!(1),
            &json!("completed"),
            &json!(false),
            &json!("live_view_unknown"),
        )
    );
    assert!(answer.get("records_unread").is_none(), "{answer:?}");
}

#[test]
fn probe_v12_taps_that_were_made_and_records_that_cannot_be_read_fail_the_row() {
    const UNREAD: &str = "ledger_read_budget_exceeded";
    let temp = state_root();
    let (answer_open, script) = window(WIDE, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        let mut connection = ScriptedConnection::new()
            .request(status_of(epoch))
            .request(answer_open)
            .request(renewed)
            .request(held_until(LATE));
        for _ in Spot::ALL {
            connection = connection.request(renewed).request(pressed(LATE));
        }
        vec![connection.request(closed(1, 0)).request(|request| {
            assert_eq!(request.operation().kind(), Kind::QueryEvents);
            ScriptedAnswer::failed(
                request,
                RuntimeReceiptState::Denied,
                RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                    .with_receipt_values(Outcome::relayed(UNREAD)),
            )
        })]
    });

    let failure = on_video(temp.path(), &script, Taps::Corners, PAUSE_MS)
        .expect_err("the records cannot be read");
    let record = runtime.finish();

    let mut then = [Kind::RenewLiveView, Kind::LiveViewControl].repeat(5);
    then.extend([Kind::CloseLiveView, Kind::QueryEvents]);
    assert_eq!(
        kinds(one(&record)),
        sent(&then),
        "no tap again, and no other read after the one that failed"
    );
    assert_eq!(envelope(&failure.outcome)["code"], UNREAD);
    let text = failure.text.expect("the developer's line");
    assert!(
        text.contains("the taps were made and the device is back"),
        "{text}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        (
            &answer["taps_sent"],
            &answer["handed_back"],
            &answer["records_unread"]["code"],
        ),
        (&json!(5), &json!(true), &json!(UNREAD))
    );
    let taps = answer["taps"].as_array().expect("the taps");
    assert_eq!(taps.len(), 5);
    for tap in taps {
        assert_eq!(tap["state"], "completed", "{tap}");
        assert!(tap["request_id"].is_string(), "{tap}");
        for absent in ["made_on", "before", "after"] {
            assert!(tap.get(absent).is_none(), "{absent}: {tap}");
        }
    }
}
