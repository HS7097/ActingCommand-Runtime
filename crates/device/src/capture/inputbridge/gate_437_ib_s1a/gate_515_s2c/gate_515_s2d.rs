// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #515 S2d (contracts/device-binding.md, "The ACIPB backends"; contracts/
// backend-open-observation.md, "ACIPB" and "Stream backends and frame freshness"): the stream of
// frames as the capture `acipb`, over S2c's scripted adb and scripted threads (`super`), on the
// stage's time in milliseconds; no clock is read and nothing sleeps. A frame taken every 200 ms is
// 350 ms on its way, and is told from another by its shade. No device is reached; the serial is a
// neutral fake.

use super::super::{SERIAL, ms, samples};
use super::{
    SIZE, Script, Stage, after, assert_reopened, bytes, cause, close, held, newer_than, phone,
    picture, shade, shot, shots, staged, steady, step_of, streaming_within,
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
    DeviceError, DeviceResourceCloseOutcome, DeviceResourceKind, Frame, FrameMemoryBudget,
    SelectedCaptureBackend, StreamCaptureCode, acipb_capture_backend,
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

/// A plain screen's first two frames, then a dense screen's, as long on their way as measured on a
/// phone (430 ms and 1.5 to 2.2 s), nearly all of the difference their encoding: when each was
/// taken, encoded and whole here, and its shade.
const PLAIN_THEN_DENSE: [(u64, u64, u64, u8); 7] = [
    (600, 880, 1_030, 1),
    (800, 1_080, 1_230, 2),
    (1_200, 2_250, 2_700, 3),
    (1_700, 2_750, 3_240, 4),
    (2_200, 3_900, 4_360, 5),
    (2_700, 4_100, 4_600, 6),
    (3_200, 4_350, 4_700, 7),
];

/// A frame of before an input is held back because the module stamps a frame's header when it takes
/// the picture, however long that frame's encoding and way take: of a dense screen's frames after a
/// plain first one, those taken before the input arrive up to 2.1 s after it and are passed over, as
/// are those the stream's start alone cannot show to be of after it (it tells their times 600 ms
/// early), and the first it can is given when it arrives. `shots` stamps as the module was measured
/// to; were it made to stamp a header once its picture is encoded, this half would fail.
///
/// The other half is that failure, on the same frames stamped so: the first header is 280 ms late
/// and the dense ones a second and more, so the frame taken at 1200 is told as of 1370 and given
/// after an input that completed at 1250. The stream's own start is no help against that.
#[test]
fn s2d_3_a_frame_of_before_an_input_is_held_back_only_while_headers_are_stamped_when_it_is_taken() {
    let as_measured = PLAIN_THEN_DENSE.map(|(taken, _, arrives, shade)| (taken, arrives, shade));
    for (input, given, at) in [(1_250, 5, 4_360), (1_690, 6, 4_600), (2_250, 7, 4_700)] {
        let (stage, mut capture) = opened(vec![Some(Script::giving(shots(&as_measured)))]);
        stage.pass_until(input);
        let frame = capture
            .capture_fresh(after(input))
            .expect("of after the input");
        assert_eq!((shade(&frame), stage.time()), (given, ms(at)), "{input}");
        assert_eq!(stage.launches(), 1, "{input}");
    }

    let once_encoded = PLAIN_THEN_DENSE
        .iter()
        .map(|(_, encoded, arrives, shade)| (ms(*arrives), shot(ms(*encoded), *shade)))
        .collect();
    let (stage, mut capture) = opened(vec![Some(Script::giving(once_encoded))]);
    stage.pass_until(1_250);
    let let_through = capture
        .capture_fresh(after(1_250))
        .expect("taken for one of after the input");
    assert_eq!((shade(&let_through), stage.time()), (3, ms(2_700)));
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

/// On a busy machine the reader of adb's errors comes to its end 700 ms after its child was ended.
/// Of a stream ended idle at 10950 that is no failure: a capture asked after the reader's end
/// starts another stream at once, one asked before it when the reader is at its end, and the close
/// confirms; a close that ends the stream itself waits for the reader the same way. A reader that
/// never comes to its end is still the failure `not_ended`, 3 s after the capture was asked, and no
/// other stream is started.
#[test]
fn s2d_5_a_reader_late_to_its_end_fails_neither_the_capture_after_an_idle_stream_nor_the_close() {
    let ending = |errors_end: Option<Duration>| {
        Some(Script {
            errors_end,
            ..Script::giving(steady(600, 14_000, Duration::ZERO))
        })
    };
    let late = Some(ms(700));
    for (asked, started) in [(13_000, 13_000), (11_200, 11_650)] {
        let next = Script::giving(steady(started + 600, started + 2_000, Duration::ZERO));
        let (stage, mut capture) = wired(vec![ending(late), Some(next)]);
        capture.capture().expect("the first frame");
        stage.pass_until(asked);
        assert_eq!(stage.ended_by_runtime(0), Some(ms(10_950)));
        let frame = capture.capture().expect("of the next stream");
        assert_eq!(stage.time(), ms(started + 950), "{asked}");
        assert_reopened(
            &frame.backend_open_observations,
            true,
            true,
            &["stream_reopened idle"],
        );
        assert_eq!(
            close(&mut capture),
            Ok(DeviceResourceCloseOutcome::confirmed(1))
        );
    }

    let (stage, mut capture) = wired(vec![ending(late)]);
    capture.capture().expect("the first frame");
    assert_eq!(
        close(&mut capture),
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    );
    assert_eq!(stage.ended_by_runtime(0), Some(ms(950)));
    assert_eq!(stage.time(), ms(1_650));

    let (stage, mut capture) = wired(vec![ending(None)]);
    capture.capture().expect("the first frame");
    stage.pass_until(13_000);
    let error = capture.capture().expect_err("a reader reads on");
    assert_eq!(cause(&error), Some(AcipbProblem::NotEnded));
    let left = error
        .resource_close_causes()
        .iter()
        .map(|cause| cause.resource())
        .collect::<Vec<_>>();
    assert_eq!(left, [DeviceResourceKind::PipeReader]);
    assert_eq!((stage.launches(), stage.time()), (1, ms(16_000)));
    close(&mut capture).expect_err("not confirmed either");
}

/// A stream that took 3.4 s to its first picture tells every frame's time that much early, and a
/// dense screen's frames are 1540 ms on their way: after an input the first one shown to be of after
/// it comes 5440 ms later, past the 5 s a capture has for one. The capture has the time the stream
/// took to its first frame beside them, so each input on that stream is followed by its frame.
#[test]
fn s2d_6_a_stream_slow_to_start_still_gives_a_frame_after_every_input() {
    let frames = (0..30_u8)
        .map(|number| {
            let taken = 3_400 + 500 * u64::from(number);
            (taken, taken + 1_540, number + 1)
        })
        .collect::<Vec<_>>();
    let (stage, mut capture) = opened(vec![Some(Script::giving(shots(&frames)))]);
    assert_eq!(stage.time(), ms(4_940));
    for (input, given, at) in [(6_000, 14, 11_440), (12_000, 26, 17_440)] {
        stage.pass_until(input);
        let frame = capture
            .capture_fresh(after(input))
            .expect("of after the input");
        assert_eq!((shade(&frame), stage.time()), (given, ms(at)), "{input}");
    }
    assert_eq!(stage.launches(), 1);
}
