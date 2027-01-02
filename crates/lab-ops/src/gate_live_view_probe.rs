// SPDX-License-Identifier: AGPL-3.0-only

// The console's live view, the Lab's probe (since 0.12.183; the coordinator's rulings of 12-20 on
// the probe, items 10 to 12; contracts/lab-two-entries.md §9.3, "A live view probe"): the row
// `live-view probe` on the runtime client's scripted Runtime (loopback, a temporary state root),
// whose answer to `OpenLiveView` names a surface this test makes and writes itself, standing for
// the Runtime's writer. The probe's clock is the test's: a count of milliseconds that only the
// probe's pause moves, each step of the writer run once the count reaches its time. Every request
// of the connection is written down. No device, no clock read, no sleep; made-up aliases.
// - p1: a live view: the writer writes ten frames of two sizes from two applications of the
//   device; the probe answers ten frames seen, their rate in thousandths, the sizes, the aliases,
//   the state, the open's cap and source, the close's counts, the heartbeat's longest stand and the
//   surface's size; it renews at each third of the lease, reads the view's status and closes it
//   last, and pauses a quarter of a frame's interval at the cap between two reads.
// - p2: a view that turns paused (`backend_not_streaming`) and shows no frame: the answer splits
//   the time between `live` and `paused` with its pause word, sees no frame, and is no failure.
// - p3: an open the Runtime refuses (`live_view_streams_exhausted`): the row fails with that code;
//   nothing is mapped, closed or paused for.
// - p4: a surface that cannot be opened (a name no section has): the row fails
//   `lab_live_view_surface_unreadable` with its step `open_file_mapping` and the system's code, and
//   the view it opened is closed.
// - p5: a view the writer ends `expired` during the read: the answer carries the end word and the
//   time before it; nothing is renewed, read of the Runtime or closed after it.
// - p6: seconds, a rate and an edge out of their ranges, an edge of another word, a number that is
//   no whole number and a missing instance are refused before the Runtime is reached (no
//   connection made); the row is a debugging row of entry lab whose tool is `ac_live_view_probe`.
// - p7: the probe's code, and that of the probe of a window's control, names no file, no image
//   encoding and no pixel of a frame.
// - p8 (since 0.12.205): a device window: the open carries the id the status read gave, the answer says
//   `window`, and the view is read, renewed and closed as any.
// The probe of a window's control (`live-view control`) has its tests in `control`, on the same Runtime.

/// The probe of a device window's control.
mod control;

use crate::cli_line;
use crate::core_ops::{self, Caller, Place};
use crate::events::CursorBinding;
use crate::front::{self, Connection, Front};
use crate::initiator::Initiator;
use crate::live_view_probe::{self, Asked, Failure, ProbeClock, RENEW_EVERY_MS, ROW};
use crate::table::{Entry, OperationModule, operation_table};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    CaptureExtent, IdentifierIssuer, InstanceId, LIVE_VIEW_LAYOUT, LIVE_VIEW_SLOTS, LiveViewClosed,
    LiveViewEdge, LiveViewFpsCapReason, LiveViewOpened, LiveViewPause, LiveViewRenewed,
    LiveViewSource, LiveViewState, LiveViewStatusEntry, LiveViewStatusRead, LiveViewSurface,
    OwnerEpoch, PerformanceControlLevel, RuntimeControlPlaneStatus, RuntimeErrorCode,
    RuntimeErrorProjection, RuntimeInstanceStatus, RuntimeOperation, RuntimeOperationKind as Kind,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult,
};
use actingcommand_live_view_surface::{
    EndWord, FpsCapReason, FrameMeta, FrameSource, ImageBound, ImageScale, PauseWord, SurfaceSize,
    SurfaceSpec, SurfaceWriter, ViewState, ViewStatus,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRecord, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::path::Path;
use tempfile::TempDir;

/// The application the probe names, and another application of its device.
const A: &str = "neutral.a";
const B: &str = "neutral.b";
/// The view the scripted Runtime opens.
const VIEW: u64 = 7;
/// The cap the open answers and the surface shows: a read every 10 ms, a quarter of a frame's
/// 40 ms.
const CAP: u32 = 25;
const BEAT: u64 = 10;
/// The surface's first heartbeat.
const FIRST_HEARTBEAT: u64 = 1_000;
/// A name of a surface's form whose section nobody made.
const NO_SECTION: &str = "Local\\ActingCommand.LiveView.0123456789abcdef0123456789abcdef";
/// The handshake of every connection.
const HANDSHAKE: [Kind; 2] = [Kind::Health, Kind::BindChannel];

fn extent(width: u32, height: u32) -> CaptureExtent {
    CaptureExtent::new(width, height).expect("a test extent is not empty")
}

/// The status the surface shows: `state`, at the cap, its reason the request.
fn status(state: ViewState) -> ViewStatus {
    ViewStatus {
        state,
        fps_cap: CAP,
        fps_cap_reason: FpsCapReason::Requested,
        level: PerformanceControlLevel::Normal,
    }
}

/// A surface for pictures of a longest edge of 64, showing `state` first.
fn writer(state: ViewState) -> SurfaceWriter {
    let size =
        SurfaceSize::for_image(ImageBound::LongestEdge(64), u64::MAX).expect("the surface's size");
    SurfaceWriter::create(SurfaceSpec {
        view_id: VIEW,
        size,
        status: status(state),
        heartbeat_unix_ms: FIRST_HEARTBEAT,
    })
    .expect("make the test surface")
}

/// What the writer does once the probe's clock reaches a time.
enum Step {
    /// A frame of a `width` × `height` picture of a device twice its size, taken by `alias`'s
    /// session.
    Frame {
        width: u32,
        height: u32,
        alias: &'static str,
    },
    /// The heartbeat moves to this.
    Heartbeat(u64),
    /// The status shows this.
    Status(ViewStatus),
    /// The writer ends the view with this word.
    End(EndWord),
}

/// The probe's clock in these tests, and the writer it moves: [`ProbeClock::now_ms`] is a count
/// that only [`ProbeClock::pause`] moves, by what it is given, and each step whose time the count
/// reached is run then, in order. Every pause is written down.
struct Script {
    now: Cell<u64>,
    writer: RefCell<Option<SurfaceWriter>>,
    steps: RefCell<VecDeque<(u64, Step)>>,
    frames: Cell<u64>,
    pauses: RefCell<Vec<u64>>,
}

impl Script {
    /// The clock at 0 and `writer` (none: no surface), `steps` by their time, the order of steps of
    /// one time kept.
    fn new(writer: Option<SurfaceWriter>, mut steps: Vec<(u64, Step)>) -> Self {
        steps.sort_by_key(|(at, _)| *at);
        Self {
            now: Cell::new(0),
            writer: RefCell::new(writer),
            steps: RefCell::new(steps.into()),
            frames: Cell::new(0),
            pauses: RefCell::new(Vec::new()),
        }
    }

    fn run(&self, step: Step) {
        let mut writer = self.writer.borrow_mut();
        match step {
            Step::Frame {
                width,
                height,
                alias,
            } => {
                let frame = self.frames.get() + 1;
                self.frames.set(frame);
                let meta = FrameMeta {
                    source: FrameSource::Work,
                    source_seq: None,
                    captured_at_unix_ms: 20_000 + frame,
                    written_at_unix_ms: 20_000 + frame,
                    device: extent(width * 2, height * 2),
                    image: extent(width, height),
                    scale: ImageScale { num: 2, den: 1 },
                    geometry: None,
                    session_alias: Some(alias.to_owned()),
                    run_id: None,
                    frame_id: None,
                };
                let picture = vec![0_u8; (width * height * 4) as usize];
                let writer = writer.as_mut().expect("the writer is there");
                assert_eq!(writer.write_frame(&meta, &picture), Ok(frame));
            }
            Step::Heartbeat(at) => writer.as_mut().expect("the writer is there").heartbeat(at),
            Step::Status(shown) => assert_eq!(
                writer
                    .as_mut()
                    .expect("the writer is there")
                    .set_status(shown),
                Ok(())
            ),
            Step::End(end) => writer.take().expect("the writer is there").end(end, 99_000),
        }
    }

    /// The next step whose time is `now` or before, taken off the script.
    fn due(&self, now: u64) -> Option<Step> {
        let mut steps = self.steps.borrow_mut();
        if steps.front().is_some_and(|(at, _)| *at <= now) {
            steps.pop_front().map(|(_, step)| step)
        } else {
            None
        }
    }
}

impl ProbeClock for Script {
    fn now_ms(&self) -> u64 {
        self.now.get()
    }

    fn pause(&self, ms: u64) {
        self.pauses.borrow_mut().push(ms);
        let now = self.now.get() + ms;
        self.now.set(now);
        while let Some(step) = self.due(now) {
            self.run(step);
        }
    }
}

/// A temporary state root.
fn state_root() -> TempDir {
    TempDir::new().expect("tempdir")
}

/// An id of an application.
fn instance_id() -> InstanceId {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport()
}

/// The answer to the probe's `Status`: the application [`A`] in `epoch`.
fn status_of(epoch: OwnerEpoch) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    status_with(epoch, instance_id())
}

/// The answer to the probe's `Status`: the application [`A`], its id `id`, in `epoch`.
fn status_with(
    epoch: OwnerEpoch,
    id: InstanceId,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert_eq!(request.operation().kind(), Kind::Status);
        let instance = RuntimeInstanceStatus::new(A, id, false, 0, false, false, false)
            .expect("instance status");
        let status = RuntimeControlPlaneStatus::new(epoch, vec![instance]).expect("the status");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// The answer to the open: the view [`VIEW`] of the surface `name` of `bytes` and `slot_bytes`,
/// its frames work's, at the cap.
fn opened(
    name: String,
    bytes: u64,
    slot_bytes: u64,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    opened_from(
        (name, bytes, slot_bytes),
        LiveViewSource::Work,
        "adb_screencap",
    )
}

/// The answer to the open of a device window: the surface `writer` holds, its frames a stream's.
fn window_of(
    writer: &SurfaceWriter,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    let surface = (
        writer.name().as_str().to_owned(),
        writer.size().total_bytes(),
        writer.size().slot_bytes(),
    );
    opened_from(surface, LiveViewSource::Stream, "scrcpy")
}

/// The answer to the open: the view [`VIEW`] of a surface (its name, its bytes and a slot's), its
/// frames from `source` by the backend named `backend`, at the cap.
fn opened_from(
    (name, bytes, slot_bytes): (String, u64, u64),
    source: LiveViewSource,
    backend: &'static str,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert_eq!(request.operation().kind(), Kind::OpenLiveView);
        let opened = LiveViewOpened {
            view_id: VIEW,
            surface: LiveViewSurface {
                name,
                bytes,
                slots: LIVE_VIEW_SLOTS,
                slot_bytes,
                header_bytes: 4_096,
                layout: LIVE_VIEW_LAYOUT.to_owned(),
            },
            source,
            // The backend's word, decoded by the contract's own type: this crate names no
            // backend type (the workspace guard on client device authority).
            capture_backend: serde_json::from_value(json!(backend))
                .expect("a capture backend word"),
            fps_cap: CAP,
            fps_cap_reason: LiveViewFpsCapReason::Requested,
            expires_at_unix_ms: 7_000,
            phone_unchecked: false,
        };
        ScriptedAnswer::completed(
            request,
            RuntimeResult::LiveViewOpened {
                opened: Box::new(opened),
            },
        )
    }
}

/// The answer to the open of the surface `writer` holds.
fn opened_of(
    writer: &SurfaceWriter,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    opened(
        writer.name().as_str().to_owned(),
        writer.size().total_bytes(),
        writer.size().slot_bytes(),
    )
}

/// The answer to a renewal of [`VIEW`].
fn renewed(request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(
            request.operation(),
            RuntimeOperation::RenewLiveView { view_id: VIEW }
        ),
        "a renewal of the view: {:?}",
        request.operation()
    );
    ScriptedAnswer::completed(
        request,
        RuntimeResult::LiveViewRenewed {
            renewed: LiveViewRenewed {
                view_id: VIEW,
                expires_at_unix_ms: 13_000,
            },
        },
    )
}

/// The Runtime's own read of [`VIEW`]: `state` with `pause`, `delivered` frames.
fn view_of(
    state: LiveViewState,
    pause: Option<LiveViewPause>,
    delivered: u64,
) -> LiveViewStatusEntry {
    LiveViewStatusEntry {
        view_id: VIEW,
        instance_alias: A.to_owned(),
        state,
        pause,
        end: None,
        until_unix_ms: None,
        fps_cap: CAP,
        fps_cap_reason: LiveViewFpsCapReason::Requested,
        frames_delivered: delivered,
        frames_dropped: 0,
        last_frame_age_ms: Some(250),
    }
}

/// The answer to the probe's `LiveViewStatus` of [`VIEW`]: `entry`.
fn view_read(
    entry: LiveViewStatusEntry,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(
                request.operation(),
                RuntimeOperation::LiveViewStatus {
                    view_id: Some(VIEW)
                }
            ),
            "a read of the view: {:?}",
            request.operation()
        );
        ScriptedAnswer::completed(
            request,
            RuntimeResult::LiveViewStatusRead {
                status: LiveViewStatusRead { views: vec![entry] },
            },
        )
    }
}

/// The answer to the close of [`VIEW`]: `delivered` frames written, `dropped` left out.
fn closed(
    delivered: u64,
    dropped: u64,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(
                request.operation(),
                RuntimeOperation::CloseLiveView { view_id: VIEW }
            ),
            "a close of the view: {:?}",
            request.operation()
        );
        ScriptedAnswer::completed(
            request,
            RuntimeResult::LiveViewClosed {
                closed: LiveViewClosed {
                    view_id: VIEW,
                    frames_delivered: delivered,
                    frames_dropped: dropped,
                },
            },
        )
    }
}

/// The Runtime's refusal of the open with its own `code` (Denied, `invalid_request`). The code is
/// relayed by its spelling, as the Runtime's receipt carries it.
fn refused(code: &'static str) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert_eq!(request.operation().kind(), Kind::OpenLiveView);
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(Outcome::relayed(code)),
        )
    }
}

/// The probe of [`A`] on a connection of its own to the Runtime of `state`, by `script`'s clock.
fn probed(state: &Path, script: &Script, asked: Asked) -> Result<Map<String, Value>, Failure> {
    let client = RuntimeClient::connect(front::config(Front::Actinglab(Initiator::LabCli), state))
        .expect("connect to the scripted Runtime");
    live_view_probe::probe(&client, A, asked, script)
}

/// The kind of each request the connection received, its handshake included.
fn kinds(record: &ScriptedConnectionRecord) -> Vec<Kind> {
    record
        .requests
        .iter()
        .map(|request| request.operation().kind())
        .collect()
}

/// The handshake, then `then`.
fn wire(then: &[Kind]) -> Vec<Kind> {
    HANDSHAKE.iter().chain(then).copied().collect()
}

/// The one scripted connection of `record`, and nothing beyond it.
fn one(record: &ScriptedRecord) -> &ScriptedConnectionRecord {
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [connection] = &record.connections[..] else {
        panic!("one connection, not {}", record.connections.len());
    };
    connection
}

/// An outcome as its envelope.
fn envelope(outcome: &Outcome) -> Value {
    cli_line::outcome_value(outcome, Detail::Full)
}

/// One refused call of p6: its parameters, the refusal's `argument` and `argument_problem`, and
/// the range it names when it names one.
type Case = (Value, &'static str, &'static str, Option<(u64, u64)>);

#[test]
fn probe_p1_a_live_view_answers_its_frames_and_renews_reads_and_closes_it() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let bytes = surface.size().total_bytes();
    let answer_open = opened_of(&surface);
    // Ten frames, one each 500 ms from 100 ms: the first six 32 × 18 of A, the last four 18 × 32 of
    // B; the heartbeat moves each 250 ms.
    let mut steps = (0..10_u64)
        .map(|index| {
            let (width, height, alias) = if index < 6 { (32, 18, A) } else { (18, 32, B) };
            (
                100 + index * 500,
                Step::Frame {
                    width,
                    height,
                    alias,
                },
            )
        })
        .collect::<Vec<_>>();
    steps.extend(
        (1..=20_u64).map(|beat| (beat * 250, Step::Heartbeat(FIRST_HEARTBEAT + beat * 250))),
    );
    let script = Script::new(Some(surface), steps);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(renewed)
                .request(renewed)
                .request(view_read(view_of(LiveViewState::Live, None, 10)))
                .request(closed(10, 0)),
        ]
    });

    let asked = Asked {
        seconds: 5,
        max_fps: Some(CAP),
        edge: Some(LiveViewEdge::Scaled { max_edge: 640 }),
        window: false,
    };
    let answer = probed(temp.path(), &script, asked).expect("the probe's answer");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(
        kinds(connection),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::RenewLiveView,
            Kind::RenewLiveView,
            Kind::LiveViewStatus,
            Kind::CloseLiveView,
        ])
    );
    // The open asked the rate and the edge given and the default lease, renewed each third of it.
    let RuntimeOperation::OpenLiveView {
        instance_alias,
        request,
    } = connection.requests[3].operation()
    else {
        panic!("the open: {:?}", connection.requests[3].operation());
    };
    assert_eq!(instance_alias, A);
    assert_eq!(request.window_for, None);
    assert_eq!(
        (request.edge, request.max_fps, request.ttl_ms),
        (LiveViewEdge::Scaled { max_edge: 640 }, CAP, 6_000)
    );
    assert_eq!(RENEW_EVERY_MS, 2_000);

    let answer = Value::Object(answer);
    let expected = json!({
        "instance": A,
        "view_id": VIEW,
        "read_ms": 5_000,
        "frames_seen": 10,
        "fps_milli": 2_000,
        "sizes": [
            {"width": 18, "height": 32, "device_width": 36, "device_height": 64, "frames": 4},
            {"width": 32, "height": 18, "device_width": 64, "device_height": 36, "frames": 6},
        ],
        "session_aliases": [A, B],
        "states": [{"state": "live", "ms": 5_000}],
        "fps_cap": CAP,
        "fps_cap_reason": "requested",
        "source": "work",
        "capture_backend": "adb_screencap",
        "frames_delivered": 10,
        "frames_dropped": 0,
        "heartbeat_max_gap_ms": 250,
        "torn_reads": 0,
        "surface_bytes": bytes,
        "renewals": 2,
        "view": serde_json::to_value(view_of(LiveViewState::Live, None, 10))
            .expect("the view as JSON"),
    });
    assert_eq!(answer, expected, "{answer}");
    // A quarter of a frame's interval at the cap between two reads: 500 pauses of 10 ms, never 0.
    let pauses = script.pauses.borrow();
    assert_eq!(pauses.len(), 500);
    assert!(pauses.iter().all(|pause| *pause == BEAT), "{pauses:?}");
    assert_eq!(live_view_probe::beat_ms(CAP), BEAT);
    assert_eq!(live_view_probe::beat_ms(0), live_view_probe::MAX_BEAT_MS);
}

#[test]
fn probe_p2_a_paused_view_answers_its_pause_word_and_no_frame_and_is_no_failure() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = opened_of(&surface);
    // At 400 ms the view pauses: no stream and no work.
    let paused = status(ViewState::Paused {
        pause: PauseWord::BackendNotStreaming,
        until_unix_ms: None,
    });
    let script = Script::new(Some(surface), vec![(400, Step::Status(paused))]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open)
                .request(view_read(view_of(
                    LiveViewState::Paused,
                    Some(LiveViewPause::BackendNotStreaming),
                    0,
                )))
                .request(closed(0, 0)),
        ]
    });

    let asked = Asked {
        seconds: 1,
        max_fps: None,
        edge: None,
        window: false,
    };
    let answer = probed(temp.path(), &script, asked).expect("a paused view is no failure");
    let record = runtime.finish();

    assert_eq!(
        kinds(one(&record)),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::LiveViewStatus,
            Kind::CloseLiveView,
        ])
    );
    // The request's own defaults: scaled 1280, 60 frames a second.
    let RuntimeOperation::OpenLiveView { request, .. } = one(&record).requests[3].operation()
    else {
        panic!("the open");
    };
    assert_eq!(
        (request.edge, request.max_fps),
        (LiveViewEdge::Scaled { max_edge: 1_280 }, 60)
    );
    assert_eq!(answer["frames_seen"], 0);
    assert_eq!(answer["fps_milli"], 0);
    assert_eq!(answer["sizes"], json!([]));
    assert_eq!(answer["session_aliases"], json!([]));
    assert_eq!(
        answer["states"],
        json!([
            {"state": "live", "ms": 400},
            {"state": "paused", "pause": "backend_not_streaming", "ms": 600},
        ])
    );
    assert_eq!(answer["read_ms"], 1_000);
    assert_eq!(answer["renewals"], 0);
    assert!(answer.get("end").is_none(), "{answer:?}");
}

#[test]
fn probe_p3_an_open_the_runtime_refuses_fails_with_its_code_and_nothing_is_closed() {
    let temp = state_root();
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(refused("live_view_streams_exhausted")),
        ]
    });

    let asked = Asked {
        seconds: 5,
        max_fps: None,
        edge: None,
        window: false,
    };
    let failure = probed(temp.path(), &script, asked).expect_err("the open is refused");
    let record = runtime.finish();

    assert_eq!(
        kinds(one(&record)),
        wire(&[Kind::Status, Kind::OpenLiveView])
    );
    assert_eq!(
        envelope(&failure.outcome)["code"],
        "live_view_streams_exhausted"
    );
    assert!(failure.answer.is_none(), "{:?}", failure.answer);
    assert!(script.pauses.borrow().is_empty(), "nothing was read");
}

#[test]
fn probe_p4_a_surface_that_cannot_be_opened_names_its_step_and_code_and_the_view_is_closed() {
    let temp = state_root();
    let script = Script::new(None, Vec::new());
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(opened(NO_SECTION.to_owned(), 19_677_184, 6_557_696))
                .request(closed(0, 0)),
        ]
    });

    let asked = Asked {
        seconds: 5,
        max_fps: None,
        edge: None,
        window: false,
    };
    let failure = probed(temp.path(), &script, asked).expect_err("no section of that name");
    let record = runtime.finish();

    assert_eq!(
        kinds(one(&record)),
        wire(&[Kind::Status, Kind::OpenLiveView, Kind::CloseLiveView])
    );
    let outcome = envelope(&failure.outcome);
    assert_eq!(
        outcome["code"], "lab_live_view_surface_unreadable",
        "{outcome}"
    );
    assert_eq!(
        outcome["values"]["live_view_probe_step"], "open_file_mapping",
        "{outcome}"
    );
    assert_eq!(outcome["values"]["alias"], A, "{outcome}");
    assert!(
        outcome["values"]["os_error"]
            .as_u64()
            .is_some_and(|code| code > 0),
        "the system's code: {outcome}"
    );
    assert_eq!(
        failure.answer.map(Value::Object),
        Some(json!({
            "instance": A,
            "view_id": VIEW,
            "closed": {"frames_delivered": 0, "frames_dropped": 0},
        }))
    );
    assert!(script.pauses.borrow().is_empty(), "nothing was read");
}

#[test]
fn probe_p5_a_view_that_ends_during_the_read_is_answered_with_its_end_and_not_closed() {
    let temp = state_root();
    let surface = writer(ViewState::Live);
    let answer_open = opened_of(&surface);
    let steps = vec![
        (
            100,
            Step::Frame {
                width: 32,
                height: 18,
                alias: A,
            },
        ),
        (
            200,
            Step::Frame {
                width: 32,
                height: 18,
                alias: A,
            },
        ),
        (300, Step::End(EndWord::Expired)),
    ];
    let script = Script::new(Some(surface), steps);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of(epoch))
                .request(answer_open),
        ]
    });

    let asked = Asked {
        seconds: 5,
        max_fps: None,
        edge: None,
        window: false,
    };
    let answer = probed(temp.path(), &script, asked).expect("an ended view is answered");
    let record = runtime.finish();

    // Neither renewed nor read nor closed after its end.
    assert_eq!(
        kinds(one(&record)),
        wire(&[Kind::Status, Kind::OpenLiveView])
    );
    assert_eq!(answer["end"], "expired");
    assert_eq!(
        answer["states"],
        json!([
            {"state": "live", "ms": 300},
            {"state": "ended", "end": "expired", "ms": 0},
        ])
    );
    assert_eq!(answer["read_ms"], 300);
    assert_eq!(answer["frames_seen"], 2);
    // The counts are the surface's as read last: no close answered any.
    assert_eq!(
        (&answer["frames_delivered"], &answer["frames_dropped"]),
        (&json!(2), &json!(0))
    );
    assert_eq!(answer["heartbeat_max_gap_ms"], 300);
    assert!(answer.get("view").is_none(), "{answer:?}");
    assert_eq!(answer["renewals"], 0);
}

#[test]
fn probe_p6_parameters_out_of_range_are_refused_before_the_runtime_and_the_tool_is_named() {
    let table = operation_table().expect("the operation table");
    let row = table.operation(ROW).expect("the row live-view probe");
    assert_eq!(row.mcp_tool(), "ac_live_view_probe");
    assert_eq!(row.module, OperationModule::Debugging);
    assert_eq!(row.entries, [Entry::Lab]);
    assert!(!row.writes && !row.irreversible, "a read");
    assert!(core_ops::serves(row), "the CLI module's code serves it");
    assert_eq!(
        row.requests,
        [
            Kind::Status,
            Kind::OpenLiveView,
            Kind::RenewLiveView,
            Kind::LiveViewStatus,
            Kind::CloseLiveView,
        ]
    );

    let temp = state_root();
    let runtime = ScriptedRuntime::start(temp.path(), |_| Vec::new());
    let state = temp.path().to_path_buf();
    let place = || Place {
        state_root: Ok(state.clone()),
        root: None,
    };
    let caller = Caller {
        place: &place,
        unlocated: "no state root",
        connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
        budget: None,
        cursor: CursorBinding::fresh(),
    };
    let cases: [Case; 9] = [
        (
            json!({"instance": A, "seconds": 0}),
            "--seconds",
            "out_of_range",
            Some((1, 30)),
        ),
        (
            json!({"instance": A, "seconds": 31}),
            "--seconds",
            "out_of_range",
            Some((1, 30)),
        ),
        (
            json!({"instance": A, "seconds": "five"}),
            "--seconds",
            "wrong_type",
            None,
        ),
        (
            json!({"instance": A, "max_fps": 0}),
            "--max-fps",
            "out_of_range",
            Some((1, 60)),
        ),
        (
            json!({"instance": A, "max_fps": 61}),
            "--max-fps",
            "out_of_range",
            Some((1, 60)),
        ),
        (
            json!({"instance": A, "edge": "319"}),
            "--edge",
            "out_of_range",
            Some((320, 1_280)),
        ),
        (
            json!({"instance": A, "edge": "1281"}),
            "--edge",
            "out_of_range",
            Some((320, 1_280)),
        ),
        (
            json!({"instance": A, "edge": "wide"}),
            "--edge",
            "not_recognised",
            None,
        ),
        (json!({"seconds": 5}), "<instance>", "required", None),
    ];
    for (params, argument, problem, range) in cases {
        let Value::Object(params) = params else {
            panic!("the parameters are an object");
        };
        let exit = core_ops::answer(row, &params, &caller);
        let line = exit.line.expect("the row's line");
        let outcome = &line["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{params:?}: {line}"
        );
        assert_eq!(
            outcome["values"]["argument"], argument,
            "{params:?}: {line}"
        );
        assert_eq!(
            outcome["values"]["argument_problem"], problem,
            "{params:?}: {line}"
        );
        if let Some((minimum, maximum)) = range {
            assert_eq!(
                (
                    &outcome["values"]["range_min"],
                    &outcome["values"]["range_max"]
                ),
                (&json!(minimum), &json!(maximum)),
                "{params:?}: {line}"
            );
        }
        assert_ne!(exit.code, 0, "{params:?}: {line}");
    }
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "no connection reached the Runtime"
    );
}

#[test]
fn probe_p7_the_probes_code_names_no_file_no_image_and_no_pixel() {
    let source = include_str!("live_view_probe.rs");
    let control = [
        include_str!("live_view_probe/control.rs"),
        include_str!("live_view_probe/control/video.rs"),
    ]
    .concat();
    for forbidden in [
        "std::fs",
        "fs::",
        "File::",
        "image::",
        "png",
        "jpeg",
        "jpg",
        "read_latest(",
        ".pixels",
        "println!",
        "eprintln!",
        "write_all",
        "log::",
        "tracing::",
    ] {
        assert!(
            !source.contains(forbidden) && !control.contains(forbidden),
            "the probe's code names {forbidden}"
        );
    }
    assert!(
        source.contains("read_latest_meta()"),
        "the probe reads the latest frame's members only"
    );
}

#[test]
fn probe_p8_a_window_asks_for_the_application_by_its_id_and_the_answer_says_so() {
    let temp = state_root();
    let id = instance_id();
    let surface = writer(ViewState::Live);
    let answer_open = window_of(&surface);
    let frame = Step::Frame {
        width: 32,
        height: 18,
        alias: A,
    };
    let script = Script::new(Some(surface), vec![(100, frame)]);
    let runtime = ScriptedRuntime::start(temp.path(), move |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_with(epoch, id))
                .request(answer_open)
                .request(view_read(view_of(LiveViewState::Live, None, 1)))
                .request(closed(1, 0)),
        ]
    });

    let asked = Asked {
        seconds: 1,
        max_fps: None,
        edge: None,
        window: true,
    };
    let answer = probed(temp.path(), &script, asked).expect("the window's answer");
    let record = runtime.finish();

    let connection = one(&record);
    assert_eq!(
        kinds(connection),
        wire(&[
            Kind::Status,
            Kind::OpenLiveView,
            Kind::LiveViewStatus,
            Kind::CloseLiveView,
        ])
    );
    let RuntimeOperation::OpenLiveView { request, .. } = connection.requests[3].operation() else {
        panic!("the open: {:?}", connection.requests[3].operation());
    };
    assert_eq!(request.window_for, Some(id));
    assert_eq!(request.edge, LiveViewEdge::Scaled { max_edge: 1_280 });
    assert_eq!(answer["window"], true);
    assert_eq!(
        (&answer["source"], &answer["capture_backend"]),
        (&json!("stream"), &json!("scrcpy"))
    );
    assert_eq!(
        (&answer["frames_seen"], &answer["frames_delivered"]),
        (&json!(1), &json!(1))
    );
}
