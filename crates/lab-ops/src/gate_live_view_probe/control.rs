// SPDX-License-Identifier: AGPL-3.0-only

// The Lab's probe of a device window's control (since 0.12.205; contracts/lab-two-entries.md §9.3, "A
// probe of a window's control"): the row `live-view control` on the scripted Runtime of this gate and
// its clock. What the Runtime is sent is counted on the wire here; that a real host presses its fake
// device as often is `gate_live_view_s6::lab_control` of the host. No device, no clock read, no sleep.
// - c1: without `x` or `y`, and with a point or a wait out of its range or of the wrong form, the row is
//   refused before the Runtime is reached, as is a window of `live-view probe` with the original edge;
//   both are refused from no install root and from one whose manifest declares too little. A wait is
//   the caller's to ask for: 0 in the table and in the code.
// - c2: a takeover that waits longer than the row: one takeover, one poll of it a second, the window
//   renewed meanwhile, no refresh and no tap, one close; the row fails `lab_live_view_tap_not_sent`.
// - c3: a takeover the Runtime refuses: asked once, its code kept, no poll, no refresh, no tap.
// - c4: a surface that shows another frame than the refresh answered: no tap.
// - c5: the tap's receipt is lost: one tap on the wire, never a second, nothing sent after it, on no
//   other connection either; the answer says `unknown` and names the request.
// - c6: the point on the picture is the pixel whose place on the device is nearest; a picture of the
//   device's own size changes nothing, and a point outside stays outside.
// - c7: a window that shows no live video yet: the device is asked for only once it does, the window
//   renewed meanwhile, and then, with the default wait, once; one not live in time, or ended, leaves
//   the device unasked (`window_not_live`), the answer's `video` what it showed last.
// - c8: a refresh refused for the age of its frame is sent once more under the same takeover and the
//   tap then once: one that failed is `failed`, never sent again, its request named. A second such
//   refusal ends the row with the Runtime's code, no third refresh and no tap.
// The row on the window's live video (`--on-video`, since 0.12.206) has its tests in `on_video`.

/// The row on the window's live video.
mod on_video;

use super::*;
use crate::live_view_probe::control::{
    self as row, Asked as Point, POLL_EVERY_MS, RENEW_EVERY_MS, device_pixel, image_pixel,
};
use actingcommand_contract::{
    FrameId, LiveViewControlAction as Action, LiveViewControlAnswer as Answer,
    LiveViewControlCapabilities, LiveViewGesture, MAX_LIVE_VIEW_TTL_MS, RequestId,
};
use std::path::PathBuf;

/// A point of the device of [`refreshed`]'s frame, and the pixel of its picture, half the size.
const POINT: (u32, u32) = (32, 18);
const PICTURE: (u32, u32) = (16, 9);

/// The row's steps at [`POINT`] on a connection of their own to the Runtime of `state`.
fn tapped(state: &Path, script: &Script, wait_seconds: u64) -> Result<Map<String, Value>, Failure> {
    let client = RuntimeClient::connect(front::config(Front::Actinglab(Initiator::LabCli), state))
        .expect("connect to the scripted Runtime");
    let asked = Point {
        x: POINT.0,
        y: POINT.1,
        wait_seconds,
    };
    row::control(&client, A, asked, script)
}

/// The control instruction `request` carries for [`VIEW`] of [`A`], and the takeover it belongs to.
fn instruction(request: &RuntimeRequest) -> (Action, RequestId) {
    let RuntimeOperation::LiveViewControl {
        instance_alias,
        view_id: VIEW,
        action,
    } = request.operation()
    else {
        panic!("a control of the view: {:?}", request.operation());
    };
    assert_eq!(instance_alias, A);
    (*action, action.control_id().unwrap_or(request.request_id()))
}

fn controlled(request: &RuntimeRequest, answer: Answer) -> ScriptedAnswer {
    ScriptedAnswer::completed(request, RuntimeResult::LiveViewControlled { answer })
}

/// The answer to a takeover or a poll: the device is still somebody else's.
fn waiting(request: &RuntimeRequest) -> ScriptedAnswer {
    let (action, control_id) = instruction(request);
    assert!(
        matches!(action, Action::TakeOver {} | Action::Poll { .. }),
        "{action:?}"
    );
    controlled(
        request,
        Answer::Waiting {
            view_id: VIEW,
            control_id,
            expires_at_unix_ms: 60_000,
        },
    )
}

/// The answer to a takeover: the window holds the device.
fn held(request: &RuntimeRequest) -> ScriptedAnswer {
    let (action, control_id) = instruction(request);
    assert!(matches!(action, Action::TakeOver {}), "{action:?}");
    controlled(
        request,
        Answer::Held {
            view_id: VIEW,
            control_id,
            expires_at_unix_ms: 120_000,
            capabilities: LiveViewControlCapabilities {
                tap: true,
                long_tap: true,
                swipe: true,
                back: false,
            },
        },
    )
}

/// The Runtime's refusal of a takeover with its own `code`.
fn refused_control(
    code: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let (action, _) = instruction(request);
        assert!(matches!(action, Action::TakeOver {}), "{action:?}");
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(Outcome::relayed(code)),
        )
    }
}

/// The answer to a refresh: the frame `answered`, once `writer` has written the frame `shown`, a
/// picture of 32 × 18 of a device twice its size. The row has mapped the surface before it asked for
/// the device, so it reads the frame after the writer is gone too.
fn refreshed(
    mut writer: SurfaceWriter,
    shown: FrameId,
    answered: FrameId,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let (action, control_id) = instruction(request);
        assert!(matches!(action, Action::Refresh { .. }), "{action:?}");
        let meta = FrameMeta {
            source: FrameSource::Work,
            source_seq: None,
            captured_at_unix_ms: 20_000,
            written_at_unix_ms: 20_001,
            device: extent(64, 36),
            image: extent(32, 18),
            scale: ImageScale { num: 2, den: 1 },
            geometry: None,
            session_alias: Some(A.to_owned()),
            run_id: None,
            frame_id: Some(shown),
        };
        let (frame_seq, geometry_seq) = writer
            .write_frame_with_sequences(&meta, &[0; 32 * 18 * 4])
            .expect("the refreshed frame");
        controlled(
            request,
            Answer::Refreshed {
                view_id: VIEW,
                control_id,
                frame_id: answered,
                frame_seq,
                geometry_seq,
                expires_at_unix_ms: 23_000,
            },
        )
    }
}

/// The Runtime's refusal of a refresh for the age of its frame, which leaves the takeover held.
fn stale(request: &RuntimeRequest) -> ScriptedAnswer {
    let (action, _) = instruction(request);
    assert!(matches!(action, Action::Refresh { .. }), "{action:?}");
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
            .with_receipt_values(Outcome::relayed("live_view_control_frame_stale")),
    )
}

/// The Runtime's answer to a tap it took and its device failed.
fn failed_tap(request: &RuntimeRequest) -> ScriptedAnswer {
    let (action, _) = instruction(request);
    assert!(matches!(action, Action::Input { .. }), "{action:?}");
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Failed,
        RuntimeErrorProjection::new(RuntimeErrorCode::BackendOperationFailed, false)
            .with_receipt_values(Outcome::relayed("input_backend_operation_failed")),
    )
}

/// The Runtime's answer to the close of a view that ended by itself.
fn gone(request: &RuntimeRequest) -> ScriptedAnswer {
    assert_eq!(request.operation().kind(), Kind::CloseLiveView);
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
            .with_receipt_values(Outcome::relayed("live_view_unknown")),
    )
}

/// What a window's surface shows until its video is there.
const NO_VIDEO_YET: ViewState = ViewState::Paused {
    pause: PauseWord::BackendNotStreaming,
    until_unix_ms: None,
};

fn frame_id() -> FrameId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_frame_id()
        .expect("frame id")
        .transport()
}

/// The control instructions the connection received, in order.
fn instructions(record: &ScriptedConnectionRecord) -> Vec<Action> {
    record
        .requests
        .iter()
        .filter(|request| request.operation().kind() == Kind::LiveViewControl)
        .map(|request| instruction(request).0)
        .collect()
}

/// How many taps the connection was sent, and how many refreshes.
fn taps_and_refreshes(record: &ScriptedConnectionRecord) -> (usize, usize) {
    let sent = instructions(record);
    let count = |wanted: fn(&Action) -> bool| sent.iter().filter(|action| wanted(action)).count();
    (
        count(|action| matches!(action, Action::Input { .. })),
        count(|action| matches!(action, Action::Refresh { .. })),
    )
}

/// An install root under `base` whose manifest declares `runtime-client` up to `revision`.
fn root_declaring(base: &Path, revision: u64) -> PathBuf {
    let root = base.join(format!("root-{revision}"));
    let runtime = root.join("runtime");
    std::fs::create_dir_all(&runtime).expect("the runtime folder");
    let manifest = json!({
        "interfaces": {
            "schema_version": "actingcommand.component-interfaces.v1",
            "speaks": {"runtime-client": [18, revision]},
        },
    });
    std::fs::write(runtime.join("BUILD-MANIFEST.json"), manifest.to_string())
        .expect("the manifest");
    root
}

/// One refused call of c1: the row, its parameters, the refusal's `argument` and `argument_problem`,
/// and the range it names when it names one.
type Refused = (
    &'static str,
    Value,
    &'static str,
    &'static str,
    Option<(u64, u64)>,
);

#[test]
fn probe_c1_no_point_is_made_up_and_a_runtime_too_old_is_not_asked() {
    let table = operation_table().expect("the operation table");
    let line = |name: &str, params: &Value, root: Option<&Path>, state: &Path| {
        let operation = table.operation(name).expect("a row of the table");
        let place = || Place {
            state_root: Ok(state.to_path_buf()),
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
        assert_ne!(exit.code, 0, "{name} {params:?}");
        exit.line.expect("the row's line")
    };
    let control = table.operation(row::ROW).expect("the row");
    assert_eq!(control.mcp_tool(), "ac_live_view_control");
    assert_eq!(control.module, OperationModule::Debugging);
    assert_eq!(control.entries, [Entry::Lab]);
    assert!(control.writes, "it presses");
    assert!(core_ops::serves(control));
    for point in ["x", "y"] {
        let param = control
            .params
            .iter()
            .find(|param| param.name == point)
            .expect("the point is the caller's");
        // Since 0.12.206 the corners of the live video take its place, so the table leaves it to the
        // code to refuse the row without it: below.
        assert!(!param.required && param.default.is_none(), "{point}");
    }
    let wait = control
        .params
        .iter()
        .find(|param| param.name == "wait_seconds")
        .expect("the wait is the caller's");
    assert_eq!(
        (wait.default.as_deref(), row::DEFAULT_WAIT_SECONDS),
        (Some("0"), 0),
        "nobody waits unasked"
    );

    let temp = state_root();
    let runtime = ScriptedRuntime::start(temp.path(), |_| Vec::new());
    let most = u64::from(row::MAX_COORDINATE);
    let cases: [Refused; 9] = [
        (row::ROW, json!({"instance": A}), "<x>", "required", None),
        (
            row::ROW,
            json!({"instance": A, "x": 1}),
            "<y>",
            "required",
            None,
        ),
        (
            row::ROW,
            json!({"instance": A, "x": -1, "y": 1}),
            "<x>",
            "wrong_type",
            None,
        ),
        (
            row::ROW,
            json!({"instance": A, "x": 1, "y": "centre"}),
            "<y>",
            "wrong_type",
            None,
        ),
        (
            row::ROW,
            json!({"instance": A, "x": 1, "y": most + 1}),
            "<y>",
            "out_of_range",
            Some((0, most)),
        ),
        (
            row::ROW,
            json!({"instance": A, "x": 1, "y": 1, "wait_seconds": 61}),
            "--wait-seconds",
            "out_of_range",
            Some((0, 60)),
        ),
        (
            row::ROW,
            json!({"instance": A, "x": 1, "y": 1, "wait_seconds": "long"}),
            "--wait-seconds",
            "wrong_type",
            None,
        ),
        (
            row::ROW,
            json!({"x": 1, "y": 1}),
            "<instance>",
            "required",
            None,
        ),
        (
            ROW,
            json!({"instance": A, "window": true, "edge": "original"}),
            "--edge",
            "conflicting",
            None,
        ),
    ];
    for (name, params, argument, problem, range) in cases {
        let line = line(name, &params, None, temp.path());
        let outcome = &line["outcome"];
        assert_eq!(outcome["code"], "actingctl_usage_invalid", "{line}");
        assert_eq!(
            (
                &outcome["values"]["argument"],
                &outcome["values"]["argument_problem"]
            ),
            (&json!(argument), &json!(problem)),
            "{params}: {line}"
        );
        if let Some((minimum, maximum)) = range {
            assert_eq!(
                (
                    &outcome["values"]["range_min"],
                    &outcome["values"]["range_max"]
                ),
                (&json!(minimum), &json!(maximum)),
                "{params}: {line}"
            );
        }
    }

    // A Runtime that knows windows but not their control, one that knows neither, and no root.
    let point = json!({"instance": A, "x": 1, "y": 1});
    let window = json!({"instance": A, "window": true});
    let (old, older) = (
        root_declaring(temp.path(), 47),
        root_declaring(temp.path(), 46),
    );
    for (name, params, root, location) in [
        (row::ROW, &point, Some(old.as_path()), "live_view_control"),
        (row::ROW, &point, None, "live_view_control"),
        (ROW, &window, Some(older.as_path()), "live_view_open"),
        (ROW, &window, None, "live_view_open"),
    ] {
        let line = line(name, params, root, temp.path());
        let outcome = &line["outcome"];
        assert_eq!(outcome["code"], "runtime_operation_unsupported", "{line}");
        assert_eq!(outcome["values"]["operation"], location, "{line}");
    }
    assert!(live_view_probe::window_served(Some(&old)).is_ok());
    assert!(row::served(Some(&root_declaring(temp.path(), 48))).is_ok());
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "no connection reached the Runtime"
    );
}

#[test]
fn probe_c2_a_takeover_that_waits_out_the_rows_time_refreshes_and_taps_nothing() {
    let temp = state_root();
    let id = instance_id();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        // The takeover and ten polls, a renewal once ten seconds are over, two polls more.
        let mut connection = ScriptedConnection::new()
            .request(status_with(epoch, id))
            .request(answer_open);
        for _ in 0..=10 {
            connection = connection.request(waiting);
        }
        vec![
            connection
                .request(renewed)
                .request(waiting)
                .request(waiting)
                .request(closed(0, 0)),
        ]
    });

    let failure = tapped(temp.path(), &script, 12).expect_err("the device never came");
    let record = runtime.finish();
    drop(surface);

    let connection = one(&record);
    let sent = instructions(connection);
    assert!(matches!(sent[0], Action::TakeOver {}), "{sent:?}");
    let takeover = connection.requests[4].request_id();
    assert_eq!(sent.len(), 13);
    assert!(
        sent[1..]
            .iter()
            .all(|action| matches!(action, Action::Poll { control_id } if *control_id == takeover)),
        "one takeover, polled: {sent:?}"
    );
    assert_eq!(taps_and_refreshes(connection), (0, 0));
    assert_eq!(
        kinds(connection).last(),
        Some(&Kind::CloseLiveView),
        "the close cancels the wait"
    );
    let pauses = script.pauses.borrow();
    assert!(
        pauses.len() == 12 && pauses.iter().all(|ms| *ms == POLL_EVERY_MS),
        "{pauses:?}"
    );
    assert_eq!(RENEW_EVERY_MS, MAX_LIVE_VIEW_TTL_MS / 3);
    let RuntimeOperation::OpenLiveView { request, .. } = connection.requests[3].operation() else {
        panic!("the open: {:?}", connection.requests[3].operation());
    };
    assert_eq!(
        (request.window_for, request.ttl_ms),
        (Some(id), MAX_LIVE_VIEW_TTL_MS)
    );

    let outcome = envelope(&failure.outcome);
    assert_eq!(outcome["code"], "lab_live_view_tap_not_sent", "{outcome}");
    assert_eq!(
        outcome["values"],
        json!({"live_view_tap_stop": "control_waiting", "alias": A}),
        "{outcome}"
    );
    assert_eq!(
        failure.answer.map(Value::Object),
        Some(json!({
            "instance": A,
            "view_id": VIEW,
            "point": {"x": POINT.0, "y": POINT.1},
            "video": {"state": "live", "waited_ms": 0},
            "takeover": {
                "state": "waiting",
                "control_id": takeover,
                "waited_ms": 12_000,
                "polls": 12,
            },
            "refreshes": 0,
            "taps_sent": 0,
            "handed_back": true,
            "closed": {"frames_delivered": 0, "frames_dropped": 0},
        }))
    );
}

#[test]
fn probe_c3_a_takeover_the_runtime_refuses_is_asked_once_and_keeps_its_code() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(refused_control("live_view_control_busy"))
                .request(closed(0, 0)),
        ]
    });

    let failure = tapped(temp.path(), &script, 60).expect_err("somebody else has the device");
    let record = runtime.finish();
    drop(surface);

    assert_eq!(
        kinds(one(&record)),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::LiveViewControl,
            Kind::CloseLiveView,
        ])
    );
    assert_eq!(envelope(&failure.outcome)["code"], "live_view_control_busy");
    let answer = failure.answer.expect("what the row did");
    assert_eq!(answer["takeover"]["state"], "refused");
    assert_eq!(answer["takeover"]["polls"], 0);
    assert_eq!(answer["taps_sent"], 0);
    assert_eq!(answer["handed_back"], true);
    assert!(script.pauses.borrow().is_empty(), "nothing was waited for");
}

#[test]
fn probe_c4_a_surface_that_shows_another_frame_gets_no_tap() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let refresh = refreshed(surface, frame_id(), frame_id());
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(held)
                .request(renewed)
                .request(refresh)
                .request(closed(1, 0)),
        ]
    });

    let failure = tapped(temp.path(), &script, 0).expect_err("another frame is shown");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(taps_and_refreshes(connection), (0, 1));
    assert_eq!(kinds(connection).last(), Some(&Kind::CloseLiveView));
    let outcome = envelope(&failure.outcome);
    assert_eq!(outcome["code"], "lab_live_view_tap_not_sent", "{outcome}");
    assert_eq!(
        outcome["values"]["live_view_tap_stop"], "frame_not_shown",
        "{outcome}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(answer["takeover"]["state"], "held");
    assert_eq!(answer["taps_sent"], 0);
    assert!(answer.get("press").is_none(), "{answer:?}");
}

#[test]
fn probe_c5_a_tap_whose_receipt_is_lost_is_never_sent_again() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let frame = frame_id();
    let refresh = refreshed(surface, frame, frame);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(held)
                .request(renewed)
                .request(refresh)
                .request(|_| ScriptedAnswer::Close),
        ]
    });

    let failure = tapped(temp.path(), &script, 0).expect_err("the tap's receipt never came");
    let record = runtime.finish();

    // The tap is the last request of the one connection: no second tap, no close after it.
    let connection = one(&record);
    assert_eq!(
        kinds(connection),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::LiveViewControl,
            Kind::RenewLiveView,
            Kind::LiveViewControl,
            Kind::LiveViewControl,
        ])
    );
    assert_eq!(taps_and_refreshes(connection), (1, 1));
    let tap = connection.requests.last().expect("the tap");
    let (action, _) = instruction(tap);
    assert!(
        matches!(
            action,
            Action::Input {
                frame_id,
                frame_seq: 1,
                geometry_seq: 1,
                gesture: LiveViewGesture::Tap { x, y },
                ..
            } if frame_id == frame && (x, y) == PICTURE
        ),
        "{action:?}"
    );

    let code = "runtime_receipt_header_failed";
    assert_eq!(envelope(&failure.outcome)["code"], code);
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        answer["press"],
        json!({
            "state": "unknown",
            "image": {"x": PICTURE.0, "y": PICTURE.1},
            "device": {"x": POINT.0, "y": POINT.1},
            "request_id": tap.request_id(),
        })
    );
    assert_eq!(answer["taps_sent"], 1);
    assert_eq!(answer["handed_back"], false);
    assert_eq!(answer["close_failed"]["code"], code);
}

#[test]
fn probe_c6_the_pixel_sent_is_the_one_nearest_the_point_given() {
    for at in [0, 1, 719, 1_279] {
        assert_eq!(image_pixel(at, 1_280, 1_280), at, "a picture not scaled");
    }
    for (image, device) in [(1_280, 2_400), (576, 1_080), (1_280, 1_920), (853, 1_600)] {
        for at in 0..device {
            let pixel = image_pixel(at, image, device);
            assert!(pixel < image, "{at} of {device} stays on the picture");
            let pressed = device_pixel(pixel, image, device);
            assert!(
                pressed.abs_diff(at) <= 1,
                "{at} of {device} is pressed at {pressed}"
            );
        }
        for at in [device, device + 1, row::MAX_COORDINATE] {
            assert!(
                image_pixel(at, image, device) >= image,
                "{at} of {device} is outside"
            );
        }
    }
}

#[test]
fn probe_c7_the_device_is_not_asked_for_before_the_window_is_live() {
    // Live after eleven seconds, its device somebody else's by then: one takeover, and no poll.
    let temp = state_root();
    let surface = writer(NO_VIDEO_YET);
    let answer_open = window_of(&surface);
    let live = Step::Status(status(ViewState::Live));
    let script = Script::new(Some(surface), vec![(11_000, live)]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(waiting)
                .request(closed(0, 0)),
        ]
    });
    let failure = tapped(temp.path(), &script, row::DEFAULT_WAIT_SECONDS)
        .expect_err("somebody else has the device");
    let record = runtime.finish();
    assert_eq!(
        kinds(one(&record)),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::RenewLiveView,
            Kind::LiveViewControl,
            Kind::CloseLiveView,
        ]),
        "the takeover comes after the renewal of the tenth second"
    );
    let outcome = envelope(&failure.outcome);
    assert_eq!(
        outcome["values"]["live_view_tap_stop"], "control_waiting",
        "{outcome}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        answer["video"],
        json!({"state": "live", "waited_ms": 11_000})
    );
    assert_eq!(
        (&answer["takeover"]["polls"], &answer["taps_sent"]),
        (&json!(0), &json!(0))
    );

    // Never live: the row's time runs out, and nothing was asked of the device.
    let temp = state_root();
    let surface = writer(NO_VIDEO_YET);
    let answer_open = window_of(&surface);
    let script = Script::new(Some(surface), Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(closed(0, 0)),
        ]
    });
    let failure = tapped(temp.path(), &script, 60).expect_err("no video came");
    let record = runtime.finish();
    assert_eq!(
        kinds(one(&record)),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::RenewLiveView,
            Kind::CloseLiveView,
        ])
    );
    let outcome = envelope(&failure.outcome);
    assert_eq!(outcome["code"], "lab_live_view_tap_not_sent", "{outcome}");
    assert_eq!(
        outcome["values"]["live_view_tap_stop"], "window_not_live",
        "{outcome}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        answer["video"],
        json!({
            "state": "paused",
            "pause": "backend_not_streaming",
            "waited_ms": row::LIVE_WITHIN_MS,
        })
    );
    assert_eq!(answer["takeover"]["state"], "not_asked");
    assert_eq!(
        (&answer["taps_sent"], &answer["handed_back"]),
        (&json!(0), &json!(true))
    );

    // Ended before it was live: stopped at once, and the close finds the window gone.
    let temp = state_root();
    let surface = writer(NO_VIDEO_YET);
    let answer_open = window_of(&surface);
    let ends = Step::End(EndWord::StreamFailed);
    let script = Script::new(Some(surface), vec![(100, ends)]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(gone),
        ]
    });
    let failure = tapped(temp.path(), &script, 60).expect_err("the window ended");
    let record = runtime.finish();
    assert_eq!(
        kinds(one(&record)),
        wire(&[Kind::Status, Kind::OpenLiveView, Kind::CloseLiveView])
    );
    let outcome = envelope(&failure.outcome);
    assert_eq!(
        outcome["values"]["live_view_tap_stop"], "window_not_live",
        "{outcome}"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        answer["video"],
        json!({"state": "ended", "end": "stream_failed", "waited_ms": 100})
    );
    assert_eq!(answer["takeover"]["state"], "not_asked");
    assert_eq!(answer["close_failed"]["code"], "live_view_unknown");
}

#[test]
fn probe_c8_a_stale_refresh_is_sent_once_more_and_a_failed_tap_never() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let frame = frame_id();
    let refresh = refreshed(surface, frame, frame);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(held)
                .request(renewed)
                .request(stale)
                .request(renewed)
                .request(refresh)
                .request(failed_tap)
                .request(closed(1, 0)),
        ]
    });
    let failure = tapped(temp.path(), &script, 0).expect_err("the tap failed");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(taps_and_refreshes(connection), (1, 2));
    assert_eq!(kinds(connection).last(), Some(&Kind::CloseLiveView));
    let taken = connection.requests[4].request_id();
    let sent = instructions(connection);
    assert!(
        matches!(
            sent.as_slice(),
            [
                Action::TakeOver {},
                Action::Refresh { control_id: first },
                Action::Refresh { control_id: second },
                Action::Input { frame_id, .. },
            ] if (*first, *second) == (taken, taken) && *frame_id == frame
        ),
        "one takeover, and the tap on the frame of its second refresh: {sent:?}"
    );
    assert_eq!(
        envelope(&failure.outcome)["code"],
        "input_backend_operation_failed"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(answer["refreshes"], 2);
    assert_eq!(answer["press"]["state"], "failed");
    let tap = &connection.requests[connection.requests.len() - 2];
    assert_eq!(answer["press"]["request_id"], json!(tap.request_id()));
    assert_eq!(
        (&answer["taps_sent"], &answer["handed_back"]),
        (&json!(1), &json!(true))
    );

    // Stale again: that is the end of it.
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(held)
                .request(renewed)
                .request(stale)
                .request(renewed)
                .request(stale)
                .request(closed(0, 0)),
        ]
    });
    let failure = tapped(temp.path(), &script, 0).expect_err("no frame was fresh");
    let record = runtime.finish();
    drop(surface);
    assert_eq!(taps_and_refreshes(one(&record)), (0, 2));
    assert_eq!(
        envelope(&failure.outcome)["code"],
        "live_view_control_frame_stale"
    );
    let answer = failure.answer.expect("what the row did");
    assert_eq!(
        (&answer["refreshes"], &answer["taps_sent"]),
        (&json!(2), &json!(0))
    );
    assert!(answer.get("press").is_none(), "{answer:?}");
}
