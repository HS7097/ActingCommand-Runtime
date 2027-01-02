// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #531 (since 0.12.205; `ledger` 22; contracts/performance-timing-signals.md, "The parts of
// an acquisition"): what a capture of an Android handset's stream of frames says of its own parts,
// and where each number comes from. Over S2c's scripted adb and scripted threads (`super`), on the
// stage's time in milliseconds; no clock is read and nothing sleeps. A frame is 350 ms on its way,
// and is told from another by its shade. No device is reached; the serial is a neutral fake.

use super::super::{ADB, ms, serial};
use super::{
    Script, Stage, after, close, host, newer_than, shade, shots, staged, steady, streaming,
};
use crate::capture::inputbridge::clock::InputBridgePhoneClock;
use crate::capture::inputbridge::frame::InputBridgeFrameFormat;
use crate::capture::inputbridge::stream::{AcipbFrameStream, InputBridgeStreamHost};
use crate::capture::inputbridge::{InputBridgeLauncher, InputBridgeSource};
use crate::capture::selected_explicit_primed;
use crate::{
    CaptureBackend, CaptureBackendChoice, CaptureBackendName, DeviceResourceCloseOutcome,
    FrameMemoryBudget, acipb_capture_backend,
};
use actingcommand_contract::CaptureTiming;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The timing of a stream's frame on a stage whose time stands still while it is decoded.
fn told(frame_age_us: u64, stream_first_frame_us: Option<u64>) -> Option<CaptureTiming> {
    Some(CaptureTiming {
        frame_age_us: Some(frame_age_us),
        stream_first_frame_us,
        decode_us: Some(0),
        ..CaptureTiming::default()
    })
}

/// The age is counted from when the picture was taken, as the clock tells it, to when the frame is
/// given: of the frame taken at 600 and whole at 950, 354.06 ms (the touch asked at 0 was answered
/// with the phone's time of 4, so the clock tells 595.94; its way alone would be 0). The frame
/// taken at 800 is 404.08 ms old when it is given at 1200, and 50 ms more when it is given again at
/// 1250, though nothing came since. The stream's start, its adb's at 0 to its first whole frame at
/// 950, is on the first frame it gives and on no other.
#[test]
fn ct_acipb_1_the_age_is_from_the_picture_to_the_giving_and_the_start_is_on_the_first_frame() {
    let frames = [(600, 950, 1), (800, 1_150, 2), (1_000, 1_350, 3)];
    let (stage, mut stream) = streaming(vec![Script::giving(shots(&frames))]);
    stage.touched(0);
    let first = stream.capture().expect("the first frame");
    assert_eq!((shade(&first), stage.time()), (1, ms(950)));
    assert_eq!(first.capture_acquire_us(), Some(950_000));
    assert_eq!(first.capture_timing(), told(354_059, Some(950_000)));

    for (asked, age) in [(1_200, 404_079), (1_250, 454_079)] {
        stage.pass_until(asked);
        let frame = stream.capture().expect("the newest frame");
        assert_eq!((shade(&frame), stage.time()), (2, ms(asked)));
        assert_eq!(frame.capture_acquire_us(), Some(0));
        assert_eq!(frame.capture_timing(), told(age, None), "{asked}");
    }
    assert_eq!(stage.launches(), 1, "one adb for all of it");
}

/// The start told is that of the stream that gave the frame: of two adbs, the first ended at 500
/// without a frame, the second's, from 500 to its first whole frame at 1450, and not the capture's
/// 1450 ms. The open takes the stream's first frame; when an input at 1500 leaves that one out, the
/// start is told on the frame given instead of it, and on none after that. Without a touch the
/// clock tells a frame's time by the stream's start alone, 600 ms early here, so the age it gives is
/// that much too great and never too small: 950.12 ms of a frame taken 350 ms ago.
#[test]
fn ct_acipb_2_the_open_gives_up_its_frame_and_its_streams_start_is_still_told() {
    let (stage, source) = staged(vec![
        Some(Script::giving(Vec::new()).ending(500)),
        Some(Script::giving(steady(1_100, 4_000, Duration::ZERO))),
    ]);
    let backend =
        acipb_capture_backend(source).on(Arc::clone(&stage) as Arc<dyn InputBridgeStreamHost>);
    let memory = FrameMemoryBudget::new(|| Ok(1 << 20));
    let mut capture = selected_explicit_primed(
        CaptureBackendChoice::Acipb,
        CaptureBackendName::Acipb,
        Box::new(backend),
        Some(&memory),
    )
    .expect("the open's frame");
    assert_eq!((stage.launches(), stage.time()), (2, ms(1_450)));

    stage.pass_until(1_500);
    let frame = capture
        .capture_fresh(after(1_500))
        .expect("of after the input");
    assert_eq!((shade(&frame), stage.time()), (7, ms(2_650)));
    assert_eq!(frame.capture_acquire_us(), Some(1_150_000));
    assert_eq!(frame.capture_timing(), told(950_120, Some(950_000)));

    let next = capture
        .capture_fresh(newer_than(&frame))
        .expect("the next frame");
    assert_eq!((shade(&next), stage.time()), (8, ms(2_850)));
    assert_eq!(next.capture_timing(), told(950_140, None));
}

/// The decoding is what the host's clock went on by between its start and its end and nothing of the
/// wait before it: on a clock that goes on by 1 ms each time it is read, one reading after the other,
/// 1 ms, while the capture takes the 950 ms to the frame and more. A copy of the frame says the same,
/// and a frame no capture took says nothing.
#[test]
fn ct_acipb_3_the_decoding_is_timed_alone_and_a_copy_keeps_the_timing() {
    let time = Arc::new(AtomicU64::new(0));
    let read = Arc::clone(&time);
    let clock = Arc::new(InputBridgePhoneClock::on(Box::new(move || {
        host(Duration::from_nanos(
            read.fetch_add(1_000_000, Ordering::AcqRel),
        ))
    })));
    let stage = Arc::new(Stage {
        time,
        clock: Arc::clone(&clock),
        scripts: Mutex::new(vec![Some(Script::giving(shots(&[(600, 950, 1)])))].into()),
        launched: Mutex::default(),
        running: Mutex::default(),
    });
    let source = InputBridgeSource::new(ADB, serial())
        .with_launcher(Arc::clone(&stage) as Arc<dyn InputBridgeLauncher>)
        .with_clock(clock);
    let mut stream = AcipbFrameStream::new(source, InputBridgeFrameFormat::Png)
        .on(Arc::clone(&stage) as Arc<dyn InputBridgeStreamHost>);
    let frame = stream.capture().expect("the first frame");
    let timing = frame.capture_timing().expect("a timing");
    assert_eq!(timing.decode_us, Some(1_000));
    assert!(frame.capture_acquire_us() > Some(940_000));

    let copy = frame.try_clone().expect("a copy");
    assert_eq!(copy.capture_timing(), Some(timing));
    let other = crate::Frame::from_png(
        frame.original_png.clone().expect("its picture"),
        CaptureBackendName::Acipb,
    )
    .expect("a frame of the same picture");
    assert_eq!(other.capture_timing(), None);
    assert_eq!(
        close(&mut stream),
        Ok(DeviceResourceCloseOutcome::confirmed(1))
    );
}
