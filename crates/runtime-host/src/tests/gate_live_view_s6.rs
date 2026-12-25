// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, slice S6 (since 0.12.185; `actingd-config` 63; the coordinator's rulings
// of 12-20 on S6; contracts/live-view.md, "The managed stream"), on a real host with a fake emulator
// and the Runtime's manual clock, the console's side read through the surface crate's reader. The
// fake emulator's streams for the views are the gate's own (`FakeDisplays`): what each open answers,
// what each close leaves, and every step in order. The emulator's endpoint is one the
// configuration gives, so no watch of the Runtime's reads it.
// - s6_h1: the application named: the first view has one stream opened with the configured rates and
//   is `live` from it, off the tap, its frames naming no session; a second view of the device shares
//   it; once both are closed it stays for `linger_ms`, a view opened within that uses it again, and
//   after it the stream is closed. One line at its open and one at its close.
// - s6_h2: the shipped defaults: a view of a running emulator opens no stream.
// - s6_h3: no stream is opened, and the view shows S2's words, for an application not named, on a
//   handset, at the level of no frames, fenced, lent, on an emulator that is off, and on one the
//   Runtime could not read.
// - s6_h4: an open that fails: `paused` `capture_failed` until `retry_ms` later, the view not ended;
//   nothing is tried a millisecond before then, and one open then makes it `live`.
// - s6_h5: a stream that stops by itself: the same, the view back on the tap meanwhile.
// - s6_h6: a session of the device hands a stream: the view follows that one, and the managed one is
//   closed after `linger_ms`.
// - s6_h7: a close that leaves a resource: one warning, the application still served; the next open
//   tries what was left first, and while it is still left opens nothing.
// - s6_h8: the same run on two hosts, a view of a managed stream open on one: each whole ledger the
//   same record by record, normalised as gate_live_view_s2 normalises it; the session copies nothing
//   for the view, which shows the stream alone.
// - s6_h9: the shutdown closes an open stream, and has an open under way give up; while one is under
//   way the view's requests are answered.
// - s6_h10: the keys set by an instruction: the views opened before keep what they read, the next one
//   has its stream opened with the values set.
// No test reads the wall clock or sleeps: a wait for a stream blocks on the condition its keeper
// signals (`display_stream_becomes_for_test`).

use super::gate_live_view_s2::{
    ALIAS, FRAME, assert_same_run, configured_state, connection, header_of, latest_frame,
    longest_lease, manual_clock, observe, open_of, reader_of, recovery_off, run_task, send,
    status_of, traced_run_in,
};
use super::gate_live_view_s3::{FakeStream, INTERVAL_AT_60, all_of, defer_dispatch};
use super::*;
use crate::host::DisplayStreamForTest;
use actingcommand_contract::outcome::{Category, Outcome};
use actingcommand_contract::{
    ConfigSettingChange, EmulatorRunningState, LiveViewOpened, LiveViewPause, LiveViewSource,
    LiveViewState, LiveViewStatusEntry, RuntimeConfigManifest,
};
use actingcommand_device::codes::DeviceStage;
use actingcommand_device::{
    DisplayStream, DisplayStreamFault, DisplayStreamOpenFailure, DisplayStreamSettings,
    OpenedDisplayStream, StreamCaptureCode,
};
use actingcommand_execution_kernel::{
    HandsetEndpoint, ResolvedAdbEndpoint, ResolvedInstanceEndpoint,
};
use actingcommand_live_view_surface::{FrameSource, PauseWord, ViewState as SurfaceState};
use actingcommand_runtime_config::{
    DefaultsFile, annotate_settable, mechanism_rows, render_parameters,
};
use serde_json::{Value, json};
use std::sync::{Condvar, Mutex, MutexGuard};

/// The configured `retry_ms`, shorter than a view's longest lease.
const RETRY_MS: u64 = 10_000;
/// The shipped `linger_ms`.
const LINGER_MS: u64 = 5_000;

/// One step the fake emulator's streams took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// A stream opened, with these settings.
    Opened(DisplayStreamSettings),
    /// An open that failed.
    Refused,
    /// An open that goes on until it is given up.
    Held,
    /// An owner was told to close.
    Closed,
}

#[derive(Default)]
struct Script {
    steps: Vec<Step>,
    streams: Vec<Arc<FakeStream>>,
    /// How many of the next opens fail.
    failing: usize,
    /// Whether an open goes on until it is given up.
    held: bool,
    /// What each of the next closes leaves, in order; nothing once they are used up.
    left: VecDeque<u16>,
}

/// The streams the fake emulator opens for the views, their first picture all `10` × their number.
#[derive(Clone, Default)]
struct FakeDisplays {
    script: Arc<(Mutex<Script>, Condvar)>,
}

impl FakeDisplays {
    fn script(&self) -> MutexGuard<'_, Script> {
        self.script.0.lock().expect("fake displays")
    }

    fn step(&self, step: Step) {
        self.script().steps.push(step);
        self.script.1.notify_all();
    }

    fn steps(&self) -> Vec<Step> {
        self.script().steps.clone()
    }

    fn opens(&self) -> usize {
        self.steps()
            .iter()
            .filter(|step| matches!(step, Step::Opened(_)))
            .count()
    }

    /// The stream opened last.
    fn stream(&self) -> Arc<FakeStream> {
        Arc::clone(self.script().streams.last().expect("an opened stream"))
    }

    /// Waits until an open is under way, at most as long as no working keeper needs.
    fn wait_held(&self) {
        let (script, waited) = self
            .script
            .1
            .wait_timeout_while(self.script(), Duration::from_secs(30), |script| {
                !script.steps.contains(&Step::Held)
            })
            .expect("fake displays");
        assert!(
            !waited.timed_out(),
            "an open is under way: {:?}",
            script.steps
        );
    }
}

fn start_failed() -> DisplayStreamOpenFailure {
    DisplayStreamOpenFailure {
        fault: DisplayStreamFault {
            code: StreamCaptureCode::ScrcpyServerStartFailed,
            step: Some(DeviceStage::CaptureScrcpyServerPush.location()),
        },
        remaining: 0,
        left: None,
    }
}

impl FakeDisplayStreams for FakeDisplays {
    fn open(
        &self,
        settings: &DisplayStreamSettings,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Option<OpenedDisplayStream>, DisplayStreamOpenFailure> {
        let (held, failing) = {
            let mut script = self.script();
            let failing = script.failing > 0;
            script.failing = script.failing.saturating_sub(1);
            (script.held, failing)
        };
        if held {
            self.step(Step::Held);
            while !stopped() {
                thread::yield_now();
            }
            return Err(start_failed());
        }
        if failing {
            self.step(Step::Refused);
            return Err(start_failed());
        }
        let number = u8::try_from(self.script().streams.len() + 1).expect("a small number");
        let (stream, handle) = FakeStream::started(FRAME, number * 10);
        self.script().streams.push(Arc::clone(&stream));
        self.step(Step::Opened(*settings));
        Ok(Some(OpenedDisplayStream {
            stream: handle,
            owner: Box::new(FakeOwner {
                displays: self.clone(),
                stream,
            }),
        }))
    }
}

/// The owner of a stream of [`FakeDisplays`].
struct FakeOwner {
    displays: FakeDisplays,
    stream: Arc<FakeStream>,
}

impl DisplayStream for FakeOwner {
    fn fault(&mut self) -> Option<DisplayStreamFault> {
        self.stream.has_ended().then_some(DisplayStreamFault {
            code: StreamCaptureCode::ScrcpyStreamEnded,
            step: None,
        })
    }

    fn close(&mut self) -> u16 {
        self.stream.end();
        self.displays.step(Step::Closed);
        self.displays.script().left.pop_front().unwrap_or(0)
    }
}

/// The daemon's log of the managed streams.
#[derive(Default)]
struct StreamLog {
    lines: Mutex<Vec<Outcome>>,
}

impl RuntimeDaemonReporter for StreamLog {
    fn fatal_latched(&self, _outcome: &Outcome) {}

    fn step_skipped(&self, _outcome: &Outcome) {}

    fn warning_recorded(&self, _outcome: &Outcome) {}

    fn live_view_stream(&self, outcome: &Outcome) {
        self.lines
            .lock()
            .expect("the daemon's log")
            .push(outcome.clone());
    }
}

impl StreamLog {
    fn lines(&self) -> Vec<Outcome> {
        self.lines.lock().expect("the daemon's log").clone()
    }

    fn codes(&self) -> Vec<String> {
        self.lines()
            .iter()
            .map(|line| line.code().as_str().to_owned())
            .collect()
    }
}

/// The values of `line`, whole.
fn values(line: &Outcome) -> Value {
    Value::Object(line.values().clone())
}

/// The configuration a start renders from a file whose `live_view` section holds `stream` as its
/// `display_stream`, over the shipped defaults.
fn manifest(stream: Value) -> RuntimeConfigManifest {
    let (_, defaults) = DefaultsFile::shipped().expect("the defaults file parses");
    let mut parameters = render_parameters(
        &mechanism_rows(),
        &[],
        &defaults,
        &json!({"live_view": {"display_stream": stream}}),
        &|_| None,
    )
    .expect("the section resolves");
    annotate_settable(&mut parameters).expect("every key is in the key table");
    RuntimeConfigManifest {
        subsystems: Vec::new(),
        parameters,
    }
}

/// `display_stream` naming `ALIAS`, tried again after [`RETRY_MS`].
fn named() -> Value {
    json!({"instances": [ALIAS], "retry_ms": RETRY_MS})
}

/// The endpoint of an emulator the configuration addresses itself.
fn endpoint() -> ResolvedAdbEndpoint {
    ResolvedAdbEndpoint::new("127.0.0.1", FAKE_EMULATOR_ADB_PORT, false)
}

const ON: EmulatorRunningState = EmulatorRunningState::On {
    observed_at_unix_ms: POLICY_NOW_UNIX_MS,
};
const OFF: EmulatorRunningState = EmulatorRunningState::Off {
    observed_at_unix_ms: POLICY_NOW_UNIX_MS,
};

/// A host of `ALIAS` alone on a running emulator whose streams for the views are `displays`,
/// configured with `stream`.
fn host_of(
    root: &TempDir,
    clock: &Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    displays: &FakeDisplays,
    log: &Arc<StreamLog>,
    stream: Value,
) -> RuntimeHost {
    let scripted: Arc<dyn FakeDisplayStreams> = Arc::new(displays.clone());
    *state.display_streams.lock().expect("fake display streams") = Some(scripted);
    let reporter: Arc<dyn RuntimeDaemonReporter> = Arc::clone(log) as _;
    let host = RuntimeHost::start(
        config(root)
            .with_runtime_clock(clock.clone())
            .with_stuck_recovery(recovery_off(&[ALIAS]))
            .with_config_manifest(manifest(stream))
            .with_daemon_reporter(reporter),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), state)),
    )
    .expect("runtime host");
    // Addressed by the configuration itself, no state read yet: taken as running.
    host.set_emulator_for_test(
        ALIAS,
        Some(ResolvedInstanceEndpoint::Bound(endpoint())),
        EmulatorRunningState::Unknown,
    )
    .expect("the application on its emulator");
    host
}

struct Managed {
    root: TempDir,
    clock: Arc<ManualRuntimeClock>,
    state: Arc<FakeState>,
    displays: FakeDisplays,
    log: Arc<StreamLog>,
    host: RuntimeHost,
    ids: IdentifierIssuer,
    console: ConnectionId,
}

impl Managed {
    fn start(console: u64, stream: Value) -> Self {
        let root = TempDir::new().expect("tempdir");
        let clock = manual_clock();
        let state = configured_state();
        let displays = FakeDisplays::default();
        let log = Arc::new(StreamLog::default());
        let host = host_of(&root, &clock, Arc::clone(&state), &displays, &log, stream);
        Self {
            root,
            clock,
            state,
            displays,
            log,
            host,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            console: connection(console),
        }
    }

    fn open(&self) -> LiveViewOpened {
        open_of(&self.host, &self.ids, self.console, ALIAS, longest_lease())
    }

    fn status(&self, view: &LiveViewOpened) -> LiveViewStatusEntry {
        status_of(&self.host, &self.ids, self.console, view.view_id)
    }

    fn close(&self, view: &LiveViewOpened) {
        let closed = send(
            &self.host,
            &self.ids,
            self.console,
            RuntimeOperation::CloseLiveView {
                view_id: view.view_id,
            },
        );
        assert_eq!(closed.state(), RuntimeReceiptState::Completed, "{closed:?}");
    }

    fn becomes(&self, wanted: DisplayStreamForTest) {
        assert!(
            self.host
                .display_stream_becomes_for_test(ALIAS, wanted)
                .expect("the device's managed stream"),
            "the managed stream is {wanted:?}: {:?} {:?}",
            self.displays.steps(),
            self.log.codes()
        );
    }

    /// `view` once its device's managed stream is open: `live`.
    fn live(&self, view: &LiveViewOpened) -> LiveViewStatusEntry {
        self.becomes(DisplayStreamForTest::Open);
        let status = self.status(view);
        assert_eq!(
            (status.state, status.pause, status.end),
            (LiveViewState::Live, None, None)
        );
        status
    }

    fn on_tap(&self) -> bool {
        self.host
            .frame_tap_subscribed_for_test(ALIAS)
            .expect("the application's tap point")
    }
}

/// `status` waits for a managed stream's next try at `until_unix_ms`, its view not ended.
fn assert_waits(status: &LiveViewStatusEntry, until_unix_ms: u64) {
    assert_eq!(
        (status.state, status.pause, status.until_unix_ms, status.end),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::CaptureFailed),
            Some(until_unix_ms),
            None
        )
    );
}

#[test]
fn s6_h1_a_devices_views_share_one_stream_that_lingers_once_they_are_closed() {
    let managed = Managed::start(4_601, named());
    let first = managed.open();
    assert_eq!(first.source, LiveViewSource::Work, "no stream is open yet");
    let live = managed.live(&first);
    assert_eq!((live.frames_delivered, live.frames_dropped), (1, 0));
    assert!(!managed.on_tap(), "off the tap");
    let reader = reader_of(&first);
    let frame = latest_frame(&reader);
    assert_eq!(
        (frame.meta.source, frame.meta.source_seq),
        (FrameSource::Stream, Some(1))
    );
    assert_eq!(frame.meta.session_alias, None, "no session's stream");
    assert!(all_of(&frame, 10));
    assert_eq!(header_of(&reader).status.state, SurfaceState::Live);
    let asked = DisplayStreamSettings {
        video_bit_rate: 8_000_000,
        max_fps: 60,
    };
    assert_eq!(managed.displays.steps(), [Step::Opened(asked)]);

    // A second view of the device: the same stream, there as it opens.
    let second = managed.open();
    assert_eq!(second.source, LiveViewSource::Stream);
    managed.displays.stream().publish(FRAME, 11);
    managed.clock.advance(INTERVAL_AT_60);
    for view in [&first, &second] {
        assert_eq!(managed.status(view).state, LiveViewState::Live);
        assert!(all_of(&latest_frame(&reader_of(view)), 11));
    }
    assert_eq!(managed.displays.opens(), 1);

    // Both closed: within the linger another view uses it again, and it is not opened anew.
    managed.close(&first);
    managed.close(&second);
    managed.clock.advance(LINGER_MS - 1);
    let third = managed.open();
    assert_eq!(third.source, LiveViewSource::Stream);
    assert_eq!(managed.status(&third).state, LiveViewState::Live);
    managed.close(&third);
    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(
        managed.displays.steps(),
        [Step::Opened(asked), Step::Closed]
    );

    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );
    assert_eq!(
        values(&lines[0]),
        json!({
            "alias": ALIAS,
            "elapsed_ms": 0,
            "frame_width": FRAME.0,
            "frame_height": FRAME.1,
        })
    );
    assert_eq!(
        values(&lines[1]),
        json!({"alias": ALIAS, "elapsed_ms": INTERVAL_AT_60 + 2 * LINGER_MS - 1})
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h2_the_shipped_defaults_open_no_stream() {
    let managed = Managed::start(4_602, json!({}));
    let view = managed.open();
    let status = managed.status(&view);
    assert_eq!(
        (status.state, status.pause),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming)
        )
    );
    assert!(
        managed
            .host
            .display_stream_untouched_for_test(ALIAS)
            .expect("the device's managed stream")
    );
    assert!(managed.displays.steps().is_empty());
    assert!(managed.log.lines().is_empty());
    managed.host.close().expect("close host");
}

#[test]
fn s6_h3_no_stream_is_opened_for_what_may_have_none_and_the_view_shows_s2s_words() {
    type Arranged = fn(&Managed);
    fn at(managed: &Managed, endpoint: ResolvedAdbEndpoint, state: EmulatorRunningState) {
        managed
            .host
            .set_emulator_for_test(
                ALIAS,
                Some(ResolvedInstanceEndpoint::Bound(endpoint)),
                state,
            )
            .expect("the application's device");
    }
    let cases: [(&str, Value, Arranged, LiveViewPause); 7] = [
        (
            "not named",
            json!({"instances": ["node.other"]}),
            |_| {},
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "a handset, though named",
            named(),
            |managed| {
                at(
                    managed,
                    endpoint().with_handset(HandsetEndpoint::Unbound),
                    ON,
                );
            },
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "the level of no frames",
            named(),
            |managed| {
                defer_dispatch(&managed.host);
            },
            LiveViewPause::HostBusy,
        ),
        (
            "fenced",
            named(),
            |managed| {
                managed
                    .host
                    .fence_instance_awaiting_person_for_test(
                        ALIAS,
                        actingcommand_contract::codes::SharedCode::CaptureBackendOperationFailed
                            .code(),
                    )
                    .expect("the application is fenced");
            },
            LiveViewPause::InstanceFenced,
        ),
        (
            "lent",
            named(),
            |managed| {
                managed
                    .host
                    .lend_instance_for_test(ALIAS, true)
                    .expect("the device is lent");
            },
            LiveViewPause::DeviceLent,
        ),
        (
            "an emulator that is off",
            named(),
            |managed| at(managed, endpoint(), OFF),
            LiveViewPause::BackendNotStreaming,
        ),
        (
            "a discovered emulator without a reading",
            named(),
            |managed| {
                at(
                    managed,
                    endpoint().with_discovered_binding(
                        actingcommand_execution_kernel::DiscoveredInstanceBinding::new(
                            FAKE_EMULATOR_INDEX,
                            "fixture",
                            "1.0.0",
                            "C:/fixture/MuMuManager.exe",
                        ),
                    ),
                    EmulatorRunningState::Unknown,
                );
            },
            LiveViewPause::BackendNotStreaming,
        ),
    ];
    for (number, (case, stream, arrange, pause)) in (4_610_u64..).zip(cases) {
        let managed = Managed::start(number, stream);
        arrange(&managed);
        let view = managed.open();
        let status = managed.status(&view);
        assert_eq!(
            (status.state, status.pause, status.until_unix_ms),
            (LiveViewState::Paused, Some(pause), None),
            "{case}"
        );
        assert!(
            managed
                .host
                .display_stream_untouched_for_test(ALIAS)
                .expect("the device's managed stream"),
            "{case}"
        );
        assert!(managed.displays.steps().is_empty(), "{case}");
        managed
            .host
            .lend_instance_for_test(ALIAS, false)
            .expect("the device is back");
        managed.host.close().expect("close host");
    }
}

#[test]
fn s6_h4_an_open_that_fails_is_tried_again_at_its_time_and_not_before() {
    let managed = Managed::start(4_604, named());
    managed.displays.script().failing = 1;
    let view = managed.open();
    let reader = reader_of(&view);
    managed.becomes(DisplayStreamForTest::Failed);
    let next_try = POLICY_NOW_UNIX_MS + RETRY_MS;
    assert_waits(&managed.status(&view), next_try);
    assert!(managed.on_tap(), "a session's frames still reach the view");
    assert_eq!(
        header_of(&reader).status.state,
        SurfaceState::Paused {
            pause: PauseWord::CaptureFailed,
            until_unix_ms: Some(next_try)
        }
    );

    managed.clock.advance(RETRY_MS - 1);
    assert_waits(&managed.status(&view), next_try);
    // Another view that comes and goes meanwhile brings no try forward.
    let other = managed.open();
    assert_waits(&managed.status(&other), next_try);
    managed.close(&other);
    assert_eq!(managed.displays.steps(), [Step::Refused]);

    managed.clock.advance(1);
    managed.status(&view);
    let live = managed.live(&view);
    assert_eq!(live.frames_delivered, 1);
    assert!(!managed.on_tap());
    assert_eq!(managed.displays.steps().len(), 2);
    assert_eq!(managed.displays.opens(), 1);

    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_failed", "live_view_stream_opened"]
    );
    assert_eq!(lines[0].category(), Category::Warning);
    assert_eq!(
        values(&lines[0]),
        json!({
            "alias": ALIAS,
            "failure_code": "scrcpy_server_start_failed",
            "stage": "capture_scrcpy_server_push",
            "retry_after_ms": RETRY_MS,
        })
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h5_a_stream_that_stops_by_itself_is_opened_again_and_the_view_goes_on() {
    let managed = Managed::start(4_605, named());
    let view = managed.open();
    let reader = reader_of(&view);
    managed.live(&view);
    managed.displays.stream().end();
    let next_try = POLICY_NOW_UNIX_MS + RETRY_MS;
    assert_waits(&managed.status(&view), next_try);
    assert!(managed.on_tap(), "back on the tap");
    managed.becomes(DisplayStreamForTest::Failed);
    assert_waits(&managed.status(&view), next_try);

    managed.clock.advance(RETRY_MS);
    managed.status(&view);
    let live = managed.live(&view);
    assert_eq!(live.frames_delivered, 2);
    let frame = latest_frame(&reader);
    assert_eq!(
        frame.meta.source_seq,
        Some(1),
        "the new stream's own number"
    );
    assert!(all_of(&frame, 20));
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Opened(_)]
    ));
    assert_eq!(
        managed.log.codes(),
        [
            "live_view_stream_opened",
            "live_view_stream_failed",
            "live_view_stream_opened"
        ]
    );
    assert_eq!(
        values(&managed.log.lines()[1]),
        json!({
            "alias": ALIAS,
            "failure_code": "scrcpy_stream_ended",
            "retry_after_ms": RETRY_MS,
        })
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h6_a_sessions_stream_comes_first_and_the_managed_one_is_closed_after_its_linger() {
    let managed = Managed::start(4_606, named());
    // An emulator last read as running, as one the Runtime discovered is.
    managed
        .host
        .set_emulator_for_test(ALIAS, Some(ResolvedInstanceEndpoint::Bound(endpoint())), ON)
        .expect("the application's emulator");
    let view = managed.open();
    let reader = reader_of(&view);
    managed.live(&view);

    // The application's session captures with a stream of its own from now on.
    FakeStream::handed_by(&managed.state, FRAME, 70);
    managed.clock.advance(INTERVAL_AT_60);
    observe(&managed.host, &managed.ids, managed.console, ALIAS);
    let live = managed.status(&view);
    assert_eq!((live.state, live.pause), (LiveViewState::Live, None));
    let frame = latest_frame(&reader);
    assert_eq!(frame.meta.session_alias.as_deref(), Some(ALIAS));
    assert!(all_of(&frame, 70));

    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    assert_eq!(managed.status(&view).state, LiveViewState::Live);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed]
    ));
    assert_eq!(
        managed.log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h7_a_close_that_leaves_a_resource_is_a_warning_and_is_retried_before_the_next_open() {
    let managed = Managed::start(4_607, named());
    // The first close leaves one resource; the next open's retry leaves it still, the one after it
    // nothing.
    managed.displays.script().left = VecDeque::from([1, 1, 0]);
    let view = managed.open();
    managed.live(&view);
    managed.close(&view);
    managed.clock.advance(LINGER_MS);
    managed.becomes(DisplayStreamForTest::Closed);
    let lines = managed.log.lines();
    assert_eq!(
        managed.log.codes(),
        [
            "live_view_stream_opened",
            "live_view_stream_closed",
            "live_view_stream_unconfirmed"
        ]
    );
    assert_eq!(lines[2].category(), Category::Warning);
    assert_eq!(values(&lines[2]), json!({"alias": ALIAS, "count": 1}));
    // The application is not fenced: it is served as before.
    observe(&managed.host, &managed.ids, managed.console, ALIAS);

    let again = managed.open();
    managed.becomes(DisplayStreamForTest::Failed);
    let next_try = POLICY_NOW_UNIX_MS + LINGER_MS + RETRY_MS;
    assert_waits(&managed.status(&again), next_try);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed, Step::Closed]
    ));
    managed.clock.advance(RETRY_MS);
    managed.status(&again);
    managed.live(&again);
    assert!(matches!(
        managed.displays.steps().as_slice(),
        [
            Step::Opened(_),
            Step::Closed,
            Step::Closed,
            Step::Closed,
            Step::Opened(_)
        ]
    ));
    assert_eq!(
        managed.log.codes()[3..],
        [
            "live_view_stream_failed",
            "live_view_stream_unconfirmed",
            "live_view_stream_opened"
        ]
    );
    assert_eq!(
        managed.log.lines()[3].value("failure_code"),
        Some(&json!("execution_resource_close_incomplete"))
    );
    managed.host.close().expect("close host");
}

#[test]
fn s6_h8_the_same_run_records_the_same_with_a_managed_stream_open_or_without() {
    let traced = |with_view: bool| {
        let displays = FakeDisplays::default();
        let log = Arc::new(StreamLog::default());
        let trace = traced_run_in(
            configured_state(),
            with_view,
            &|root, clock, state| host_of(root, clock, state, &displays, &log, named()),
            &|host, ids, console, view_id| {
                assert!(
                    host.display_stream_becomes_for_test(ALIAS, DisplayStreamForTest::Open)
                        .expect("the device's managed stream")
                );
                let live = status_of(host, ids, console, view_id);
                assert_eq!(live.state, LiveViewState::Live, "{live:?}");
                assert!(
                    !host
                        .frame_tap_subscribed_for_test(ALIAS)
                        .expect("the application's tap point"),
                    "the session copies nothing for the view"
                );
            },
        );
        (trace, displays.opens())
    };
    let (without, none) = traced(false);
    let (with, one) = traced(true);
    assert_eq!((none, one), (0, 1));
    assert_same_run(&with, &without);

    // The run's frames never reach the view: it shows the stream alone.
    let managed = Managed::start(4_608, named());
    let view = managed.open();
    let before = managed.live(&view);
    run_task(
        &managed.host,
        &managed.ids,
        &managed.root,
        managed.console,
        "beside",
    );
    let after = managed.status(&view);
    assert!(!managed.on_tap());
    assert_eq!(
        (after.state, after.frames_delivered, after.frames_dropped),
        (LiveViewState::Live, before.frames_delivered, 0)
    );
    let frame = latest_frame(&reader_of(&view));
    assert_eq!(frame.meta.source, FrameSource::Stream);
    assert!(all_of(&frame, 10));
    managed.host.close().expect("close host");
}

#[test]
fn s6_h9_the_shutdown_closes_the_stream_and_has_an_open_under_way_give_up() {
    // An open stream, its view still open.
    let managed = Managed::start(4_609, named());
    let view = managed.open();
    managed.live(&view);
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed
        .host
        .close()
        .expect("the host closes with no keeper left");
    assert!(matches!(
        displays.steps().as_slice(),
        [Step::Opened(_), Step::Closed]
    ));
    assert_eq!(
        log.codes(),
        ["live_view_stream_opened", "live_view_stream_closed"]
    );

    // An open under way: the view's requests are answered meanwhile, with S2's word.
    let managed = Managed::start(4_619, named());
    managed.displays.script().held = true;
    let view = managed.open();
    managed.displays.wait_held();
    let opening = managed.status(&view);
    assert_eq!(
        (opening.state, opening.pause, opening.until_unix_ms),
        (
            LiveViewState::Paused,
            Some(LiveViewPause::BackendNotStreaming),
            None
        )
    );
    assert!(managed.on_tap());
    let (displays, log) = (managed.displays.clone(), Arc::clone(&managed.log));
    managed
        .host
        .close()
        .expect("the host closes with no keeper left");
    assert_eq!(displays.steps(), [Step::Held]);
    assert!(log.lines().is_empty(), "an open given up is no failure");
}

#[test]
fn s6_h10_the_keys_set_by_an_instruction_hold_for_the_next_view() {
    let managed = Managed::start(4_620, json!({}));
    let before = managed.open();
    let change = |key: &str, value: Value| ConfigSettingChange {
        key: format!("live_view.display_stream.{key}"),
        value: Some(value),
    };
    let set = send(
        &managed.host,
        &managed.ids,
        managed.console,
        RuntimeOperation::ConfigureSettings {
            expected_version: None,
            changes: vec![
                change("instances", json!([ALIAS])),
                change("video_bit_rate", json!(4_000_000)),
                change("max_fps", json!(30)),
                change("retry_ms", json!(RETRY_MS)),
                change("linger_ms", json!(0)),
            ],
        },
    );
    assert_eq!(set.state(), RuntimeReceiptState::Completed, "{set:?}");
    // The view opened before keeps what it read: none.
    assert_eq!(
        managed.status(&before).pause,
        Some(LiveViewPause::BackendNotStreaming)
    );
    assert!(
        managed
            .host
            .display_stream_untouched_for_test(ALIAS)
            .expect("the device's managed stream")
    );

    let after = managed.open();
    managed.live(&after);
    assert_eq!(
        managed.displays.steps(),
        [Step::Opened(DisplayStreamSettings {
            video_bit_rate: 4_000_000,
            max_fps: 30,
        })]
    );
    assert_eq!(
        managed.status(&before).pause,
        Some(LiveViewPause::BackendNotStreaming),
        "its own settings still name none"
    );
    // No linger: closed once its one view is.
    managed.close(&after);
    managed.becomes(DisplayStreamForTest::Closed);
    managed.host.close().expect("close host");
}
