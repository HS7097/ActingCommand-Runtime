// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 S2d (contracts/device-binding.md, "The ACIPB backends"; contracts/
// backend-open-observation.md, "ACIPB" and "Stream backends and frame freshness"): the stream of
// frames as the capture `acipb`, over S2c's scripted adb and scripted threads (`super`), on the
// stage's time in milliseconds; no clock is read and nothing sleeps. A frame taken every 200 ms is
// 350 ms on its way, and is told from another by its shade. No device is reached; the serial is a
// neutral fake.

use super::super::{SERIAL, ms, samples};
use super::{
    SIZE, Script, Stage, after, assert_reopened, bytes, cause, held, newer_than, phone, picture,
    shade, shots, staged, steady, step_of, streaming_within,
};
use crate::capture::inputbridge::stream::{
    AcipbFrameStream, InputBridgeStreamBounds, InputBridgeStreamHost,
};
use crate::capture::selected_explicit_primed;
use crate::codes::DeviceStage;
use crate::{
    AcipbProblem, CaptureBackend, CaptureBackendChoice, CaptureBackendName, CaptureExtent,
    CaptureFrameTransform, CaptureGeometry, CaptureGeometryObservation, CaptureGeometrySource,
    CaptureRotation, CaptureRotationObservation, CaptureRotationSource, DeviceCloseAuthority,
    DeviceError, DeviceResourceCloseOutcome, Frame, FrameMemoryBudget, SelectedCaptureBackend,
    StreamCaptureCode, acipb_capture_backend,
};
use actingcommand_contract::{ACIPB_BACKEND, BackendObservationStatus};
use std::sync::Arc;
use std::time::Duration;

/// The capture `acipb` on a stage whose children do what `scripts` say, in turn.
fn wired(scripts: Vec<Option<Script>>) -> (Arc<Stage>, AcipbFrameStream) {
    let (stage, source) = staged(scripts);
    let host = Arc::clone(&stage) as Arc<dyn InputBridgeStreamHost>;
    (stage, acipb_capture_backend(source).on(host))
}

/// The same opened as an instance's choice of it is: the open takes one frame, and the first capture
/// gives that one.
fn opened(scripts: Vec<Option<Script>>) -> (Arc<Stage>, SelectedCaptureBackend) {
    let (stage, backend) = wired(scripts);
    let memory = FrameMemoryBudget::new(|| Ok(1 << 20));
    let selected = selected_explicit_primed(
        CaptureBackendChoice::Acipb,
        CaptureBackendName::Acipb,
        Box::new(backend),
        Some(&memory),
    )
    .expect("the open's frame");
    (stage, selected)
}

/// The geometry of `frame`, whose header gives `size` and `rotation`.
fn of_header(
    frame: &Frame,
    size: (u32, u32),
    rotation: CaptureRotation,
) -> CaptureGeometryObservation {
    CaptureGeometryObservation::Observed(CaptureGeometry {
        backend: CaptureBackendName::Acipb,
        source: CaptureGeometrySource::AcipbFrameHeader,
        logical_display_extent: CaptureExtent::new(size.0, size.1).expect("an extent"),
        rotation: CaptureRotationObservation::Observed {
            rotation,
            source: CaptureRotationSource::FrameHeader,
        },
        sampled_at: frame.captured_at,
        frame_transform: Some(CaptureFrameTransform::Identity),
        safe_insets: None,
    })
}

/// The capture opens with its stream's first frame, which its open's report names and its first
/// capture gives; the next is another frame of the same stream, and the close ends that stream and
/// confirms it. One adb is started for all of it, by the one command pinned here word for word. Each
/// frame's geometry is its own header's, and the display's is that of the frame given last: a screen
/// that turned is followed with nothing asked of the phone.
#[test]
fn s2d_1_the_capture_opens_takes_and_closes_on_one_stream_its_geometry_each_frames_header() {
    let turned = (3, 4);
    let mut pieces = shots(&[(600, 950, 1)]);
    pieces.push((
        ms(1_350),
        bytes(phone(ms(1_000)), turned, 0, &picture(2, turned)),
    ));
    let (stage, mut capture) = opened(vec![Some(Script::giving(pieces))]);
    assert_eq!(stage.time(), ms(950));
    let report = capture.open_report();
    assert_eq!(report.requested, ACIPB_BACKEND);
    assert_eq!(report.selected.as_deref(), Some(ACIPB_BACKEND));
    for status in [report.status, report.connection, report.capture_check] {
        assert_eq!(status, BackendObservationStatus::Passed);
    }
    assert_eq!(
        (report.frame_width, report.frame_height),
        (Some(SIZE.0), Some(SIZE.1))
    );

    let first = capture.capture().expect("the open's frame");
    assert_eq!((shade(&first), stage.time()), (1, ms(950)));
    assert_eq!(first.backend_name, CaptureBackendName::Acipb);
    assert_eq!(first.original_png, Some(picture(1, SIZE)));
    assert_eq!(
        first.geometry,
        of_header(&first, SIZE, CaptureRotation::R90)
    );
    let observed = capture.observe_geometry(samples::unreached_deadline());
    assert_eq!(observed, Ok(first.geometry.clone()));

    stage.pass_until(1_360);
    let second = capture.capture().expect("the turned screen's frame");
    assert_eq!((shade(&second), stage.time()), (2, ms(1_360)));
    assert_eq!((second.width, second.height), turned);
    assert_eq!(
        second.geometry,
        of_header(&second, turned, CaptureRotation::R0)
    );
    let observed = capture.observe_geometry(samples::unreached_deadline());
    assert_eq!(observed, Ok(second.geometry.clone()));

    assert_eq!(stage.ended_by_runtime(0), None);
    assert_eq!(
        capture.close_once(DeviceCloseAuthority::LocalOnly),
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    );
    assert_eq!(stage.ended_by_runtime(0), Some(ms(1_360)));
    let launched = held(&stage.launched);
    let [only] = launched.as_slice() else {
        panic!("one adb: {}", launched.len());
    };
    assert_eq!(
        only.arguments,
        [
            "-s",
            SERIAL,
            "exec-out",
            "/system/bin/inputbridge-ctl display-stream --stream --frames 3000 --fps 5 --format png 2>/dev/null",
        ]
    );
}

/// The lower bound a caller gives reaches the stream through what the open wrapped it in: after an
/// input at 1500 neither the open's frame nor one of the next five is given, but the one taken at
/// 2300 (the stream, started at 500, tells its first frame's time 600 ms early), and who names that
/// frame's number gets the next. What the open met is told though its frame is given up: the first
/// adb ended without a frame, and the report of the stream started after it is on the frame given;
/// on a capture that fails it stands before the capture's own.
#[test]
fn s2d_2_a_callers_floor_reaches_the_stream_and_what_the_open_met_is_still_told() {
    let ended = || Some(Script::giving(Vec::new()).ending(500));
    let (stage, mut capture) = opened(vec![
        ended(),
        Some(Script::giving(steady(1_100, 4_000, Duration::ZERO))),
    ]);
    assert_eq!((stage.launches(), stage.time()), (2, ms(1_450)));
    stage.pass_until(1_500);
    let frame = capture
        .capture_fresh(after(1_500))
        .expect("of after the input");
    assert_eq!((shade(&frame), stage.time()), (7, ms(2_650)));
    assert_reopened(
        &frame.backend_open_observations,
        true,
        true,
        &["stream_reopened broken"],
    );
    let next = capture
        .capture_fresh(newer_than(&frame))
        .expect("the next frame");
    assert_eq!((shade(&next), stage.time()), (8, ms(2_850)));
    assert!(next.backend_open_observations.is_empty());

    let brief = Script::giving(shots(&[(1_100, 1_450, 1)])).ending(1_600);
    let (stage, mut capture) = opened(vec![ended(), Some(brief), None]);
    stage.pass_until(1_500);
    let error = capture
        .capture_fresh(after(1_500))
        .expect_err("no third adb");
    assert_eq!(cause(&error), Some(AcipbProblem::AdbNotStarted));
    let [open, again] = error.backend_open_observations() else {
        panic!("both starts: {:?}", error.backend_open_observations());
    };
    let words = ["stream_reopened broken"];
    assert_reopened(std::slice::from_ref(open), true, true, &words);
    assert_reopened(std::slice::from_ref(again), false, false, &words);
}

/// The capture tells its frames' times by its own stream's start alone, and so gives no frame of
/// before an input, however late the module stamps a frame's header: at once, 300 ms or 900 ms after
/// its picture was taken. The input completes at 1100; the frame taken at 1000 arrives after it and
/// is passed over, as are those of 1200 to 1600, which the start alone cannot show to be of after
/// it; the one taken at 1800 is given, at 2150. That is why it is not given the clock the touch
/// tells: were it, a header stamped 300 ms late would have the frame taken at 1000 pass.
#[test]
fn s2d_3_on_the_streams_own_start_no_frame_of_before_an_input_is_given_however_late_its_stamp() {
    for late in [0, 300, 900].map(ms) {
        let (stage, mut capture) = opened(vec![Some(Script::giving(steady(600, 2_500, late)))]);
        stage.pass_until(1_100);
        let frame = capture
            .capture_fresh(after(1_100))
            .expect("of after the input");
        assert_eq!((shade(&frame), stage.time()), (7, ms(2_150)), "{late:?}");
        assert_eq!(stage.launches(), 1);
    }

    let (stage, mut capture) = opened(vec![Some(Script::giving(steady(600, 2_500, ms(300))))]);
    stage.pass_until(1_100);
    stage.touched(1_092);
    let let_through = capture
        .capture_fresh(after(1_100))
        .expect("taken for one of after the input");
    assert_eq!((shade(&let_through), stage.time()), (3, ms(1_350)));
}

/// One capture has 14 s, whatever its streams met. A first adb that gives nothing is ended at 10 s
/// and another started; that one has no 10 s of its own left: at 14 s the capture fails, no frame
/// new enough having come, at a step of its own that its record can name, with the report of the
/// second start on it, and the second adb is left to the close. A frame that comes just before is
/// given. On one stream whose frames began late and are all of before the input it is the same, the
/// 5 s a running stream has cut short; and a stream that ends at 14 s is followed by no other.
#[test]
fn s2d_4_a_capture_ends_at_its_own_limit_and_says_that_no_new_enough_frame_came() {
    let assert_out_of_time = |stage: &Stage, error: &DeviceError| {
        assert_eq!(stage.time(), ms(14_000));
        assert_eq!(
            error.stream_capture_code(),
            Some(StreamCaptureCode::CaptureFrameStale)
        );
        assert_eq!(cause(error), None);
        assert_eq!(step_of(error), Some("capture_acipb_stream_capture_wait"));
        let context = error.diagnostic_context().expect("what its record needs");
        assert_eq!(context.backend(), ACIPB_BACKEND);
        assert_eq!(
            context.operation(),
            DeviceStage::CaptureAcipbStreamRead.location()
        );
    };
    let silent = || Some(Script::giving(Vec::new()));
    let (stage, mut capture) = wired(vec![silent(), silent()]);
    let error = capture.capture().expect_err("no frame in time");
    assert_out_of_time(&stage, &error);
    assert_eq!(stage.ended_by_runtime(0), Some(ms(10_000)));
    assert_eq!((stage.launches(), stage.ended_by_runtime(1)), (2, None));
    assert_reopened(
        error.backend_open_observations(),
        false,
        false,
        &["stream_reopened stuck"],
    );

    let late = Script::giving(shots(&[(13_600, 13_950, 1)]));
    let (stage, mut capture) = wired(vec![silent(), Some(late)]);
    let frame = capture.capture().expect("a frame just in time");
    assert_eq!((shade(&frame), stage.time()), (1, ms(13_950)));

    let old = |count: u64| {
        let frames = (0..count)
            .map(|number| (9_000, 9_500 + 500 * number, 1))
            .collect::<Vec<_>>();
        Script::giving(shots(&frames))
    };
    let (stage, mut capture) = wired(vec![Some(old(12))]);
    let error = capture.capture_fresh(after(0)).expect_err("all old");
    assert_out_of_time(&stage, &error);
    assert_eq!((stage.launches(), stage.ended_by_runtime(0)), (1, None));
    assert!(error.backend_open_observations().is_empty());

    let nine = InputBridgeStreamBounds {
        frames: 9,
        ..InputBridgeStreamBounds::runtime()
    };
    let (stage, mut stream) = streaming_within(nine, vec![Some(old(9).ending(14_000))]);
    let error = stream.capture_fresh(after(0)).expect_err("all old");
    assert_out_of_time(&stage, &error);
    assert_eq!(stage.launches(), 1);
}
