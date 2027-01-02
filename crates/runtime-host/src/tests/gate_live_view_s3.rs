// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S3 (since 0.12.182; the coordinator's rulings of 12-20 on S3;
// contracts/live-view.md, "The stream"), on a real host with a fake device and the Runtime's manual
// clock, the console's side read through the surface crate's reader. The fake device's capture
// backend hands a fake stream (`CaptureBackend::live_stream`): the pictures a test publishes, the
// newest kept and numbered, each all one byte value. An observation takes a frame first, so the
// session's worker hands the stream to the application's tap point (item 1). A test publishes a
// picture while the cap holds the next one back, then moves the clock past it, so whichever serve
// writes it, the view's writer or the request that reads the view, the same picture is written.
// - s3_h1: a view opened on a device with a stream: `source` `stream`, `live`, off every tap point
//   (item 4); its pictures on the surface numbered on, from the stream, with the stream's numbers;
//   a run meanwhile copies nothing for the view, which shows the stream alone.
// - s3_h2: the same run on two hosts whose devices stream, a streaming view open on one: each whole
//   ledger the same record by record, normalised as gate_live_view_s2 normalises it.
// - s3_h3: the session ends and its worker withdraws the stream: the view goes back to S2's words
//   and the tap, a run's frames reach it again; a stream handed later makes it `live` again; it
//   never ends.
// - s3_h4: the stream ends by itself: the same fall back, the view goes on.
// - s3_h5: a still stream: the heartbeat moves, `last_frame_age_ms` grows, still `live` (item 11).
// - s3_h6: at a cap of 10, a picture every 10 ms for a second: 10 written, the 90 skipped counted
//   dropped (item 8).
// - s3_h7: the host's level of no frames: `paused` `host_busy`, the stream not read, the view still
//   off the tap (items 3 and 4).
// - s3_h8: an application fenced while its stream lives: still `live` (item 3).
// - s3_h9: no stream, no work, a scrcpy application: `paused` `session_closed` (item 5).
// - s3_h10: an original view takes the stream's video size, larger than the latest frame's (item 7;
//   the larger of the two since S6's fix round 1); a
//   larger picture ends it `geometry_outgrew`.
// No test reads the wall clock or sleeps; the views' writers read the manual clock, and the fake
// stream's wait blocks on its condition variable at most as long as the writer asks. The view's
// writer thread may be the one that ends it, so s3_h10 waits, within a bound, for the header to say
// so (`gate_live_view_s2::ended_header_of`). It may also be in the middle of a serve it began before
// the stream came or went, the level changed or the clock moved: s3_h3, s3_h4 and s3_h7 wait, within
// the same bound, for its next one (`gate_live_view_s2::writer_served`). The fake stream and what is
// marked `pub(super)` serve the S6 gate too (`gate_live_view_s6`).

use super::gate_live_view_s2::{
    ALIAS, FRAME, assert_same_run, configured_state, connection, ended_header_of, header_of,
    latest_frame, lone_host, longest_lease, manual_clock, observe, open_of, reader_of, run_task,
    status_of, traced_run_on, writer_served,
};
use super::*;
use actingcommand_contract::{
    CaptureExtent, CaptureFrameCrop, CaptureFrameTransform, LiveViewEdge, LiveViewEnd,
    LiveViewFpsCapReason, LiveViewOpened, LiveViewPause, LiveViewRequest, LiveViewSource,
    LiveViewState, LiveViewStatusEntry, MAX_LIVE_VIEW_TTL_MS,
};
use actingcommand_device::{
    LiveStream, LiveStreamArrival, LiveStreamEnded, LiveStreamGeometry, LiveStreamIntake,
    LiveStreamPicture, LiveStreamSource, LiveStreamWait,
};
use actingcommand_live_view_surface::{
    EndWord, FrameSource, ImageBound, LiveFrame, PauseWord, SurfaceSize, ViewState as SurfaceState,
};
use std::sync::{Condvar, Mutex};
use std::time::UNIX_EPOCH;

/// The milliseconds between two pictures at the default cap of 60 a second.
pub(super) const INTERVAL_AT_60: u64 = 17;

/// The fake device's stream: the newest picture a test published (its sequence, size and byte
/// value), the video size, what its pictures are of the display when a test says it, how late they
/// come, for how long it has waited for the next one, and whether it ended.
#[derive(Default)]
pub(super) struct FakeStream {
    state: Mutex<FakeStreamState>,
    changed: Condvar,
}

#[derive(Default)]
struct FakeStreamState {
    newest: Option<(u64, (u32, u32), u8)>,
    video: Option<(u32, u32)>,
    geometry: Option<LiveStreamGeometry>,
    lag: Duration,
    waited: Duration,
    ended: bool,
}

impl FakeStream {
    /// A stream whose first picture, of `size`, is all `value`, the one the capture backend of
    /// `state` hands from now on.
    pub(super) fn handed_by(state: &FakeState, size: (u32, u32), value: u8) -> Arc<Self> {
        let (stream, handle) = Self::started(size, value);
        *state.live_stream.lock().expect("fake live stream") = Some(handle);
        stream
    }

    /// A stream whose first picture, of `size`, is all `value`, and its handle.
    pub(super) fn started(size: (u32, u32), value: u8) -> (Arc<Self>, LiveStream) {
        let stream = Arc::new(Self::default());
        stream.publish(size, value);
        let source: Arc<dyn LiveStreamSource> = Arc::clone(&stream) as _;
        (stream, LiveStream::new(source))
    }

    /// A picture of `size`, all `value`, the newest from now on; its sequence.
    pub(super) fn publish(&self, size: (u32, u32), value: u8) -> u64 {
        let mut state = self.state.lock().expect("fake stream");
        let sequence = state.newest.map_or(1, |(sequence, ..)| sequence + 1);
        state.newest = Some((sequence, size, value));
        state.video = Some(size);
        state.waited = Duration::ZERO;
        drop(state);
        self.changed.notify_all();
        sequence
    }

    /// Its pictures are the centre of a `display` larger than they are, as a server crops one
    /// whose sides are no multiples of its alignment.
    pub(super) fn crops(&self, display: (u32, u32)) {
        let mut state = self.state.lock().expect("fake stream");
        let (width, height) = state.video.expect("a picture of the stream");
        state.geometry = Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(display.0, display.1).expect("a display"),
            transform: CaptureFrameTransform::Crop(CaptureFrameCrop {
                x: (display.0 - width) / 2,
                y: (display.1 - height) / 2,
                width,
                height,
            }),
        });
    }

    /// A picture of the whole `display`, all `value`, the newest from now on: the display may be
    /// another one than that of the picture before, and no reader meets the one without the other.
    pub(super) fn shows(&self, display: (u32, u32), value: u8) {
        let mut state = self.state.lock().expect("fake stream");
        let sequence = state.newest.map_or(1, |(sequence, ..)| sequence + 1);
        state.newest = Some((sequence, display, value));
        state.video = Some(display);
        // As [`Self::crops`] says it of a display no larger than its pictures.
        state.geometry = Some(LiveStreamGeometry {
            logical_display: CaptureExtent::new(display.0, display.1).expect("a display"),
            transform: CaptureFrameTransform::Crop(CaptureFrameCrop {
                x: 0,
                y: 0,
                width: display.0,
                height: display.1,
            }),
        });
        state.waited = Duration::ZERO;
        drop(state);
        self.changed.notify_all();
    }

    /// Its pictures come `lag` later than its fastest from now on.
    pub(super) fn late_by(&self, lag: Duration) {
        self.state.lock().expect("fake stream").lag = lag;
    }

    /// It has waited `span` for its next picture by now.
    pub(super) fn quiet_for(&self, span: Duration) {
        self.state.lock().expect("fake stream").waited = span;
    }

    pub(super) fn end(&self) {
        self.state.lock().expect("fake stream").ended = true;
        self.changed.notify_all();
    }

    pub(super) fn has_ended(&self) -> bool {
        self.state.lock().expect("fake stream").ended
    }
}

impl LiveStreamSource for FakeStream {
    fn wait_newer(&self, after_sequence: u64, timeout: Duration) -> LiveStreamWait {
        let state = self.state.lock().expect("fake stream");
        let (state, _) = self
            .changed
            .wait_timeout_while(state, timeout, |state| {
                !state.ended
                    && !state
                        .newest
                        .is_some_and(|(sequence, ..)| sequence > after_sequence)
            })
            .expect("fake stream");
        if state.ended {
            return LiveStreamWait::Ended;
        }
        match state.newest {
            Some((sequence, (width, height), value)) if sequence > after_sequence => {
                LiveStreamWait::Picture(
                    LiveStreamPicture::from_rgb8(
                        sequence,
                        width,
                        height,
                        vec![value; width as usize * height as usize * 3],
                        UNIX_EPOCH + Duration::from_millis(sequence),
                        state.geometry,
                    )
                    .expect("a picture of its size"),
                )
            }
            _ => LiveStreamWait::Unchanged,
        }
    }

    fn video_size(&self) -> Result<Option<CaptureExtent>, LiveStreamEnded> {
        let state = self.state.lock().expect("fake stream");
        if state.ended {
            return Err(LiveStreamEnded);
        }
        Ok(state
            .video
            .and_then(|(width, height)| CaptureExtent::new(width, height)))
    }

    /// Each came just as it is asked about: what ages here is the Runtime's manual clock.
    fn arrival(
        &self,
        sequence: u64,
        _lag_window: Duration,
        _at: Instant,
    ) -> Option<LiveStreamArrival> {
        let state = self.state.lock().expect("fake stream");
        let (newest, ..) = state.newest?;
        (1..=newest)
            .contains(&sequence)
            .then_some(LiveStreamArrival {
                ago: Duration::ZERO,
                lag: state.lag,
            })
    }

    fn intake(&self, _at: Instant) -> LiveStreamIntake {
        LiveStreamIntake::Waiting(self.state.lock().expect("fake stream").waited)
    }
}

/// A device of `ALIAS` alone whose capture backend hands a stream of `FRAME` pictures, the first
/// all 10.
fn streaming_state() -> (Arc<FakeState>, Arc<FakeStream>) {
    let state = configured_state();
    let stream = FakeStream::handed_by(&state, FRAME, 10);
    (state, stream)
}

/// Every pixel of `frame` is `value`, opaque.
pub(super) fn all_of(frame: &LiveFrame, value: u8) -> bool {
    frame
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| *pixel == [value, value, value, u8::MAX])
}

/// A host whose device streams, observed once (its session handed the stream), and a view of it
/// of `request` opened by `console`.
struct Streaming {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    stream: Arc<FakeStream>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
    console: ConnectionId,
    opened: LiveViewOpened,
}

impl Streaming {
    fn open(console: u64, request: LiveViewRequest) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let (state, stream) = streaming_state();
        let host = lone_host(&root, &clock, Arc::clone(&state));
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let console = connection(console);
        observe(&host, &ids, console, ALIAS);
        let opened = open_of(&host, &ids, console, ALIAS, request);
        Self {
            root,
            clock,
            state,
            stream,
            host,
            ids,
            console,
            opened,
        }
    }

    fn status(&self) -> LiveViewStatusEntry {
        status_of(&self.host, &self.ids, self.console, self.opened.view_id)
    }

    /// The view's writer is done with any serve it began before this ([`writer_served`]).
    fn served(&self) {
        writer_served(&self.clock, self.opened.view_id);
    }

    fn on_tap(&self) -> bool {
        self.host
            .frame_tap_subscribed_for_test(ALIAS)
            .expect("the application's tap point")
    }

    /// A picture of `size`, all `value`, published while the cap holds it back, then the clock
    /// past the cap's interval and the view read: the picture is written by then.
    fn next_picture(&self, size: (u32, u32), value: u8, interval_ms: u64) -> LiveViewStatusEntry {
        self.stream.publish(size, value);
        self.clock.advance(interval_ms);
        self.status()
    }
}

#[test]
fn s3_h1_a_view_of_a_streaming_device_is_live_from_the_stream_and_off_the_tap() {
    let view = Streaming::open(4_301, longest_lease());
    assert_eq!(view.opened.source, LiveViewSource::Stream);
    assert_eq!(
        (view.opened.fps_cap, view.opened.fps_cap_reason),
        (60, LiveViewFpsCapReason::Requested)
    );
    assert!(
        !view.on_tap(),
        "a view of a streaming device is off the tap"
    );
    let reader = reader_of(&view.opened);
    let first = view.status();
    assert_eq!(
        (first.state, first.pause, first.end),
        (LiveViewState::Live, None, None)
    );
    assert_eq!((first.frames_delivered, first.frames_dropped), (1, 0));
    let frame = latest_frame(&reader);
    assert_eq!(
        (frame.frame_seq, frame.meta.source, frame.meta.source_seq),
        (1, FrameSource::Stream, Some(1))
    );
    assert_eq!(frame.meta.session_alias.as_deref(), Some(ALIAS));
    assert_eq!(
        (frame.meta.device.width(), frame.meta.device.height()),
        FRAME
    );
    assert_eq!((frame.meta.image.width(), frame.meta.image.height()), FRAME);
    assert_eq!(frame.meta.captured_at_unix_ms, 1, "the picture's own time");
    assert!(all_of(&frame, 10));
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);

    // Each picture past the cap's interval: the next frame on the surface, numbered on.
    for (number, value) in (2_u64..=4).zip([20_u8, 30, 40]) {
        let status = view.next_picture(FRAME, value, INTERVAL_AT_60);
        assert_eq!(
            (status.frames_delivered, status.frames_dropped),
            (number, 0)
        );
        let frame = latest_frame(&reader);
        assert_eq!(
            (frame.frame_seq, frame.meta.source_seq),
            (number, Some(number))
        );
        assert!(all_of(&frame, value));
    }

    // A run meanwhile: its session copies nothing for the view, which stays off the tap and shows
    // the stream alone.
    run_task(&view.host, &view.ids, &view.root, view.console, "streamed");
    assert!(!view.on_tap());
    let after = view.status();
    assert_eq!(
        (after.state, after.frames_delivered, after.frames_dropped),
        (LiveViewState::Live, 4, 0)
    );
    let frame = latest_frame(&reader);
    assert_eq!(
        (frame.frame_seq, frame.meta.source),
        (4, FrameSource::Stream)
    );
    view.host.close().expect("close host");
}

#[test]
fn s3_h2_the_same_run_records_the_same_with_a_streaming_view_open_or_without() {
    let without = traced_run_on(streaming_state().0, false);
    let with = traced_run_on(streaming_state().0, true);
    assert_eq!(without.opened_source, None);
    assert_eq!(with.opened_source, Some(LiveViewSource::Stream));
    assert_same_run(&with, &without);
}

#[test]
fn s3_h3_a_withdrawn_stream_hands_the_view_back_to_the_tap_and_a_new_one_makes_it_live() {
    let view = Streaming::open(4_303, longest_lease());
    let reader = reader_of(&view.opened);
    assert_eq!(view.status().state, LiveViewState::Live);

    // The backend keeps no stream from now on, and the session ends: its worker withdraws the
    // stream it handed.
    *view.state.live_stream.lock().expect("fake live stream") = None;
    view.host
        .close_session_for_test(ALIAS)
        .expect("the session closes");
    view.served();
    let fallen = view.status();
    assert_eq!(
        (fallen.state, fallen.pause, fallen.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None
        )
    );
    assert!(view.on_tap(), "back on the tap");

    // Past the cap's interval a run's frames reach the view through the tap again.
    view.clock.advance(1_000);
    view.served();
    view.status();
    run_task(&view.host, &view.ids, &view.root, view.console, "tapped");
    let tapped = view.status();
    assert!(tapped.frames_delivered > 1, "{tapped:?}");
    assert_eq!(tapped.end, None);
    let frame = latest_frame(&reader);
    assert_eq!(frame.meta.source, FrameSource::Work);
    assert_eq!(frame.meta.session_alias.as_deref(), Some(ALIAS));
    assert_eq!(frame.frame_seq, tapped.frames_delivered);

    // The backend's stream comes back as a new one: the next frame hands it, and the view is
    // live again on the surface it had, never having ended.
    FakeStream::handed_by(&view.state, FRAME, 70);
    view.clock.advance(1_000);
    observe(&view.host, &view.ids, view.console, ALIAS);
    // The session gives the frame to the tap before it hands the stream, so the view's writer may
    // have shown that frame first: past its interval the stream's picture is the next.
    view.clock.advance(INTERVAL_AT_60);
    view.served();
    let live = view.status();
    assert_eq!(
        (live.state, live.pause, live.end),
        (LiveViewState::Live, None, None)
    );
    assert!(!view.on_tap());
    let frame = latest_frame(&reader);
    assert_eq!(
        (frame.meta.source, frame.meta.source_seq),
        (FrameSource::Stream, Some(1))
    );
    assert!(all_of(&frame, 70));
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);
    view.host.close().expect("close host");
}

#[test]
fn s3_h4_a_stream_that_ends_hands_the_view_back_to_the_tap_and_the_view_goes_on() {
    let view = Streaming::open(4_304, longest_lease());
    let reader = reader_of(&view.opened);
    assert_eq!(view.status().frames_delivered, 1);
    view.stream.end();
    view.served();
    let fallen = view.status();
    assert_eq!(
        (fallen.state, fallen.pause, fallen.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None
        )
    );
    assert!(view.on_tap(), "back on the tap");
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Paused {
            pause: PauseWord::BackendNotStreaming,
            until_unix_ms: None
        }
    );
    // A frame another reader takes is shown again, through the tap.
    view.clock.advance(1_000);
    view.served();
    view.status();
    observe(&view.host, &view.ids, view.console, ALIAS);
    let shown = view.status();
    assert_eq!((shown.frames_delivered, shown.end), (2, None));
    assert_eq!(latest_frame(&reader).meta.source, FrameSource::Work);
    view.host.close().expect("close host");
}

#[test]
fn s3_h5_a_still_stream_keeps_its_heartbeat_and_stays_live_as_its_last_frame_ages() {
    let view = Streaming::open(4_305, longest_lease());
    let reader = reader_of(&view.opened);
    let first = view.status();
    assert_eq!(
        (first.frames_delivered, first.last_frame_age_ms),
        (1, Some(0))
    );
    let mut age = 0;
    for step in [1_000, 1_500] {
        view.clock.advance(step);
        age += step;
        let still = view.status();
        assert_eq!(
            (still.state, still.pause, still.frames_delivered),
            (LiveViewState::Live, None, 1)
        );
        assert_eq!(still.last_frame_age_ms, Some(age));
        let header = header_of(&reader);
        assert_eq!(header.status.state, SurfaceState::Live);
        assert_eq!(header.heartbeat_unix_ms, POLICY_NOW_UNIX_MS + age);
    }
    view.host.close().expect("close host");
}

#[test]
fn s3_h6_at_a_cap_of_n_at_most_n_pictures_a_second_are_written_the_skipped_dropped() {
    let view = Streaming::open(
        4_306,
        LiveViewRequest {
            max_fps: 10,
            ttl_ms: MAX_LIVE_VIEW_TTL_MS,
            ..LiveViewRequest::default()
        },
    );
    let reader = reader_of(&view.opened);
    let first = view.status();
    assert_eq!(
        (first.fps_cap, first.frames_delivered, first.frames_dropped),
        (10, 1, 0)
    );
    // A picture every 10 ms for one second after the first frame: the cap lets one in each 100 ms.
    for step in 1_u8..=100 {
        view.next_picture(FRAME, step, 10);
    }
    let after = view.status();
    assert_eq!(
        (after.frames_delivered, after.frames_dropped),
        (11, 90),
        "10 written in the second, the 90 pictures between them dropped"
    );
    let frame = latest_frame(&reader);
    assert_eq!((frame.frame_seq, frame.meta.source_seq), (11, Some(101)));
    assert!(all_of(&frame, 100));
    let header = header_of(&reader);
    assert_eq!((header.frames_delivered, header.frames_dropped), (11, 90));
    view.host.close().expect("close host");
}

/// Host responsiveness samples of 4 000 basis points, two a level, until the whole host's directive
/// defers dispatch (Suspended or higher), where the views' frames a second are 0; the directive.
pub(super) fn defer_dispatch(host: &RuntimeHost) -> crate::PerformanceControlDirective {
    let spacing = 2_000;
    let samples = 12;
    for index in 0..samples {
        host.observe_performance_control_for_test(crate::PerformanceControlObservation {
            observed_at_unix_ms: POLICY_NOW_UNIX_MS - (samples - 1 - index) * spacing,
            host_responsiveness_basis_points: Some(4_000),
            third_party_pressure_basis_points: None,
            foreground_fullscreen: false,
        })
        .expect("a host responsiveness sample");
        if host
            .performance_control_directive(ALIAS)
            .expect("the directive")
            .suspend_requested
        {
            break;
        }
    }
    let directive = host
        .performance_control_directive(ALIAS)
        .expect("the directive");
    assert!(directive.suspend_requested, "{directive:?}");
    directive
}

#[test]
fn s3_h7_at_the_level_of_no_frames_the_stream_is_not_read_and_the_view_pauses_host_busy() {
    let view = Streaming::open(4_307, longest_lease());
    let reader = reader_of(&view.opened);
    assert_eq!(view.status().frames_delivered, 1);
    view.clock.advance(INTERVAL_AT_60);
    let directive = defer_dispatch(&view.host);
    // From the writer's next serve on no picture is read; one it began at the level before could
    // still read the next one.
    view.served();
    view.stream.publish(FRAME, 50);
    let busy = view.status();
    assert_eq!(
        (busy.state, busy.pause),
        (LiveViewState::Paused, Some(LiveViewPause::HostBusy))
    );
    assert_eq!(
        (busy.fps_cap, busy.fps_cap_reason),
        (0, LiveViewFpsCapReason::PerformanceLevel)
    );
    assert_eq!(busy.frames_delivered, 1, "the stream is not read");
    assert!(!view.on_tap(), "the stream lives: still off the tap");
    let header = header_of(&reader);
    assert_eq!(
        header.status.state,
        SurfaceState::Paused {
            pause: PauseWord::HostBusy,
            until_unix_ms: None
        }
    );
    assert_eq!(header.status.level, directive.level);
    view.host.close().expect("close host");
}

#[test]
fn s3_h8_an_application_fenced_while_its_stream_lives_stays_live() {
    let view = Streaming::open(4_308, longest_lease());
    let reader = reader_of(&view.opened);
    assert_eq!(view.status().frames_delivered, 1);
    view.host
        .fence_instance_awaiting_person_for_test(
            ALIAS,
            actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed.code(),
        )
        .expect("the application is fenced");
    let fenced = view.status();
    assert_eq!(
        (fenced.state, fenced.pause, fenced.end),
        (LiveViewState::Live, None, None)
    );
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);
    // The stream's pictures keep coming.
    let next = view.next_picture(FRAME, 60, INTERVAL_AT_60);
    assert_eq!(
        (next.state, next.frames_delivered),
        (LiveViewState::Live, 2)
    );
    assert!(all_of(&latest_frame(&reader), 60));
    view.host.close().expect("close host");
}

#[test]
fn s3_h9_with_no_stream_and_no_work_a_scrcpy_application_pauses_session_closed() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let state = Arc::new(FakeState::default());
    *state.backends.lock().expect("fake backends") =
        Some(("adb_shell_input".to_owned(), "scrcpy".to_owned()));
    let host = lone_host(&root, &clock, state);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_309);
    // No frame taken yet: the backend the application's session would open names the pause.
    let opened = open_of(&host, &ids, console, ALIAS, longest_lease());
    assert_eq!(opened.source, LiveViewSource::Work);
    assert_eq!(opened.capture_backend, RuntimeCaptureBackend::Scrcpy);
    let reader = reader_of(&opened);
    let closed = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (closed.state, closed.pause, closed.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::SessionClosed),
            None
        )
    );
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Paused {
            pause: PauseWord::SessionClosed,
            until_unix_ms: None
        }
    );
    host.close().expect("close host");
}

#[test]
fn s3_h10_an_original_view_takes_the_streams_video_size_and_a_larger_picture_outgrows_it() {
    let root = TempDir::new().expect("tempdir");
    let clock = manual_clock();
    let state = configured_state();
    // The stream's video is 64 × 36; the latest frame the session took is the task's 16 × 9.
    let video = (64, 36);
    let stream = FakeStream::handed_by(&state, video, 5);
    let host = lone_host(&root, &clock, Arc::clone(&state));
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let console = connection(4_310);
    observe(&host, &ids, console, ALIAS);
    let opened = open_of(
        &host,
        &ids,
        console,
        ALIAS,
        LiveViewRequest {
            edge: LiveViewEdge::Original {},
            ttl_ms: MAX_LIVE_VIEW_TTL_MS,
            ..LiveViewRequest::default()
        },
    );
    assert_eq!(opened.source, LiveViewSource::Stream);
    let by_stream = SurfaceSize::for_image(
        ImageBound::Extent {
            width: video.0,
            height: video.1,
        },
        u64::MAX,
    )
    .expect("the stream's size");
    let by_frame = SurfaceSize::for_image(
        ImageBound::Extent {
            width: FRAME.0,
            height: FRAME.1,
        },
        u64::MAX,
    )
    .expect("the frame's size");
    assert_ne!(by_stream.slot_bytes(), by_frame.slot_bytes());
    assert_eq!(
        (opened.surface.slot_bytes, opened.surface.bytes),
        (by_stream.slot_bytes(), by_stream.total_bytes())
    );
    let reader = reader_of(&opened);
    let first = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (first.state, first.frames_delivered),
        (LiveViewState::Live, 1)
    );
    let frame = latest_frame(&reader);
    assert_eq!((frame.meta.image.width(), frame.meta.image.height()), video);
    assert_eq!((frame.meta.scale.num, frame.meta.scale.den), (1, 1));
    assert!(all_of(&frame, 5));

    // A picture larger than a slot holds: the view ends, and the console opens a new one.
    stream.publish((128, 72), 6);
    clock.advance(INTERVAL_AT_60);
    let outgrown = status_of(&host, &ids, console, opened.view_id);
    assert_eq!(
        (outgrown.state, outgrown.end),
        (LiveViewState::Ended, Some(LiveViewEnd::GeometryOutgrew))
    );
    assert_eq!(
        ended_header_of(&reader).status.state,
        SurfaceState::Ended {
            end: EndWord::GeometryOutgrew
        }
    );
    host.close().expect("close host");
}
