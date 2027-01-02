// SPDX-License-Identifier: AGPL-3.0-only

// A control that acts on a window's video (since 0.12.206): the window itself and the frames it keeps
// for a press, on this gate's phone. The control is one that waits behind a run, which holds nothing of
// the window, and the check in the place of the hold is called by itself
// (`watch_control_window_for_test`): what it does is told apart from all that a takeover does besides.
// The takeover itself and its presses are in `video_control.rs`.
// - s6_p1: the check refuses another connection, another control and one that holds the window the old
//   way; the window stays live, its stream open and its pictures coming. On a screen that stood still
//   since before the takeover the frame it stands on is the first one kept, good for a tap and for the
//   longest hold. A picture the cap holds back has changed the screen; one that came too late is
//   refused. Handed back, the window keeps its newest picture alone, and the next control begins on
//   it.
// - s6_p2: a window's close, its connection's end, its lease's and a takeover of the old kind each
//   leave no picture, with a control on its video or without one; a preview never has any.

use super::*;
use crate::host::{LateCause, PressFrames, TooLate, VideoRefusal};
use std::sync::Weak;

/// The control that waits behind the run that has the phone.
fn waiting(receipt: &RuntimeReceipt) -> RequestId {
    let Answer::Waiting { control_id, .. } = answer(receipt) else {
        panic!("the window waits behind the run: {receipt:?}");
    };
    control_id
}

/// The code `watched` was refused with.
fn refusal(watched: RuntimeHostResult<Arc<PressFrames>>) -> String {
    let error = watched.err().expect("the check refuses");
    error.outcome().code().as_str().to_owned()
}

/// The picture of the very frame `frame_seq`, whose every pixel is `value`.
fn kept(
    frames: &PressFrames,
    frame_seq: u64,
    value: u8,
) -> Weak<actingcommand_device::LiveStreamPicture> {
    let pressed = frames.picture(frame_seq).expect("the frame's picture");
    assert_eq!(pressed.frame_seq, frame_seq);
    let picture = pressed.picture;
    let mut pixels = vec![0; (FRAME.0 * FRAME.1 * 4) as usize];
    assert!(picture.write_rgba8(FRAME.0, FRAME.1, &mut pixels));
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [value, value, value, u8::MAX])
    );
    Arc::downgrade(&picture)
}

#[test]
fn s6_p1_a_control_on_the_video_leaves_the_window_live_and_begins_on_the_frame_that_stood() {
    let managed = Managed::start_on(4_720, json!({}), true);
    let host = &managed.host;
    let window = managed.window(managed.console);
    managed.live(&window);
    let reader = reader_of(&window);
    let call = |action| managed.command(window.view_id, action);
    let now_ms = || managed.clock.monotonic_ms();
    let stood = latest_frame(&reader);
    assert!(all_of(&stood, 10));

    // Nothing moves for 25 seconds. Then the window asks for the phone while a run has it.
    managed.clock.advance(25_000);
    keep_view(&managed, window.view_id);
    let run = host
        .request_host_claim_for_test(ALIAS, ClaimKind::DirectTaskRun)
        .expect("a run");
    let control_id = waiting(&call(Control::TakeOver {}));
    let second = call(Control::TakeOver {});
    assert_refused(&second, "live_view_control_busy");
    let watch =
        |owner, control_id| host.watch_control_window_for_test(owner, window.view_id, control_id);
    for (owner, id) in [
        (connection(4_721), control_id),
        (managed.console, second.request_id()),
    ] {
        assert_eq!(refusal(watch(owner, id)), "live_view_control_invalid");
    }

    let frames = watch(managed.console, control_id).expect("the window is the control's");
    let first = frames.newest().expect("the frame it stands on");
    assert_eq!(
        (first.frame_seq, first.geometry_seq, first.image),
        (stood.frame_seq, stood.geometry_seq, FRAME)
    );
    let still = kept(&frames, stood.frame_seq, 10);
    for hold_ms in [0, 60_000] {
        let fresh = frames
            .judge(stood.frame_seq, hold_ms, now_ms())
            .expect("a frame the screen stands on");
        assert_eq!((fresh.frame, fresh.superseded_ms), (first, None));
    }

    // The video goes on, and what the control was given sees it. The writer has no serve of before
    // the clock moved under way, so the next picture is written at this very moment.
    managed.served(&window);
    managed.displays.stream().publish(FRAME, 11);
    let status = managed.status(&window);
    assert_eq!(
        (status.state, status.frames_delivered),
        (LiveViewState::Live, 2)
    );
    let moved = latest_frame(&reader);
    assert!(all_of(&moved, 11));
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);
    assert_eq!(managed.displays.closes(), 0, "its stream is still open");
    let newest = frames.newest().expect("the frame just written");
    assert_eq!(newest.frame_seq, moved.frame_seq);
    let fresh = frames
        .judge(stood.frame_seq, 0, now_ms())
        .expect("replaced just now");
    assert_eq!(fresh.superseded_ms, Some(0));
    // Said again, the check changes nothing.
    let again = watch(managed.console, control_id).expect("still the control's");
    assert!(Arc::ptr_eq(&frames, &again));
    let before = kept(&again, moved.frame_seq, 11);
    assert!(still.upgrade().is_some());

    // The cap holds the next picture back: nothing was written, and the screen has changed.
    let unread = managed.displays.stream().publish(FRAME, 12);
    let fresh = frames
        .judge(moved.frame_seq, 3_000, now_ms())
        .expect("a hold that is short enough");
    assert_eq!(
        (fresh.superseded_ms, fresh.stream_seq),
        (Some(0), unread),
        "{fresh:?}"
    );
    let too_long = TooLate {
        cause: LateCause::Gesture,
        late_ms: Some(3_001),
        limit_ms: 3_000,
    };
    assert_eq!(
        frames.judge(moved.frame_seq, 3_001, now_ms()),
        Err(VideoRefusal::TooLate(too_long))
    );
    assert_eq!(latest_frame(&reader).frame_seq, moved.frame_seq);

    // It comes, three seconds and a millisecond late.
    managed
        .displays
        .stream()
        .late_by(Duration::from_millis(3_001));
    managed.clock.advance(INTERVAL_AT_60);
    managed.served(&window);
    assert_eq!(managed.status(&window).frames_delivered, 3);
    let late = latest_frame(&reader);
    assert!(all_of(&late, 12));
    let behind = TooLate {
        cause: LateCause::Behind,
        late_ms: Some(3_001),
        limit_ms: 3_000,
    };
    assert_eq!(
        frames.judge(late.frame_seq, 0, now_ms()),
        Err(VideoRefusal::TooLate(behind))
    );
    let last = kept(&frames, late.frame_seq, 12);

    // Handed back: the newest alone, and the video as it was.
    assert!(matches!(
        answer(&call(Control::Release { control_id })),
        Answer::Released { .. }
    ));
    assert_eq!(
        [&still, &before, &last].map(|picture| picture.upgrade().is_some()),
        [false, false, true]
    );
    assert_eq!(managed.status(&window).state, LiveViewState::Live);
    assert_eq!(
        refusal(watch(managed.console, control_id)),
        "live_view_control_invalid"
    );

    // The next one finds it there, the stream quiet for as long as the settings ask.
    managed.clock.advance(3_000);
    managed
        .displays
        .stream()
        .quiet_for(Duration::from_millis(3_000));
    let control_id = waiting(&call(Control::TakeOver {}));
    let frames = watch(managed.console, control_id).expect("the next control");
    kept(&frames, late.frame_seq, 12);
    let fresh = frames
        .judge(late.frame_seq, 0, now_ms())
        .expect("the queue is over");
    assert_eq!(fresh.superseded_ms, None);

    // The window closes under it.
    managed.close(&window);
    assert!(last.upgrade().is_none(), "nothing is left");
    assert!(frames.newest().is_none());
    assert_eq!(managed.claims(), (Some(ClaimKind::DirectTaskRun), vec![]));
    let key = run.granted.as_ref().expect("the run has the device");
    host.release_host_claim_for_test(&run, key)
        .expect("the run ends");
    assert!(gestures(&managed).is_empty());
    managed.host.close().expect("close host");
}

#[test]
fn s6_p2_no_end_of_a_window_and_no_takeover_of_the_old_kind_leaves_a_picture() {
    let kept_by = |managed: &Managed, view: &LiveViewOpened| {
        managed
            .host
            .press_frames_for_test(view.view_id)
            .expect("the view")
            .expect("it is open")
    };
    for (number, end) in [
        (4_722, LiveViewEnd::Closed),
        (4_723, LiveViewEnd::ConnectionClosed),
        (4_724, LiveViewEnd::Expired),
    ] {
        let managed = Managed::start_on(number, json!({}), true);
        let window = managed.window(managed.console);
        managed.live(&window);
        let reader = reader_of(&window);
        let frames = kept_by(&managed, &window);
        let shown = kept(&frames, latest_frame(&reader).frame_seq, 10);
        match end {
            LiveViewEnd::Closed => managed.close(&window),
            LiveViewEnd::ConnectionClosed => managed
                .host
                .end_connection_for_test(managed.console)
                .expect("disconnect"),
            _ => {
                managed.clock.advance(longest_lease().ttl_ms);
                assert_eq!(managed.status(&window).end, Some(end));
            }
        }
        assert!(shown.upgrade().is_none(), "{end:?}");
        assert!(frames.newest().is_none(), "{end:?}");
        managed.host.close().expect("close host");
    }

    // A takeover that replaces the video with the pictures its holder asks for.
    let managed = Managed::start_on(4_725, json!({}), true);
    let window = managed.window(managed.console);
    managed.live(&window);
    let frames = kept_by(&managed, &window);
    let shown = kept(&frames, 1, 10);
    let call = |action| managed.command(window.view_id, action);
    let control_id = held(&call(Control::TakeOver {}));
    assert!(shown.upgrade().is_none());
    assert!(matches!(
        answer(&call(Control::Refresh { control_id })),
        Answer::Refreshed { .. }
    ));
    assert!(frames.newest().is_none(), "its picture is no video's");
    let watched =
        managed
            .host
            .watch_control_window_for_test(managed.console, window.view_id, control_id);
    assert_eq!(
        refusal(watched),
        "live_view_control_invalid",
        "the two kinds do not mix"
    );
    managed.host.close().expect("close host");

    // A preview is nothing anybody presses on.
    let managed = Managed::start(4_726, named());
    let preview = managed.open();
    managed.live(&preview);
    assert!(kept_by(&managed, &preview).newest().is_none());
    managed.host.close().expect("close host");
}
