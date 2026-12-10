// SPDX-License-Identifier: AGPL-3.0-only

// #517 LOOK (`contracts/lab-two-entries.md` §9.3, "A look"): the screen after a plain press, taken
// until it is still with no recording (`look_after`), through a fake Runtime (its
// captures and the caller's clock, `RecordFramePorts`): the fake's clock moves only by its waits
// and by the time a capture is scripted to take, and the tests read no clock. The look's defaults
// after a press: the first capture 100 ms after it, one every 200 ms, still after 300 ms unchanged,
// at most 3000 ms.
// - `look_517_a_screen_still_from_its_second_frame_is_still`: one other screen, then the same
//   screen three times: still at the fourth capture, the first that started 300 ms after the first
//   of its run (at 300): `still` true, `waited_ms` 700, no more than the four captures' starts
//   allow, the last capture's PNG kept, no warning.
// - `look_517_a_screen_that_never_settles_is_taken_to_the_bound_and_warned`: screens that never
//   settle: exactly 1 + 3000 / 200 = 16 captures, `still` false, `waited_ms` 3100, the last
//   capture's PNG kept, and the warning `after_not_still`; a seventeenth capture would fail the
//   test.
// - `look_517_without_still_ms_one_capture_is_taken_untested`: a press's look with `after_ms` 0
//   and `still_ms` 0 (both in the recording's ranges): no wait but the zero one, one capture,
//   `still` null, `waited_ms` 0, no warning.
// - `look_517_a_capture_that_fails_midway_keeps_the_last_taken`: the third capture fails: the
//   second's PNG is the look's, `unfinished` true, `still` null, and the capture's own error kept.
// - `look_517_a_bound_out_of_range_is_refused_before_anything`: `still_max_ms` 60001 and
//   `interval_ms` 19 are `validation_failed` `details{argument, reason: "range"}`, as the
//   recording refuses them, nothing waited for or captured.
// Frames are synthetic 160x90 screens of one colour; no Runtime, no device; nothing sleeps.

use crate::{
    AfterCapture, AttachFrameRequest, CapturedFrame, LookTaken, RecordFramePorts, look_after,
    look_warnings,
};
use actingcommand_contract::{LabError, LabResult};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use serde_json::json;
use std::collections::VecDeque;
use std::time::Duration;

const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
/// Two screens that differ by the frame-change measure.
const FIRST: [u8; 3] = [200, 40, 40];
const SETTLED: [u8; 3] = [40, 200, 40];

/// The PNG of a screen of one colour.
fn screen(color: [u8; 3]) -> Vec<u8> {
    let pixels = (0..WIDTH * HEIGHT).flat_map(|_| color).collect::<Vec<_>>();
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

/// The look's defaults after a press (the ruling of #517 LOOK: 100, 200, 300, 3000).
fn after_press() -> AfterCapture {
    AfterCapture {
        after_ms: 100,
        interval_ms: Some(200),
        still_ms: Some(300),
        still_max_ms: 3_000,
    }
}

/// The fake Runtime's captures and the caller's clock: the screens its captures take, in order
/// (`None`: the capture fails), the log of its waits and captures, and the clock, which moves only
/// by the waits.
struct Screens {
    shots: VecDeque<Option<[u8; 3]>>,
    log: Vec<String>,
    now: Duration,
}

impl Screens {
    fn of(shots: &[Option<[u8; 3]>]) -> Self {
        Self {
            shots: shots.iter().copied().collect(),
            log: Vec::new(),
            now: Duration::ZERO,
        }
    }
}

impl RecordFramePorts for Screens {
    fn wait(&mut self, duration: Duration) {
        self.now += duration;
        self.log.push(format!("wait {}", duration.as_millis()));
    }

    fn capture(&mut self) -> LabResult<CapturedFrame> {
        self.log.push("capture".to_owned());
        let shot = self
            .shots
            .pop_front()
            .expect("a capture the test did not script");
        let color = shot.ok_or_else(|| LabError::device("the fake Runtime's capture failed"))?;
        Ok(CapturedFrame {
            frame: AttachFrameRequest {
                png: screen(color),
                source: "lab_capture".to_owned(),
                runtime_artifact: None,
                capture_backend: None,
                freshness: None,
            },
            input_frame: None,
        })
    }

    fn elapsed(&mut self) -> Duration {
        self.now
    }
}

/// The log of a look whose first capture comes after `after_ms` and the others `interval_ms`
/// apart, `captures` in all.
fn look_log(after_ms: u64, captures: u64, interval_ms: u64) -> Vec<String> {
    let mut log = vec![format!("wait {after_ms}"), "capture".to_owned()];
    for _ in 1..captures {
        log.push(format!("wait {interval_ms}"));
        log.push("capture".to_owned());
    }
    log
}

fn looked(screens: &mut Screens, after: &AfterCapture) -> LookTaken {
    look_after(screens, after).unwrap_or_else(|error| {
        panic!(
            "the look: {}: {} {:?}",
            error.code, error.message, error.details
        )
    })
}

#[test]
fn look_517_a_screen_still_from_its_second_frame_is_still() {
    let mut screens = Screens::of(&[Some(FIRST), Some(SETTLED), Some(SETTLED), Some(SETTLED)]);
    let taken = looked(&mut screens, &after_press());
    // The captures start at 100, 300, 500 and 700. The run of the settled screen begins at 300: at
    // 500 it is 200 ms old, at 700 300 ms: still.
    assert_eq!(screens.log, look_log(100, 4, 200));
    assert!(screens.shots.is_empty(), "every scripted capture was taken");
    assert_eq!(
        serde_json::to_value(&taken.record).expect("the record"),
        json!({
            "after_ms": 100,
            "interval_ms": 200,
            "still_ms": 300,
            "still_max_ms": 3000,
            "still": true,
            "waited_ms": 700,
            "captures": 4,
            "kept": 3
        })
    );
    assert!(
        taken.record.waited_ms <= 100 + 3 * 200,
        "the look waited no longer than four captures' starts: {:?}",
        taken.record
    );
    assert_eq!(taken.png, screen(SETTLED), "the last capture is the look's");
    assert!(taken.stopped_by.is_none());
    assert!(
        look_warnings(&taken).is_empty(),
        "{:?}",
        look_warnings(&taken)
    );
}

#[test]
fn look_517_a_screen_that_never_settles_is_taken_to_the_bound_and_warned() {
    let captures = 1 + 3_000 / 200;
    let shots = (0..captures)
        .map(|index| Some(if index % 2 == 0 { FIRST } else { SETTLED }))
        .collect::<Vec<_>>();
    let last = shots.last().copied().flatten().expect("a last screen");
    let mut screens = Screens::of(&shots);
    let taken = looked(&mut screens, &after_press());
    // Exactly 1 + bound / interval captures, the bound reached and never passed.
    assert_eq!(screens.log, look_log(100, captures, 200));
    assert_eq!(taken.record.captures, 16);
    assert_eq!(taken.record.still, Some(false));
    assert_eq!(taken.record.waited_ms, 100 + 15 * 200);
    assert!(!taken.record.unfinished);
    assert_eq!(taken.png, screen(last), "the last capture is the look's");
    assert_eq!(look_warnings(&taken), ["after_not_still"]);
}

#[test]
fn look_517_without_still_ms_one_capture_is_taken_untested() {
    let mut screens = Screens::of(&[Some(SETTLED)]);
    let untested = AfterCapture {
        after_ms: 0,
        still_ms: Some(0),
        ..after_press()
    };
    let taken = looked(&mut screens, &untested);
    assert_eq!(screens.log, ["wait 0", "capture"]);
    assert_eq!(taken.record.captures, 1);
    assert_eq!(taken.record.still, None);
    assert_eq!(taken.record.waited_ms, 0);
    assert_eq!(taken.png, screen(SETTLED));
    assert!(look_warnings(&taken).is_empty());
}

#[test]
fn look_517_a_capture_that_fails_midway_keeps_the_last_taken() {
    let mut screens = Screens::of(&[Some(FIRST), Some(SETTLED), None]);
    let taken = looked(&mut screens, &after_press());
    assert_eq!(screens.log, look_log(100, 3, 200));
    assert_eq!(
        taken.png,
        screen(SETTLED),
        "the second capture is the look's"
    );
    assert_eq!(taken.record.captures, 2);
    assert_eq!(taken.record.still, None);
    assert!(taken.record.unfinished);
    let stopped = taken.stopped_by.expect("the capture's own error");
    assert_eq!(stopped.code, "device_error", "{}", stopped.message);
}

#[test]
fn look_517_a_bound_out_of_range_is_refused_before_anything() {
    for (after, argument) in [
        (
            AfterCapture {
                still_max_ms: 60_001,
                ..after_press()
            },
            "still_max_ms",
        ),
        (
            AfterCapture {
                interval_ms: Some(19),
                ..after_press()
            },
            "interval_ms",
        ),
    ] {
        let mut screens = Screens::of(&[]);
        let error = look_after(&mut screens, &after).expect_err("out of its range");
        assert_eq!(
            error.code, "validation_failed",
            "{argument}: {}",
            error.message
        );
        let details = error.details.expect("the refusal's details");
        assert_eq!(details["argument"], argument, "{details}");
        assert_eq!(details["reason"], "range", "{details}");
        assert!(screens.log.is_empty(), "{argument}: {:?}", screens.log);
    }
}
