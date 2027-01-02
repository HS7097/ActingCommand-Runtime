// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S0 (since 0.12.181; `runtime-client` 34; the coordinator's rulings
// of 12-20; contracts/live-view.md; contracts/component-interfaces.md, the `runtime-client` row of
// revision 34): the four requests of a view and their answers.
// - c1: `OpenLiveView` (a scaled and an original edge; a request without members takes scaled
//   1280, 60 and 6 000), `RenewLiveView`, `CloseLiveView` and `LiveViewStatus` (with and without a
//   view) round-trip on the wire; an unknown member of each structure, the original edge's
//   included, a word outside the edge's kinds, a missing request and a member of the wrong type
//   are refused; each kind is a general read on the UI list, with its own success code since S2
//   serves it (0.12.182), and only the open is one that is recorded (S5, 0.12.194, `ledger` 20);
//   an open names its alias for the door, and its Debug does not. A video window carries the
//   instance id (revision 47); an ordinary preview keeps the bytes of revision 46.
// - c2: an open past a bound (an edge outside 320 to 1280, a rate outside 1 to 60, a lease outside
//   2 000 to 30 000) is `invalid_live_view_request` naming the member, by the request, the
//   operation and its envelope; the bounds themselves pass; an empty alias keeps
//   `invalid_instance_alias`. An original is refused only when asking for a video window.
// - c3: the four answers round-trip; an opened view's surface holds the layout's name and three
//   slots; a status's pause comes only with `paused`, its end only with `ended`, `until_unix_ms`
//   only under `following_work` or `paused`, a cap is at most 60 and no view is listed twice; an
//   unknown member of each answer is refused. Only a video window requires both a stream
//   and scrcpy in the open answer.
// - c4: the words of the state, the pause, the end, the cap's reason and the source are exactly
//   the contract's, each encodes as its spelling and decodes back, and a device another
//   application holds is no pause (`device_held_by_member` is refused).
// Revision 48: the separate window instruction keeps the UI off raw input and leases (c1),
// bounds the frame and gesture (c2), and binds each successful result to the action (c3).
// Revision 54: `ios_window` is on the wire only when it is true (c1); it needs `window_for` and a
// lease of 20 000 at least (c2); only with it a window may be answered without video (c3).
// Revision 57: control on a window's video has a takeover, a press and a presence of its own on the
// wire, the earlier five as they were (c1); a press is bounded as an input is (c2) and answers with
// its own input's end and what became of its picture, a presence whether it renewed (c3).
// The aliases and names are made up; no Runtime, no clock.

use super::*;
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
const WINDOW_FOR: &str = "instance_0123456789abcdef0123456789abcdef";
const STATES: [&str; 4] = ["live", "following_work", "paused", "ended"];
const PAUSES: [&str; 6] = [
    "host_busy",
    "instance_fenced",
    "device_lent",
    "session_closed",
    "backend_not_streaming",
    "capture_failed",
];
const ENDS: [&str; 8] = [
    "closed",
    "expired",
    "connection_closed",
    "instance_removed",
    "runtime_stopping",
    "stream_failed",
    "geometry_outgrew",
    "internal_failure",
];
const CAP_REASONS: [&str; 4] = ["requested", "backend", "performance_level", "work_cadence"];
const SOURCES: [&str; 3] = ["work", "stream", "idle"];

fn envelope(operation: RuntimeOperation) -> RuntimeContractResult<RuntimeRequest> {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        operation,
    )
}

fn open(request: LiveViewRequest) -> RuntimeOperation {
    RuntimeOperation::OpenLiveView {
        instance_alias: ALIAS.to_owned(),
        request,
    }
}

fn window() -> LiveViewRequest {
    LiveViewRequest {
        window_for: Some(serde_json::from_value(json!(WINDOW_FOR)).expect("instance id")),
        ..LiveViewRequest::default()
    }
}

/// Revision 54: a window the caller can show of an iPhone too, with the shortest lease of one.
fn ios_window() -> LiveViewRequest {
    LiveViewRequest {
        ttl_ms: MIN_IOS_WINDOW_TTL_MS,
        ios_window: true,
        ..window()
    }
}

fn control(action: LiveViewControlAction) -> RuntimeOperation {
    RuntimeOperation::LiveViewControl {
        instance_alias: ALIAS.to_owned(),
        view_id: 7,
        action,
    }
}

/// `operation` encodes as `wire`, and `wire` decodes into it.
fn round_trips(operation: &RuntimeOperation, wire: &Value) {
    assert_eq!(
        &serde_json::to_value(operation).expect("the request encodes"),
        wire
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(wire.clone()).expect("the request decodes")
            == *operation,
        "{wire}"
    );
}

/// `answer` encodes as `wire`, and `wire` decodes into it.
fn answer_round_trips(answer: &RuntimeResult, wire: &Value) {
    assert_eq!(
        &serde_json::to_value(answer).expect("the answer encodes"),
        wire
    );
    assert_eq!(
        &serde_json::from_value::<RuntimeResult>(wire.clone()).expect("the answer decodes"),
        answer
    );
}

/// Each of `words` encodes as its spelling in `spellings`, in order, and decodes back.
fn spelled<T>(words: &[T], spellings: &[&str])
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(words.len(), spellings.len());
    for (word, spelling) in words.iter().zip(spellings) {
        assert_eq!(
            serde_json::to_value(word).expect("a word encodes"),
            json!(spelling)
        );
        assert_eq!(
            &serde_json::from_value::<T>(json!(spelling)).expect("a word decodes"),
            word
        );
    }
}

fn surface() -> LiveViewSurface {
    LiveViewSurface {
        name: "Local\\ActingCommand.LiveView.0123456789abcdef0123456789abcdef".to_owned(),
        bytes: 11_075_584,
        slots: LIVE_VIEW_SLOTS,
        slot_bytes: 3_690_496,
        header_bytes: 4_096,
        layout: LIVE_VIEW_LAYOUT.to_owned(),
    }
}

fn opened() -> LiveViewOpened {
    LiveViewOpened {
        view_id: 7,
        surface: surface(),
        source: LiveViewSource::Stream,
        capture_backend: RuntimeCaptureBackend::Scrcpy,
        fps_cap: 60,
        fps_cap_reason: LiveViewFpsCapReason::Requested,
        expires_at_unix_ms: 1_000_006_000,
        phone_unchecked: false,
    }
}

/// A view of the alias in `state`, with no pause, end or time.
fn entry(view_id: u64, state: LiveViewState) -> LiveViewStatusEntry {
    LiveViewStatusEntry {
        view_id,
        instance_alias: ALIAS.to_owned(),
        state,
        pause: None,
        end: None,
        until_unix_ms: None,
        fps_cap: 60,
        fps_cap_reason: LiveViewFpsCapReason::Requested,
        frames_delivered: 0,
        frames_dropped: 0,
        last_frame_age_ms: None,
    }
}

/// `entry(view_id, state)` changed by `change`.
fn changed(
    view_id: u64,
    state: LiveViewState,
    change: impl FnOnce(&mut LiveViewStatusEntry),
) -> LiveViewStatusEntry {
    let mut changed = entry(view_id, state);
    change(&mut changed);
    changed
}

#[test]
fn live_view_s0_c1_the_four_requests_round_trip_and_refuse_an_unknown_member() {
    let scaled = open(LiveViewRequest {
        edge: LiveViewEdge::Scaled { max_edge: 960 },
        max_fps: 30,
        ttl_ms: 9_000,
        ..LiveViewRequest::default()
    });
    assert_eq!(
        serde_json::to_string(&scaled).expect("ordinary preview"),
        r#"{"operation":"open_live_view","instance_alias":"neutral.instance","request":{"edge":{"kind":"scaled","max_edge":960},"max_fps":30,"ttl_ms":9000}}"#
    );
    round_trips(
        &scaled,
        &json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"edge": {"kind": "scaled", "max_edge": 960}, "max_fps": 30, "ttl_ms": 9000},
        }),
    );
    let original = open(LiveViewRequest {
        edge: LiveViewEdge::Original {},
        max_fps: 1,
        ttl_ms: MAX_LIVE_VIEW_TTL_MS,
        ..LiveViewRequest::default()
    });
    round_trips(
        &original,
        &json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"edge": {"kind": "original"}, "max_fps": 1, "ttl_ms": 30000},
        }),
    );
    let video = open(window());
    round_trips(
        &video,
        &json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {
                "edge": {"kind": "scaled", "max_edge": 1280},
                "max_fps": 60, "ttl_ms": 6000, "window_for": WINDOW_FOR
            },
        }),
    );
    // Revision 54: the member is there only when it says something.
    let ios = open(ios_window());
    round_trips(
        &ios,
        &json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {
                "edge": {"kind": "scaled", "max_edge": 1280},
                "max_fps": 60, "ttl_ms": 20000, "window_for": WINDOW_FOR, "ios_window": true
            },
        }),
    );
    // A request that names no member takes the defaults: scaled 1280, 60 frames a second, 6 s.
    assert_eq!(
        LiveViewRequest::default(),
        LiveViewRequest {
            edge: LiveViewEdge::Scaled { max_edge: 1280 },
            max_fps: 60,
            ttl_ms: 6_000,
            window_for: None,
            ios_window: false,
        }
    );
    assert!(
        serde_json::from_value::<RuntimeOperation>(json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {},
        }))
        .expect("a request of defaults decodes")
            == open(LiveViewRequest::default())
    );

    let renew = RuntimeOperation::RenewLiveView { view_id: u64::MAX };
    round_trips(
        &renew,
        &json!({"operation": "renew_live_view", "view_id": u64::MAX}),
    );
    let close = RuntimeOperation::CloseLiveView { view_id: 7 };
    round_trips(
        &close,
        &json!({"operation": "close_live_view", "view_id": 7}),
    );
    let every = RuntimeOperation::LiveViewStatus { view_id: None };
    round_trips(&every, &json!({"operation": "live_view_status"}));
    let one = RuntimeOperation::LiveViewStatus { view_id: Some(7) };
    round_trips(
        &one,
        &json!({"operation": "live_view_status", "view_id": 7}),
    );

    for wire in [
        json!({"operation": "open_live_view", "instance_alias": ALIAS, "request": {}, "device": 1}),
        json!({"operation": "open_live_view", "instance_alias": ALIAS, "request": {"zoom": 2}}),
        json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"window_for": ALIAS},
        }),
        json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"edge": {"kind": "scaled", "max_edge": 960, "zoom": 2}},
        }),
        json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"edge": {"kind": "original", "max_edge": 960}},
        }),
        json!({
            "operation": "open_live_view",
            "instance_alias": ALIAS,
            "request": {"edge": {"kind": "fit"}},
        }),
        json!({"operation": "open_live_view", "instance_alias": ALIAS}),
        json!({"operation": "renew_live_view", "view_id": 7, "ttl_ms": 6000}),
        json!({"operation": "renew_live_view", "view_id": "7"}),
        json!({"operation": "close_live_view", "view_id": 7, "end": "closed"}),
        json!({"operation": "close_live_view"}),
        json!({"operation": "live_view_status", "view_id": -1}),
        json!({"operation": "live_view_status", "instance_alias": ALIAS}),
    ] {
        assert!(
            serde_json::from_value::<RuntimeOperation>(wire.clone()).is_err(),
            "{wire}"
        );
    }

    for (operation, kind, completed) in [
        (
            &scaled,
            RuntimeOperationKind::OpenLiveView,
            "request_open_live_view_completed",
        ),
        (
            &original,
            RuntimeOperationKind::OpenLiveView,
            "request_open_live_view_completed",
        ),
        (
            &video,
            RuntimeOperationKind::OpenLiveView,
            "request_open_live_view_completed",
        ),
        (
            &ios,
            RuntimeOperationKind::OpenLiveView,
            "request_open_live_view_completed",
        ),
        (
            &renew,
            RuntimeOperationKind::RenewLiveView,
            "request_renew_live_view_completed",
        ),
        (
            &close,
            RuntimeOperationKind::CloseLiveView,
            "request_close_live_view_completed",
        ),
        (
            &every,
            RuntimeOperationKind::LiveViewStatus,
            "request_live_view_status_completed",
        ),
        (
            &one,
            RuntimeOperationKind::LiveViewStatus,
            "request_live_view_status_completed",
        ),
    ] {
        assert_eq!(operation.kind(), kind);
        let class = kind.interface_class();
        assert_eq!(
            (class.block, class.class, class.g14_copied),
            (
                InterfaceBlock::General,
                Some(InterfaceClass::Read),
                kind == RuntimeOperationKind::OpenLiveView
            ),
            "{kind:?}: only the open is recorded (S5)"
        );
        assert!(ui_allows(kind), "{kind:?}");
        assert_eq!(
            kind.success_code().map(|code| code.as_str()),
            Some(completed),
            "{kind:?}"
        );
        operation.validate().expect("the request validates");
        envelope(operation.clone()).expect("the envelope validates");
    }
    assert_eq!(scaled.instance_alias(), Some(ALIAS));
    for operation in [&renew, &close, &every, &one] {
        assert_eq!(operation.instance_alias(), None);
    }
    assert!(!format!("{scaled:?}").contains(ALIAS), "{scaled:?}");

    let take = control(LiveViewControlAction::TakeOver {});
    round_trips(
        &take,
        &json!({
            "operation": "live_view_control", "instance_alias": ALIAS,
            "view_id": 7, "action": {"kind": "take_over"}
        }),
    );
    assert_eq!(take.instance_alias(), Some(ALIAS));
    assert!(!format!("{take:?}").contains(ALIAS));
    assert_eq!(take.kind(), RuntimeOperationKind::LiveViewControl);
    assert!(ui_allows(take.kind()));
    for kind in [
        RuntimeOperationKind::Input,
        RuntimeOperationKind::AcquireLease,
        RuntimeOperationKind::QueueLease,
        RuntimeOperationKind::RealtimeControl,
    ] {
        assert!(!ui_allows(kind), "{kind:?}");
    }
    let control_id = envelope(take).expect("takeover").request_id();
    let ids = IdentifierIssuer::new().expect("issuer");
    let frame_id = *ids.mint_frame_id().expect("frame").transport();
    let input = control(LiveViewControlAction::Input {
        control_id,
        frame_id,
        frame_seq: 9,
        geometry_seq: 2,
        gesture: LiveViewGesture::Tap { x: 0, y: 32 },
    });
    let mut wire = json!({
        "operation": "live_view_control", "instance_alias": ALIAS, "view_id": 7,
        "action": {
            "kind": "input", "control_id": control_id, "frame_id": frame_id,
            "frame_seq": 9, "geometry_seq": 2, "gesture": {"kind": "tap", "x": 0, "y": 32}
        }
    });
    round_trips(&input, &wire);
    for gesture in [
        json!({"kind": "key", "key": "back"}),
        json!({"kind": "back", "key": "other"}),
        json!({"kind": "text", "text": "arbitrary"}),
        json!({"kind": "tap", "x": -1, "y": 0}),
    ] {
        wire["action"]["gesture"] = gesture;
        assert!(serde_json::from_value::<RuntimeOperation>(wire.clone()).is_err());
    }
    for takeover in ["take_over", "take_over_video"] {
        wire["action"] = json!({"kind": takeover, "control_id": control_id});
        assert!(serde_json::from_value::<RuntimeOperation>(wire.clone()).is_err());
    }

    // Revision 57: a press names a frame of the video and no picture of its own.
    for (action, kind) in [
        (
            LiveViewControlAction::TakeOverVideo {},
            json!({"kind": "take_over_video"}),
        ),
        (
            LiveViewControlAction::Press {
                control_id,
                frame_seq: 9,
                geometry_seq: 2,
                gesture: LiveViewGesture::LongTap {
                    x: 0,
                    y: 32,
                    duration_ms: 700,
                },
            },
            json!({
                "kind": "press", "control_id": control_id, "frame_seq": 9, "geometry_seq": 2,
                "gesture": {"kind": "long_tap", "x": 0, "y": 32, "duration_ms": 700}
            }),
        ),
        (
            LiveViewControlAction::Presence { control_id },
            json!({"kind": "presence", "control_id": control_id}),
        ),
    ] {
        let operation = control(action);
        wire["action"] = kind;
        round_trips(&operation, &wire);
        assert!(ui_allows(operation.kind()), "{wire}");
        wire["action"]["frame_id"] = json!(frame_id);
        assert!(serde_json::from_value::<RuntimeOperation>(wire.clone()).is_err());
    }
}

#[test]
fn live_view_s0_c2_an_open_past_a_bound_is_refused_by_the_member() {
    let request = |edge, max_fps, ttl_ms| LiveViewRequest {
        edge,
        max_fps,
        ttl_ms,
        ..LiveViewRequest::default()
    };
    let scaled = |max_edge| LiveViewEdge::Scaled { max_edge };
    assert_eq!(
        (
            MIN_LIVE_VIEW_MAX_EDGE,
            MAX_LIVE_VIEW_MAX_EDGE,
            MAX_LIVE_VIEW_FPS,
            MIN_LIVE_VIEW_TTL_MS,
            MAX_LIVE_VIEW_TTL_MS,
            DEFAULT_LIVE_VIEW_TTL_MS,
            MIN_IOS_WINDOW_TTL_MS,
        ),
        (320, 1280, 60, 2_000, 30_000, 6_000, 20_000)
    );
    for passes in [
        request(scaled(MIN_LIVE_VIEW_MAX_EDGE), 1, MIN_LIVE_VIEW_TTL_MS),
        request(
            scaled(MAX_LIVE_VIEW_MAX_EDGE),
            MAX_LIVE_VIEW_FPS,
            MAX_LIVE_VIEW_TTL_MS,
        ),
        request(LiveViewEdge::Original {}, 1, DEFAULT_LIVE_VIEW_TTL_MS),
        ios_window(),
    ] {
        passes.validate().expect("within the bounds");
        open(passes).validate().expect("the open validates");
    }
    for (refused, member) in [
        (
            LiveViewRequest {
                edge: LiveViewEdge::Original {},
                ..window()
            },
            "edge.kind",
        ),
        (
            request(scaled(MIN_LIVE_VIEW_MAX_EDGE - 1), 60, 6_000),
            "edge.max_edge",
        ),
        (
            request(scaled(MAX_LIVE_VIEW_MAX_EDGE + 1), 60, 6_000),
            "edge.max_edge",
        ),
        (request(scaled(0), 60, 6_000), "edge.max_edge"),
        (request(LiveViewEdge::default(), 0, 6_000), "max_fps"),
        (
            request(LiveViewEdge::default(), MAX_LIVE_VIEW_FPS + 1, 6_000),
            "max_fps",
        ),
        (
            request(LiveViewEdge::default(), 60, MIN_LIVE_VIEW_TTL_MS - 1),
            "ttl_ms",
        ),
        (
            request(LiveViewEdge::default(), 60, MAX_LIVE_VIEW_TTL_MS + 1),
            "ttl_ms",
        ),
        // Revision 54: a shorter lease leaves too little time to see an iPhone's picture and press
        // on it, and an ordinary preview has no use for the member.
        (
            LiveViewRequest {
                ttl_ms: MIN_IOS_WINDOW_TTL_MS - 1,
                ..ios_window()
            },
            "ttl_ms",
        ),
        (
            LiveViewRequest {
                window_for: None,
                ..ios_window()
            },
            "ios_window",
        ),
    ] {
        let invalid = refused.validate().expect_err(member);
        assert_eq!(invalid.member(), member);
        assert_eq!(
            invalid.code(),
            RuntimeContractCode::InvalidLiveViewRequest.code()
        );
        assert_eq!(invalid.code().as_str(), "invalid_live_view_request");
        let operation = open(refused);
        assert_eq!(
            operation.validate().map_err(RuntimeContractError::code),
            Err(RuntimeContractCode::InvalidLiveViewRequest.code()),
            "{member}"
        );
        assert_eq!(
            envelope(operation)
                .map(|_| ())
                .map_err(RuntimeContractError::code),
            Err(RuntimeContractCode::InvalidLiveViewRequest.code()),
            "{member}"
        );
    }
    let unnamed = RuntimeOperation::OpenLiveView {
        instance_alias: String::new(),
        request: LiveViewRequest::default(),
    };
    assert_eq!(
        unnamed.validate().map_err(RuntimeContractError::code),
        Err(SharedCode::InvalidInstanceAlias.code())
    );

    let ids = IdentifierIssuer::new().expect("issuer");
    let input = |frame_seq, geometry_seq, gesture| {
        control(LiveViewControlAction::Input {
            control_id: *ids.mint_request_id().expect("control").transport(),
            frame_id: *ids.mint_frame_id().expect("frame").transport(),
            frame_seq,
            geometry_seq,
            gesture,
        })
    };
    let press = |frame_seq, geometry_seq, gesture| {
        control(LiveViewControlAction::Press {
            control_id: *ids.mint_request_id().expect("control").transport(),
            frame_seq,
            geometry_seq,
            gesture,
        })
    };
    let tap = LiveViewGesture::Tap { x: 0, y: 0 };
    let hold = |duration_ms| LiveViewGesture::LongTap {
        x: 0,
        y: 1,
        duration_ms,
    };
    let swipe = |duration_ms| LiveViewGesture::Swipe {
        from_x: 0,
        from_y: 1,
        to_x: 2,
        to_y: 3,
        duration_ms,
    };
    for gesture in [
        tap,
        hold(1),
        swipe(MAX_INPUT_DURATION_MS),
        LiveViewGesture::Back {},
    ] {
        for operation in [input(1, 1, gesture), press(1, 1, gesture)] {
            operation.validate().expect("valid single gesture");
        }
    }
    for invalid in [
        RuntimeOperation::LiveViewControl {
            instance_alias: ALIAS.to_owned(),
            view_id: 0,
            action: LiveViewControlAction::TakeOver {},
        },
        input(0, 1, tap),
        input(1, 0, tap),
        input(1, 1, LiveViewGesture::Tap { x: u32::MAX, y: 0 }),
        input(1, 1, hold(0)),
        input(1, 1, swipe(MAX_INPUT_DURATION_MS + 1)),
        press(0, 1, tap),
        press(1, 0, tap),
        press(1, 1, LiveViewGesture::Tap { x: 0, y: u32::MAX }),
        press(1, 1, hold(MAX_INPUT_DURATION_MS + 1)),
    ] {
        assert_eq!(
            envelope(invalid)
                .map(|_| ())
                .map_err(RuntimeContractError::code),
            Err(RuntimeContractCode::InvalidLiveViewControl.code()),
        );
    }
}

#[test]
fn live_view_s0_c3_the_answers_round_trip_hold_together_and_refuse_an_unknown_member() {
    assert_eq!(
        (LIVE_VIEW_LAYOUT, LIVE_VIEW_SLOTS),
        ("actingcommand.live-view.v1", 3)
    );
    let answer = RuntimeResult::LiveViewOpened {
        opened: Box::new(opened()),
    };
    answer_round_trips(
        &answer,
        &json!({
            "kind": "live_view_opened",
            "opened": {
                "view_id": 7,
                "surface": {
                    "name": "Local\\ActingCommand.LiveView.0123456789abcdef0123456789abcdef",
                    "bytes": 11_075_584,
                    "slots": 3,
                    "slot_bytes": 3_690_496,
                    "header_bytes": 4_096,
                    "layout": "actingcommand.live-view.v1",
                },
                "source": "stream",
                "capture_backend": "scrcpy",
                "fps_cap": 60,
                "fps_cap_reason": "requested",
                "expires_at_unix_ms": 1_000_006_000_u64,
            },
        }),
    );
    assert!(opened().is_well_formed());
    let preview = LiveViewRequest::default();
    let video = window();
    assert!(opened().matches_request(&preview));
    assert!(opened().matches_request(&video));
    for ordinary in [
        LiveViewOpened {
            source: LiveViewSource::Work,
            ..opened()
        },
        LiveViewOpened {
            capture_backend: RuntimeCaptureBackend::NemuIpc,
            ..opened()
        },
    ] {
        assert!(ordinary.matches_request(&preview), "{ordinary:?}");
        assert!(!ordinary.matches_request(&video), "{ordinary:?}");
        assert!(!ordinary.matches_request(&ios_window()), "{ordinary:?}");
    }
    // Revision 54: a window without video answers only who asked for it, and only an iPhone's. Any
    // other device's window answers such a caller as before.
    let without_video = LiveViewOpened {
        source: LiveViewSource::Work,
        capture_backend: RuntimeCaptureBackend::AcibScreenCapture,
        ..opened()
    };
    assert!(without_video.matches_request(&ios_window()));
    assert!(!without_video.matches_request(&video));
    assert!(opened().matches_request(&ios_window()));
    // That its phone was not looked at is a window's without video to say, and is on the wire only
    // when it says so (the answer above holds no such member).
    let unchecked = LiveViewOpened {
        phone_unchecked: true,
        ..without_video
    };
    assert!(unchecked.matches_request(&ios_window()));
    assert!(!unchecked.matches_request(&preview));
    let with_video = LiveViewOpened {
        phone_unchecked: true,
        ..opened()
    };
    assert!(!with_video.matches_request(&video));
    assert!(!with_video.matches_request(&ios_window()));
    let wire = serde_json::to_value(&unchecked).expect("the answer encodes");
    assert_eq!(wire["phone_unchecked"], json!(true));
    assert_eq!(
        serde_json::from_value::<LiveViewOpened>(wire).expect("the answer decodes"),
        unchecked
    );
    let ill_formed_opened = [
        LiveViewOpened {
            fps_cap: 61,
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                layout: "actingcommand.live-view.v2".to_owned(),
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                slots: 2,
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                name: String::new(),
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                name: "Local\\ActingCommand.LiveView.\n".to_owned(),
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                bytes: 0,
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                slot_bytes: 0,
                ..surface()
            },
            ..opened()
        },
        LiveViewOpened {
            surface: LiveViewSurface {
                header_bytes: 0,
                ..surface()
            },
            ..opened()
        },
    ];
    for opened in &ill_formed_opened {
        assert!(!opened.is_well_formed(), "{opened:?}");
        assert!(!opened.matches_request(&preview), "{opened:?}");
        assert!(!opened.matches_request(&video), "{opened:?}");
    }

    let renewed = RuntimeResult::LiveViewRenewed {
        renewed: LiveViewRenewed {
            view_id: 7,
            expires_at_unix_ms: 1_000_012_000,
        },
    };
    answer_round_trips(
        &renewed,
        &json!({
            "kind": "live_view_renewed",
            "renewed": {"view_id": 7, "expires_at_unix_ms": 1_000_012_000_u64},
        }),
    );
    let closed = RuntimeResult::LiveViewClosed {
        closed: LiveViewClosed {
            view_id: 7,
            frames_delivered: 120,
            frames_dropped: 3,
        },
    };
    answer_round_trips(
        &closed,
        &json!({
            "kind": "live_view_closed",
            "closed": {"view_id": 7, "frames_delivered": 120, "frames_dropped": 3},
        }),
    );

    let views = vec![
        entry(1, LiveViewState::Live),
        changed(2, LiveViewState::FollowingWork, |view| {
            view.until_unix_ms = Some(1_000_600_000);
            view.fps_cap = 10;
            view.fps_cap_reason = LiveViewFpsCapReason::WorkCadence;
        }),
        entry(3, LiveViewState::FollowingWork),
        changed(4, LiveViewState::Paused, |view| {
            view.pause = Some(LiveViewPause::CaptureFailed);
            view.until_unix_ms = Some(1_000_001_000);
            view.fps_cap = 0;
            view.fps_cap_reason = LiveViewFpsCapReason::Backend;
            view.frames_delivered = 10;
            view.frames_dropped = 1;
            view.last_frame_age_ms = Some(250);
        }),
        changed(5, LiveViewState::Paused, |view| {
            view.pause = Some(LiveViewPause::HostBusy);
            view.fps_cap = 0;
            view.fps_cap_reason = LiveViewFpsCapReason::PerformanceLevel;
        }),
        changed(6, LiveViewState::Ended, |view| {
            view.end = Some(LiveViewEnd::Expired);
        }),
    ];
    let status = LiveViewStatusRead {
        views: views.clone(),
    };
    assert!(status.is_well_formed());
    let read = RuntimeResult::LiveViewStatusRead { status };
    let encoded = serde_json::to_value(&read).expect("the status encodes");
    assert_eq!(encoded["kind"], json!("live_view_status_read"));
    assert_eq!(
        encoded["status"]["views"][3],
        json!({
            "view_id": 4,
            "instance_alias": ALIAS,
            "state": "paused",
            "pause": "capture_failed",
            "until_unix_ms": 1_000_001_000_u64,
            "fps_cap": 0,
            "fps_cap_reason": "backend",
            "frames_delivered": 10,
            "frames_dropped": 1,
            "last_frame_age_ms": 250,
        })
    );
    assert_eq!(
        encoded["status"]["views"][0],
        json!({
            "view_id": 1,
            "instance_alias": ALIAS,
            "state": "live",
            "fps_cap": 60,
            "fps_cap_reason": "requested",
            "frames_delivered": 0,
            "frames_dropped": 0,
        })
    );
    answer_round_trips(&read, &encoded);

    let ill_formed_views = [
        changed(1, LiveViewState::Live, |view| {
            view.pause = Some(LiveViewPause::HostBusy);
        }),
        changed(1, LiveViewState::Live, |view| {
            view.until_unix_ms = Some(1);
        }),
        changed(1, LiveViewState::FollowingWork, |view| {
            view.end = Some(LiveViewEnd::Closed);
        }),
        entry(1, LiveViewState::Paused),
        changed(1, LiveViewState::Paused, |view| {
            view.pause = Some(LiveViewPause::SessionClosed);
            view.end = Some(LiveViewEnd::Closed);
        }),
        entry(1, LiveViewState::Ended),
        changed(1, LiveViewState::Ended, |view| {
            view.end = Some(LiveViewEnd::Closed);
            view.pause = Some(LiveViewPause::DeviceLent);
        }),
        changed(1, LiveViewState::Ended, |view| {
            view.end = Some(LiveViewEnd::RuntimeStopping);
            view.until_unix_ms = Some(1);
        }),
        changed(1, LiveViewState::Live, |view| view.fps_cap = 61),
        changed(1, LiveViewState::Live, |view| view.instance_alias.clear()),
    ];
    for view in &ill_formed_views {
        assert!(!view.is_well_formed(), "{view:?}");
        assert!(
            !LiveViewStatusRead {
                views: vec![view.clone()],
            }
            .is_well_formed(),
            "{view:?}"
        );
    }
    let mut twice = views;
    twice.push(entry(1, LiveViewState::Live));
    assert!(!LiveViewStatusRead { views: twice }.is_well_formed());

    let opened_wire = serde_json::to_value(opened()).expect("the view encodes");
    let mut refused = Vec::new();
    for (member, value) in [("zoom", json!(2)), ("pixels", json!([]))] {
        let mut extra = opened_wire.clone();
        extra[member] = value.clone();
        refused.push(serde_json::from_value::<LiveViewOpened>(extra).is_err());
        let mut extra = opened_wire.clone();
        extra["surface"][member] = value.clone();
        refused.push(serde_json::from_value::<LiveViewOpened>(extra).is_err());
        let mut extra = serde_json::to_value(entry(1, LiveViewState::Live)).expect("a view");
        extra[member] = value.clone();
        refused.push(serde_json::from_value::<LiveViewStatusEntry>(extra).is_err());
        let mut extra = json!({"views": []});
        extra[member] = value.clone();
        refused.push(serde_json::from_value::<LiveViewStatusRead>(extra).is_err());
        let mut extra = json!({"view_id": 7, "expires_at_unix_ms": 1});
        extra[member] = value.clone();
        refused.push(serde_json::from_value::<LiveViewRenewed>(extra).is_err());
        let mut extra = json!({"view_id": 7, "frames_delivered": 0, "frames_dropped": 0});
        extra[member] = value;
        refused.push(serde_json::from_value::<LiveViewClosed>(extra).is_err());
    }
    assert_eq!(refused, [true; 12]);

    let take = envelope(control(LiveViewControlAction::TakeOver {})).expect("takeover");
    let control_id = take.request_id();
    let waiting = RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Waiting {
            view_id: 7,
            control_id,
            expires_at_unix_ms: 1234,
        },
    };
    answer_round_trips(
        &waiting,
        &json!({
            "kind": "live_view_controlled",
            "answer": {"kind": "waiting", "view_id": 7, "control_id": control_id, "expires_at_unix_ms": 1234},
        }),
    );
    let complete = |request: &RuntimeRequest, terminal, result| {
        RuntimeReceipt::success(request, RuntimeReceiptState::Completed, terminal, result)
    };
    let reply = complete(&take, None, waiting.clone()).expect("waiting is not a grant");
    assert_eq!(
        reply.outcome().code().as_str(),
        "request_live_view_control_completed"
    );
    let poll = LiveViewControlAction::Poll { control_id };
    assert!(reply.matches_live_view_control(7, &poll));
    assert!(!reply.matches_live_view_control(8, &poll));
    let another = envelope(control(LiveViewControlAction::TakeOver {})).expect("another takeover");
    assert!(complete(&another, None, waiting).is_err());
    let held = |tap| RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Held {
            view_id: 7,
            control_id,
            expires_at_unix_ms: 2345,
            capabilities: LiveViewControlCapabilities {
                tap,
                long_tap: false,
                swipe: false,
                back: false,
            },
        },
    };
    assert!(complete(&take, None, held(false)).is_err());
    let poll = envelope(control(poll)).expect("poll");
    complete(&poll, None, held(true)).expect("granted on poll");
    let ids = IdentifierIssuer::new().expect("issuer");
    let frame_id = *ids.mint_frame_id().expect("frame").transport();
    let refresh =
        envelope(control(LiveViewControlAction::Refresh { control_id })).expect("refresh");
    let refreshed = |frame_seq| RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Refreshed {
            view_id: 7,
            control_id,
            frame_id,
            frame_seq,
            geometry_seq: 1,
            expires_at_unix_ms: 2345,
        },
    };
    complete(&refresh, None, refreshed(1)).expect("authoritative frame");
    assert!(complete(&refresh, None, refreshed(0)).is_err());
    assert!(complete(&refresh, None, held(true)).is_err());
    let input = envelope(control(LiveViewControlAction::Input {
        control_id,
        frame_id,
        frame_seq: 1,
        geometry_seq: 1,
        gesture: LiveViewGesture::Tap { x: 3, y: 5 },
    }))
    .expect("input");
    let committed = RuntimeResult::InputCommitted {
        action_id: *ids.mint_action_id().expect("action").transport(),
    };
    assert!(complete(&input, None, committed.clone()).is_err());
    let terminal = Some(TerminalEvent {
        sequence: 1,
        event_id: *ids.mint_event_id().expect("event").transport(),
    });
    assert!(complete(&refresh, terminal, committed.clone()).is_err());
    complete(&input, terminal, committed.clone()).expect("input with its terminal");

    // Revision 57: a takeover on the video waits and is held as the other is; a press answers with
    // the end of its own input, never as an input or a picture does, and no other action like it.
    let on_video =
        envelope(control(LiveViewControlAction::TakeOverVideo {})).expect("takeover on the video");
    let grant = RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Held {
            view_id: 7,
            control_id: on_video.request_id(),
            expires_at_unix_ms: 2345,
            capabilities: LiveViewControlCapabilities {
                tap: true,
                long_tap: true,
                swipe: true,
                back: false,
            },
        },
    };
    complete(&on_video, None, grant).expect("held on the video");
    let action_id = *ids.mint_action_id().expect("action").transport();
    let pressed = |expires_at_unix_ms, picture| RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Pressed {
            view_id: 7,
            control_id,
            action_id,
            expires_at_unix_ms,
            picture,
        },
    };
    let bound = |frame_seq| LiveViewPressPicture::Bound {
        frame_id,
        frame_seq,
    };
    let none = |reason| LiveViewPressPicture::None { reason };
    answer_round_trips(
        &pressed(2345, bound(4)),
        &json!({
            "kind": "live_view_controlled",
            "answer": {
                "kind": "pressed", "view_id": 7, "control_id": control_id, "action_id": action_id,
                "expires_at_unix_ms": 2345,
                "picture": {"kind": "bound", "frame_id": frame_id, "frame_seq": 4}
            },
        }),
    );
    for (reason, word) in [
        (LiveViewPressUnpictured::NotKept, "not_kept"),
        (LiveViewPressUnpictured::Busy, "busy"),
        (LiveViewPressUnpictured::Capacity, "capacity"),
    ] {
        assert_eq!(
            serde_json::to_value(none(reason)).expect("the picture encodes"),
            json!({"kind": "none", "reason": word})
        );
    }
    let press = envelope(control(LiveViewControlAction::Press {
        control_id,
        frame_seq: 4,
        geometry_seq: 1,
        gesture: LiveViewGesture::Tap { x: 3, y: 5 },
    }))
    .expect("press");
    for picture in [bound(4), none(LiveViewPressUnpictured::Busy)] {
        complete(&press, terminal, pressed(2345, picture)).expect("a press with its terminal");
        assert!(complete(&press, None, pressed(2345, picture)).is_err());
    }
    assert!(complete(&press, terminal, pressed(0, bound(4))).is_err());
    assert!(complete(&press, terminal, pressed(2345, bound(0))).is_err());
    assert!(complete(&press, terminal, committed).is_err());
    assert!(complete(&input, terminal, pressed(2345, bound(4))).is_err());
    let presence =
        envelope(control(LiveViewControlAction::Presence { control_id })).expect("presence");
    let present = |expires_at_unix_ms, renewed| RuntimeResult::LiveViewControlled {
        answer: LiveViewControlAnswer::Present {
            view_id: 7,
            control_id,
            expires_at_unix_ms,
            renewed,
        },
    };
    answer_round_trips(
        &present(2345, false),
        &json!({
            "kind": "live_view_controlled",
            "answer": {
                "kind": "present", "view_id": 7, "control_id": control_id,
                "expires_at_unix_ms": 2345, "renewed": false
            },
        }),
    );
    for renewed in [false, true] {
        complete(&presence, None, present(2345, renewed)).expect("somebody is there");
    }
    assert!(complete(&presence, None, present(0, true)).is_err());
    assert!(complete(&poll, None, present(2345, true)).is_err());
    assert!(complete(&presence, None, held(true)).is_err());

    let release =
        envelope(control(LiveViewControlAction::Release { control_id })).expect("release");
    complete(
        &release,
        None,
        RuntimeResult::LiveViewControlled {
            answer: LiveViewControlAnswer::Released {
                view_id: 7,
                control_id,
            },
        },
    )
    .expect("released");
}

#[test]
fn live_view_s0_c4_the_words_are_the_contracts_and_a_held_device_is_no_pause() {
    spelled(&LiveViewState::ALL, &STATES);
    spelled(&LiveViewPause::ALL, &PAUSES);
    spelled(&LiveViewEnd::ALL, &ENDS);
    spelled(&LiveViewFpsCapReason::ALL, &CAP_REASONS);
    spelled(&LiveViewSource::ALL, &SOURCES);
    assert!(serde_json::from_value::<LiveViewPause>(json!("device_held_by_member")).is_err());
    assert!(serde_json::from_value::<LiveViewState>(json!("stopped")).is_err());
    assert!(serde_json::from_value::<LiveViewEnd>(json!("lost")).is_err());
    assert!(serde_json::from_value::<LiveViewFpsCapReason>(json!("device")).is_err());
    assert!(serde_json::from_value::<LiveViewSource>(json!("work_frames")).is_err());
}
