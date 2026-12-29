// SPDX-License-Identifier: AGPL-3.0-only

// The owner's direction of 12-20 (the 16:9 half of DA-5; the coordinator's rulings of 12-20 on
// recording on a scaled display; `contracts/lab-recording.md`, "A recording's size" and "Recording
// while playing"; `contracts/display-adapter.md` section 12): a recording on a display that is a
// pure scale of the base its header names, its device frames reduced to the base as they arrive
// and its presses taken in the recording's coordinates and sent in the device's.
// - `record_scaled_g1_a_frame_of_a_scaled_display_is_stored_reduced_to_the_base`: the first frame
//   of 1920x1080, 2560x1440, 1600x900 and 1334x750 is stored at 1280x720 with `scaled_from` its
//   device size, the recording takes 1280x720, the stored bytes are the bytes `observe
//   --with-frame` hands out of the same device frame (the frame gate's `lab_scene_on_base`,
//   encoded RGB8), and the display layout rule is asked once with the instance, the game, the base
//   and the device size; 2400x1080, 960x540 and 720x1280 are still `record_display_not_base`,
//   nothing asked or written.
// - `record_scaled_g2_a_recorded_press_takes_the_recordings_coordinates_and_sends_the_devices`:
//   on 1920x1080 `tap 640 360 --record` is recorded at (640, 360) and sent at (960, 540), (1279,
//   719) at (1919, 1079), (0, 0) at (0, 0), a swipe (100, 100) -> (200, 300) at (150, 150) ->
//   (300, 450); the answer's `sent_on_device` names them; every stored frame is 1280x720. On
//   1334x750 (22, 234) is sent at (23, 244) and (1279, 719) at (1333, 749). On the base size the
//   press is sent as recorded, the answer has no `sent_on_device`, no rule is asked, and a
//   recording that names no game records.
// - `record_scaled_g3_a_change_of_display_is_refused_by_the_device_size`: a recording begun on
//   1280x720 refuses a frame of 1920x1080 `record_frame_size_mismatch`, its details as before; one
//   begun on 1920x1080 refuses 2560x1440 and 1280x720 the same way, 1920x1080 expected, though
//   each reduces to the base; nothing is written.
// - `record_scaled_g4_the_captures_after_a_press_and_a_frame_file_hold_the_stored_bytes`: the three
//   captures after a press on 1920x1080 are stored at 1280x720 with `scaled_from`, and the bytes a
//   command writes as the frame's file (`record_stored_png`) are the stored frame's; on the base
//   size it writes the PNG as it is.
// - `record_scaled_g5_record_stop_writes_a_package_of_the_base`: a press recorded on 1920x1080 and
//   marked generates the package whose task's `coordinate_space` is 1280x720 and whose click is the
//   box of one pixel at the recorded point, in the base.
// - `record_scaled_g6_a_recording_without_a_base_size_reduces_nothing`: a recording whose header
//   names no base size stores a frame of 1920x1080 as it is, asks no rule, and is
//   `record_size_not_base` as before.
// - `record_scaled_g7_a_scaled_display_needs_the_recordings_game`: a recording that names no game
//   refuses the first frame of 1920x1080 `record_game_missing` (the frame check before a path sends
//   anything too, and a press before it is sent), nothing asked or written; a frame of 1280x720
//   records.
// - `record_scaled_g8_a_translation_or_an_unanswered_rule_refuses_the_first_frame`: the rule
//   answered as a translation refuses the first frame `display_map_unresolved`
//   (`translation_unsupported`), one that cannot be asked with its own code, a press before it is
//   sent too; a caller that asks no rule (`record_attach_frame`) refuses it; nothing is written.
// - `record_scaled_g9_the_question_before_a_recorded_operation_press`: `record_display_question`
//   asks nothing on the base size and names the question on 1920x1080.
// Frames are synthetic; no Runtime, no device; the fake Runtime's clock never moves and nothing
// sleeps; the session header is written as `record start` writes it.

use crate::recording::store::{lab_dir, old_record_path, recording_path};
use crate::{
    AfterCapture, AttachFrameOutcome, AttachFrameRequest, CapturedFrame, ClickEffect, ClickPlan,
    CommitClickRequest, DisplayQuestion, LAB_RECORD_MARK_SCHEMA, LabOcr, MarkFamily, MarkRequest,
    MarkSpec, OpaqueJson, PlanClickRequest, PlannedSwipe, PointPress, RECORDING_BASE_SIZE,
    RecordFramePorts, RecordPoint, RecordPressOutcome, RecordPressRequest, RecordRect, RecordSize,
    RecordStartOptions, RecordStopOptions, RecordingLock, client_translation_refused,
    lab_scene_on_base, record_attach_frame, record_attach_frame_judged,
    record_attach_frame_with_output, record_display_question, record_frame_check, record_mark,
    record_press, record_press_input, record_size_check, record_start, record_stop,
    record_stored_png, recordable_display,
};
use actingcommand_contract::{
    InputAction, InputFrameReference, LabError, LabErrorClass, LabResult,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition::Scene;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_scaled";
const TASK_ID: &str = "neutral_task";
const STARTED_AT: u64 = 1_700_000_000_000;
const GAME: &str = "neutral";
/// The base size, as a size.
const BASE: (u32, u32) = (1280, 720);
/// The label the frame checks name the frame they judge by.
const LABEL: &str = "the frame the path took";
const GRAY: [u8; 3] = [60, 60, 60];
const RED: [u8; 3] = [230, 20, 20];
const GREEN: [u8; 3] = [20, 230, 20];
/// Each screen's square on the base, a colour mark's region.
const SQUARE: RecordRect = RecordRect {
    x: 0,
    y: 0,
    width: 40,
    height: 40,
};

/// How the fake Runtime answers the display layout rule it is asked.
type Rule = fn(&DisplayQuestion) -> LabResult<()>;

/// A state directory with an active session of `INSTANCE` and its Lab recording, without a frame,
/// and the recording lock held as one command holds it (dropped before the directory).
struct Bench {
    lock: RecordingLock,
    ocr: LabOcr,
    temp: TempDir,
}

impl Bench {
    /// The recording started with `base` in its header (`None`: no base size, as a recording made
    /// before DA-5cd's fix round) and `game` as its game.
    fn new(base: Option<RecordSize>, game: Option<&str>) -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        fs::write(
            old_record_path(&state, INSTANCE),
            serde_json::to_vec(&json!({
                "record_id": RECORD_ID,
                "task_id": TASK_ID,
                "instance": INSTANCE,
                "status": "active",
                "started_at_unix_ms": STARTED_AT
            }))
            .expect("session JSON"),
        )
        .expect("session file");
        let lock = RecordingLock::acquire(&state, INSTANCE, "gate_392_record_scaled", "Lab-CLI")
            .expect("recording lock");
        let ocr = LabOcr::from_vision_root(&temp.path().join("no-vision"));
        let started = record_start(
            &lock,
            &RecordStartOptions {
                game: game.map(str::to_owned),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                base_size: base,
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        assert_eq!(started.status, "active", "{started:?}");
        Self { lock, ocr, temp }
    }

    fn state(&self) -> PathBuf {
        self.temp.path().join("state")
    }

    /// Every file of the recording's directory, by its `/`-separated path, with its bytes.
    fn files(&self) -> Vec<(String, Vec<u8>)> {
        files_under(&lab_dir(&self.state(), RECORD_ID))
    }

    /// The recording's step table as written.
    fn recording(&self) -> Value {
        serde_json::from_slice(
            &fs::read(recording_path(&self.state(), RECORD_ID)).expect("step table"),
        )
        .expect("step table JSON")
    }

    /// `png` attached as `capture --record` attaches it, the display layout rule it asks answered
    /// by `rule` and logged in `asked`.
    fn attach(
        &self,
        png: Vec<u8>,
        asked: &RefCell<Vec<DisplayQuestion>>,
        rule: Rule,
    ) -> LabResult<AttachFrameOutcome> {
        record_attach_frame_judged(
            &self.lock,
            captured(png),
            &mut |question: &DisplayQuestion| {
                asked.borrow_mut().push(question.clone());
                rule(question)
            },
        )
    }

    /// `request` pressed through `ports`, the Runtime performing every input: the answer, and
    /// each input as the press handed it to be sent.
    fn press(
        &self,
        request: &RecordPressRequest,
        ports: &mut Screens<'_>,
    ) -> (LabResult<RecordPressOutcome>, Vec<InputAction>) {
        let inputs = RefCell::new(Vec::new());
        let result = {
            let mut send =
                |plan: &ClickPlan, _frame: InputFrameReference| -> LabResult<CommitClickRequest> {
                    inputs.borrow_mut().push(record_press_input(plan)?);
                    Ok(performed())
                };
            record_press(&self.lock, request, &mut send, ports)
        };
        (result, inputs.into_inner())
    }

    /// `record mark --step <step> --color <id>=0,0,40,40`.
    fn mark(&self, step: u32, id: &str) {
        let request = MarkRequest {
            schema_version: LAB_RECORD_MARK_SCHEMA.to_owned(),
            step: Some(step),
            add: vec![MarkSpec::region_only(
                id.to_owned(),
                MarkFamily::Color,
                SQUARE,
            )],
            ..MarkRequest::default()
        };
        record_mark(&self.lock, &request, false, &self.ocr)
            .unwrap_or_else(|error| panic!("mark: {}: {:?}", error.code, error.details));
    }
}

/// Every file under `dir`, by its `/`-separated path relative to it, with its bytes, in name order.
fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((path, prefix)) = pending.pop() {
        for entry in fs::read_dir(&path).expect("directory") {
            let entry = entry.expect("entry");
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().expect("file type").is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            } else {
                files.push((name, fs::read(entry.path()).expect("file")));
            }
        }
    }
    files.sort();
    files
}

/// The PNG of `pixels`, RGB8 rows of `width` x `height`.
fn png_of(width: u32, height: u32, pixels: Vec<u8>) -> Vec<u8> {
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

/// A synthetic device frame of `width` x `height` whose pixels change along both axes, so that a
/// reduced frame shows how it was reduced.
fn pattern_png(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend([
                (x % 251) as u8,
                (y % 241) as u8,
                ((x / 7 + y / 5) % 256) as u8,
            ]);
        }
    }
    png_of(width, height, pixels)
}

/// A device screen of 1920x1080: a square of `colour` at the top left, 60 pixels on a side (the
/// base's 40 at 3/2), on gray.
fn square_png(colour: [u8; 3]) -> Vec<u8> {
    let (width, height) = (1920, 1080);
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.extend(if x < 60 && y < 60 { colour } else { GRAY });
        }
    }
    png_of(width, height, pixels)
}

/// `png` as `capture --record` hands it to the recording.
fn captured(png: Vec<u8>) -> AttachFrameRequest {
    AttachFrameRequest {
        png,
        source: "lab_capture".to_owned(),
        runtime_artifact: None,
        capture_backend: Some("adb_screencap".to_owned()),
        freshness: None,
    }
}

/// The frame `observe --capture --with-frame` hands out of the device frame `png` on a display that
/// maps to the base by a pure scale, step by step as actinglab's `handed_out_png` makes it: the PNG
/// read as a scene, brought to the base by the kernel's frame gate for a Lab frame, encoded RGB8 by
/// the fast encoder (the backend its frame names is not encoded).
fn handed_out(png: &[u8]) -> Vec<u8> {
    let scene = Scene::from_png(png).expect("the device frame");
    let reduced = lab_scene_on_base(BASE, &scene)
        .expect("the frame gate takes it")
        .expect("a frame of another size is reduced");
    png_of(
        reduced.scene.width(),
        reduced.scene.height(),
        reduced.scene.rgb8_pixels().to_vec(),
    )
}

/// The question the first frame of a display of `width` x `height` asks.
fn question(width: u32, height: u32) -> DisplayQuestion {
    DisplayQuestion {
        instance: INSTANCE.to_owned(),
        game: GAME.to_owned(),
        base: BASE,
        frame: (width, height),
    }
}

/// The values of a refusal's outcome, as its details carry them.
fn values(error: &LabError) -> Value {
    error.details.clone().unwrap_or(Value::Null)["outcome"]["values"].clone()
}

/// The values `record_display_not_base` and `record_game_missing` carry for a display of `width` x
/// `height` and the base size 1280x720.
fn display_values(width: u32, height: u32) -> Value {
    json!({"frame_width": width, "frame_height": height, "base_width": 1280, "base_height": 720})
}

/// The rule answered as a pure scale.
fn pure_scale(_question: &DisplayQuestion) -> LabResult<()> {
    Ok(())
}

/// The rule answered as a translation, as actinglab refuses it.
fn translation(question: &DisplayQuestion) -> LabResult<()> {
    let refused = client_translation_refused(question.base, question.frame);
    Err(LabError::new(
        LabErrorClass::DeviceInstance,
        refused.code().as_str(),
        "the test's Runtime maps the display by a translation",
        &["device"],
    )
    .with_details(Value::Object(refused.values().clone())))
}

/// The rule that cannot be asked: a Runtime that does not serve the request.
fn unanswered(_question: &DisplayQuestion) -> LabResult<()> {
    Err(LabError::new(
        LabErrorClass::DeviceInstance,
        "runtime_operation_unsupported",
        "the test's Runtime does not serve the request",
        &["device"],
    ))
}

fn opaque(value: Value) -> Option<OpaqueJson> {
    Some(OpaqueJson::from_serializable(&value).expect("opaque value"))
}

/// The Runtime's answer to an input it performed.
fn performed() -> CommitClickRequest {
    CommitClickRequest {
        effect: ClickEffect::Performed,
        has_failure: false,
        carrier_package: None,
        req_id: opaque(json!("request-scaled")),
        correlation_id: opaque(json!("request-scaled-correlation")),
        action_id: opaque(json!("request-scaled-action")),
        lease_id: None,
        failure: None,
        before: None,
        after: None,
    }
}

/// One capture after the press, at once, with no stillness test.
fn one_capture_after() -> AfterCapture {
    AfterCapture {
        still_ms: Some(0),
        ..AfterCapture::for_press(Some(0))
    }
}

/// `tap <x> <y> --record`.
fn tap(x: i32, y: i32) -> RecordPressRequest {
    RecordPressRequest {
        click: PlanClickRequest::default(),
        point_press: Some(PointPress::Tap {
            point: RecordPoint { x, y },
        }),
        after: one_capture_after(),
    }
}

/// `swipe <x1> <y1> <x2> <y2> 300 --record`.
fn swipe(from: (i32, i32), to: (i32, i32)) -> RecordPressRequest {
    RecordPressRequest {
        click: PlanClickRequest {
            swipe: Some(PlannedSwipe {
                from: RecordPoint {
                    x: from.0,
                    y: from.1,
                },
                to: RecordPoint { x: to.0, y: to.1 },
                duration_ms: 300,
            }),
            ..PlanClickRequest::default()
        },
        point_press: None,
        after: one_capture_after(),
    }
}

/// The fake Runtime of a recorded press: each capture is the next of `screens` (the last again once
/// they run out), a PNG of its size with the reference of the frame it committed; the display
/// layout rule it is asked is answered by `rule` and logged in `asked`; its clock never moves.
struct Screens<'a> {
    screens: Vec<(u32, u32, Vec<u8>)>,
    taken: usize,
    asked: &'a RefCell<Vec<DisplayQuestion>>,
    rule: Rule,
}

impl<'a> Screens<'a> {
    fn new(
        screens: Vec<(u32, u32, Vec<u8>)>,
        asked: &'a RefCell<Vec<DisplayQuestion>>,
        rule: Rule,
    ) -> Self {
        Self {
            screens,
            taken: 0,
            asked,
            rule,
        }
    }

    /// Captures of one patterned screen of `width` x `height`.
    fn of(width: u32, height: u32, asked: &'a RefCell<Vec<DisplayQuestion>>, rule: Rule) -> Self {
        Self::new(
            vec![(width, height, pattern_png(width, height))],
            asked,
            rule,
        )
    }
}

impl RecordFramePorts for Screens<'_> {
    fn wait(&mut self, _duration: Duration) {}

    fn capture(&mut self) -> LabResult<CapturedFrame> {
        let last = self.screens.len().saturating_sub(1);
        let (width, height, png) = self.screens[self.taken.min(last)].clone();
        self.taken += 1;
        Ok(CapturedFrame {
            frame: captured(png),
            input_frame: Some(InputFrameReference {
                frame_id: serde_json::from_value(json!(format!("frame_{:032x}", self.taken)))
                    .expect("a frame id"),
                width,
                height,
            }),
        })
    }

    fn elapsed(&mut self) -> Duration {
        Duration::ZERO
    }

    fn judge_display(&mut self, question: &DisplayQuestion) -> LabResult<()> {
        self.asked.borrow_mut().push(question.clone());
        (self.rule)(question)
    }
}

/// Every frame of every step of the step table `recording`.
fn step_frames(recording: &Value) -> Vec<Value> {
    recording["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .flat_map(|step| step["frames"].as_array().expect("frames").clone())
        .collect()
}

#[test]
fn record_scaled_g1_a_frame_of_a_scaled_display_is_stored_reduced_to_the_base() {
    for (width, height) in [(1920, 1080), (2560, 1440), (1600, 900), (1334, 750)] {
        assert!(recordable_display(width, height), "{width}x{height}");
        let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
        let asked = RefCell::new(Vec::new());
        let png = pattern_png(width, height);
        let attached = bench
            .attach(png.clone(), &asked, pure_scale)
            .unwrap_or_else(|error| panic!("{width}x{height}: {}: {}", error.code, error.message));
        assert_eq!(
            (attached.frame.width, attached.frame.height),
            BASE,
            "{width}x{height}"
        );
        assert_eq!(
            attached.frame.scaled_from,
            Some(RecordSize { width, height }),
            "{width}x{height}"
        );
        let stored = fs::read(attached.frame.path.as_str()).expect("the stored frame");
        assert!(
            stored == handed_out(&png),
            "{width}x{height}: the stored bytes are the frame observe --with-frame hands out"
        );
        let recording = bench.recording();
        assert_eq!(
            recording["coordinate_space"],
            json!({"width": 1280, "height": 720}),
            "{width}x{height}"
        );
        assert_eq!(
            recording["steps"][0]["frames"][0]["scaled_from"],
            json!({"width": width, "height": height}),
            "{width}x{height}"
        );
        assert_eq!(
            *asked.borrow(),
            [question(width, height)],
            "{width}x{height}"
        );
    }
    for (width, height) in [(2400, 1080), (960, 540), (720, 1280)] {
        assert!(!recordable_display(width, height), "{width}x{height}");
        let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
        let asked = RefCell::new(Vec::new());
        let before = bench.files();
        let refused = bench
            .attach(pattern_png(width, height), &asked, pure_scale)
            .expect_err("a display that is neither the base size nor a pure scale of it");
        assert_eq!(
            refused.code, "record_display_not_base",
            "{width}x{height}: {}",
            refused.message
        );
        assert_eq!(
            values(&refused),
            display_values(width, height),
            "{width}x{height}"
        );
        assert!(asked.borrow().is_empty(), "{width}x{height}: nothing asked");
        assert_eq!(bench.files(), before, "{width}x{height}: nothing written");
    }
}

#[test]
fn record_scaled_g2_a_recorded_press_takes_the_recordings_coordinates_and_sends_the_devices() {
    let point = |x, y| RecordPoint { x, y };
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    let mut ports = Screens::of(1920, 1080, &asked, pure_scale);
    for (request, recorded, sent, on_device) in [
        (
            tap(640, 360),
            (point(640, 360), None),
            InputAction::Tap { x: 960, y: 540 },
            json!({"space": "recording", "frame": {"width": 1920, "height": 1080},
                   "point": {"x": 960, "y": 540}}),
        ),
        (
            tap(1279, 719),
            (point(1279, 719), None),
            InputAction::Tap { x: 1919, y: 1079 },
            json!({"space": "recording", "frame": {"width": 1920, "height": 1080},
                   "point": {"x": 1919, "y": 1079}}),
        ),
        (
            tap(0, 0),
            (point(0, 0), None),
            InputAction::Tap { x: 0, y: 0 },
            json!({"space": "recording", "frame": {"width": 1920, "height": 1080},
                   "point": {"x": 0, "y": 0}}),
        ),
        (
            swipe((100, 100), (200, 300)),
            (point(100, 100), Some(point(200, 300))),
            InputAction::Swipe {
                x1: 150,
                y1: 150,
                x2: 300,
                y2: 450,
                duration_ms: 300,
            },
            json!({"space": "recording", "frame": {"width": 1920, "height": 1080},
                   "point": {"x": 150, "y": 150}, "to_point": {"x": 300, "y": 450}}),
        ),
    ] {
        let (pressed, inputs) = bench.press(&request, &mut ports);
        let outcome = pressed.unwrap_or_else(|error| {
            panic!(
                "{recorded:?}: {}: {} {:?}",
                error.code, error.message, error.details
            )
        });
        assert_eq!(inputs, [sent], "{recorded:?}: what the device receives");
        let answer = serde_json::to_value(&outcome).expect("the answer's record");
        assert_eq!(answer["sent_on_device"], on_device, "{answer}");
        let execution = outcome
            .click
            .click
            .execution
            .as_ref()
            .expect("the press's execution");
        assert_eq!(
            (execution.point, execution.to_point),
            recorded,
            "the press as recorded, in the recording's coordinates: {answer}"
        );
    }
    assert_eq!(
        *asked.borrow(),
        [question(1920, 1080)],
        "the rule asked once, for the recording's first frame"
    );
    for frame in step_frames(&bench.recording()) {
        assert_eq!(
            (&frame["width"], &frame["height"]),
            (&json!(1280), &json!(720)),
            "{frame}"
        );
        assert_eq!(
            frame["scaled_from"],
            json!({"width": 1920, "height": 1080}),
            "{frame}"
        );
    }

    // 1334x750: each axis by its own factor; a box of one pixel with no whole device pixel is sent
    // at the device pixel holding its centre.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    let mut ports = Screens::of(1334, 750, &asked, pure_scale);
    for (request, sent) in [
        (tap(22, 234), InputAction::Tap { x: 23, y: 244 }),
        (tap(1279, 719), InputAction::Tap { x: 1333, y: 749 }),
    ] {
        let (pressed, inputs) = bench.press(&request, &mut ports);
        let outcome = pressed.unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
        assert_eq!(inputs, std::slice::from_ref(&sent), "{sent:?}");
        assert_eq!(
            outcome.sent_on_device.map(|on_device| on_device.frame),
            Some(RecordSize {
                width: 1334,
                height: 750
            }),
            "{sent:?}"
        );
    }

    // The base size: sent as recorded, nothing asked, no `sent_on_device`, and a recording that
    // names no game records.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), None);
    let asked = RefCell::new(Vec::new());
    let mut ports = Screens::of(1280, 720, &asked, pure_scale);
    let (pressed, inputs) = bench.press(&tap(640, 360), &mut ports);
    let outcome = pressed.unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    assert_eq!(inputs, [InputAction::Tap { x: 640, y: 360 }]);
    assert_eq!(outcome.sent_on_device, None);
    let answer = serde_json::to_value(&outcome).expect("the answer's record");
    assert!(answer.get("sent_on_device").is_none(), "{answer}");
    assert!(asked.borrow().is_empty(), "nothing asked on the base size");
    for frame in step_frames(&bench.recording()) {
        assert!(frame.get("scaled_from").is_none(), "{frame}");
    }
}

#[test]
fn record_scaled_g3_a_change_of_display_is_refused_by_the_device_size() {
    // Begun on the base size: as before.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    bench
        .attach(pattern_png(1280, 720), &asked, pure_scale)
        .unwrap_or_else(|error| panic!("1280x720: {}: {}", error.code, error.message));
    let before = bench.files();
    let changed = record_frame_check(&bench.lock, (1920, 1080), LABEL)
        .expect_err("the display changed during the recording");
    assert_eq!(
        changed.code, "record_frame_size_mismatch",
        "{}",
        changed.message
    );
    assert_eq!(
        changed.details,
        Some(json!({
            "frame": LABEL,
            "expected": {"width": 1280, "height": 720},
            "actual": {"width": 1920, "height": 1080},
        })),
        "{}",
        changed.message
    );
    let refused = bench
        .attach(pattern_png(1920, 1080), &asked, pure_scale)
        .expect_err("a frame of another display");
    assert_eq!(
        refused.code, "record_frame_size_mismatch",
        "{}",
        refused.message
    );
    assert!(asked.borrow().is_empty(), "nothing asked");
    assert_eq!(bench.files(), before, "nothing written");

    // Begun on 1920x1080: judged by the device size, though every size here reduces to the base.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    bench
        .attach(pattern_png(1920, 1080), &asked, pure_scale)
        .unwrap_or_else(|error| panic!("1920x1080: {}: {}", error.code, error.message));
    let before = bench.files();
    record_frame_check(&bench.lock, (1920, 1080), LABEL)
        .unwrap_or_else(|error| panic!("the recording's display: {}", error.message));
    for (width, height) in [(2560, 1440), (1280, 720)] {
        let changed = record_frame_check(&bench.lock, (width, height), LABEL)
            .expect_err("the display changed during the recording");
        assert_eq!(
            changed.code, "record_frame_size_mismatch",
            "{width}x{height}: {}",
            changed.message
        );
        let details = changed.details.clone().unwrap_or(Value::Null);
        assert_eq!(
            details["expected"],
            json!({"width": 1920, "height": 1080}),
            "{width}x{height}: {details}"
        );
        assert_eq!(
            details["actual"],
            json!({"width": width, "height": height}),
            "{width}x{height}: {details}"
        );
        let refused = bench
            .attach(pattern_png(width, height), &asked, pure_scale)
            .expect_err("a frame of another display");
        assert_eq!(
            refused.code, "record_frame_size_mismatch",
            "{width}x{height}: {}",
            refused.message
        );
    }
    assert_eq!(
        *asked.borrow(),
        [question(1920, 1080)],
        "asked for the first frame alone"
    );
    assert_eq!(bench.files(), before, "nothing written");
}

#[test]
fn record_scaled_g4_the_captures_after_a_press_and_a_frame_file_hold_the_stored_bytes() {
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    let device = pattern_png(1920, 1080);
    let mut ports = Screens::new(vec![(1920, 1080, device.clone())], &asked, pure_scale);
    // With a clock that never moves the screen is never still: three captures after the press,
    // `1 + still_max_ms / interval_ms`.
    let request = RecordPressRequest {
        after: AfterCapture {
            after_ms: 0,
            interval_ms: Some(20),
            still_ms: Some(20),
            still_max_ms: 40,
        },
        ..tap(640, 360)
    };
    let (pressed, _) = bench.press(&request, &mut ports);
    let outcome = pressed.unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    let after = outcome.after.as_ref().expect("the frame after the press");
    assert_eq!(after.record.captures, 3, "{outcome:?}");
    let frames = step_frames(&bench.recording());
    assert_eq!(frames.len(), 4, "the frame before and the three after");
    for frame in &frames {
        assert_eq!(
            (&frame["width"], &frame["height"]),
            (&json!(1280), &json!(720)),
            "{frame}"
        );
        assert_eq!(
            frame["scaled_from"],
            json!({"width": 1920, "height": 1080}),
            "{frame}"
        );
    }
    let stored = fs::read(after.path.as_str()).expect("the frame after, stored");
    assert!(stored == handed_out(&device), "the frame handed out");
    assert!(
        record_stored_png(&bench.lock, &device).expect("the bytes a file holds") == Some(stored),
        "a frame's file holds the stored bytes"
    );

    // The base size: the file holds the PNG as it is.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    assert_eq!(
        record_stored_png(&bench.lock, &pattern_png(1280, 720)).expect("the bytes a file holds"),
        None
    );

    // A directory cannot be written as a file. A failed output must not commit the arrival.
    let before = bench.files();
    let failed = record_attach_frame_with_output(
        &bench.lock,
        captured(device),
        &mut pure_scale,
        Some(bench.temp.path()),
    )
    .expect_err("writing --out");
    assert_eq!(failed.code, "device_error", "{}", failed.message);
    assert!(
        failed.message.contains("failed to write"),
        "{}",
        failed.message
    );
    assert_eq!(bench.files(), before, "no frame or step appended");
}

#[test]
fn record_scaled_g5_record_stop_writes_a_package_of_the_base() {
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let asked = RefCell::new(Vec::new());
    let mut ports = Screens::new(
        vec![
            (1920, 1080, square_png(RED)),
            (1920, 1080, square_png(GREEN)),
        ],
        &asked,
        pure_scale,
    );
    let (pressed, inputs) = bench.press(&tap(100, 200), &mut ports);
    pressed.unwrap_or_else(|error| panic!("the press: {}: {}", error.code, error.message));
    assert_eq!(inputs, [InputAction::Tap { x: 150, y: 300 }]);
    bench.mark(1, "first_square");
    bench.mark(2, "last_square");
    let outcome = record_stop(&bench.lock, &RecordStopOptions::default(), &bench.ocr)
        .unwrap_or_else(|error| {
            panic!(
                "record stop: {}: {} {:?}",
                error.code, error.message, error.details
            )
        });
    assert_eq!(
        outcome.lab_status.as_deref(),
        Some("generated"),
        "{:?}",
        outcome.lab
    );
    let lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
    let bytes = fs::read(lab["path"].as_str().expect("package path")).expect("package file");
    let container = if lab["container"] == "zip" {
        ContentContainer::Zip
    } else {
        ContentContainer::Json
    };
    let entries = expand_content_container(&bytes, container, ContainmentLimits::default())
        .expect("package container");
    let task: Value = serde_json::from_slice(
        entries
            .get(&format!("resources/operations/{TASK_ID}/task.json"))
            .expect("task.json"),
    )
    .expect("task JSON");
    assert_eq!(
        task["operations"][0]["click"],
        json!({"kind": "rect", "x": 100, "y": 200, "width": 1, "height": 1}),
        "the click in the base: {task}"
    );
    assert_eq!(
        task["coordinate_space"],
        json!({"width": 1280, "height": 720}),
        "{task}"
    );
}

#[test]
fn record_scaled_g6_a_recording_without_a_base_size_reduces_nothing() {
    let bench = Bench::new(None, Some(GAME));
    let asked = RefCell::new(Vec::new());
    let attached = bench
        .attach(pattern_png(1920, 1080), &asked, pure_scale)
        .unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    assert_eq!((attached.frame.width, attached.frame.height), (1920, 1080));
    assert_eq!(attached.frame.scaled_from, None);
    assert!(asked.borrow().is_empty(), "nothing asked");
    let judged =
        record_size_check(&bench.lock).expect_err("a recording whose frames are 1920x1080");
    assert_eq!(judged.code, "record_size_not_base", "{}", judged.message);
}

#[test]
fn record_scaled_g7_a_scaled_display_needs_the_recordings_game() {
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), None);
    let asked = RefCell::new(Vec::new());
    let before = bench.files();
    let parent = bench.temp.path().join("unwritten");
    let refused = record_attach_frame_with_output(
        &bench.lock,
        captured(pattern_png(1920, 1080)),
        &mut |_| panic!("a game is required before asking"),
        Some(&parent.join("out.png")),
    )
    .expect_err("a scaled display and no game");
    assert!(!parent.exists(), "not even the output directory was made");
    assert_eq!(refused.code, "record_game_missing", "{}", refused.message);
    assert_eq!(values(&refused), display_values(1920, 1080));
    let checked = record_frame_check(&bench.lock, (1920, 1080), LABEL)
        .expect_err("a scaled display and no game, before anything is sent");
    assert_eq!(checked.code, "record_game_missing", "{}", checked.message);
    let mut ports = Screens::of(1920, 1080, &asked, pure_scale);
    let (pressed, inputs) = bench.press(&tap(640, 360), &mut ports);
    let pressed = pressed.expect_err("a press on a scaled display and no game");
    assert_eq!(pressed.code, "record_game_missing", "{}", pressed.message);
    assert!(inputs.is_empty(), "nothing sent");
    assert!(asked.borrow().is_empty(), "nothing asked");
    assert_eq!(bench.files(), before, "nothing written");

    // The base size: no game asked for.
    record_frame_check(&bench.lock, (1280, 720), LABEL)
        .unwrap_or_else(|error| panic!("1280x720: {}", error.message));
    bench
        .attach(pattern_png(1280, 720), &asked, pure_scale)
        .unwrap_or_else(|error| panic!("1280x720: {}: {}", error.code, error.message));
    assert!(asked.borrow().is_empty(), "nothing asked");
}

#[test]
fn record_scaled_g8_a_translation_or_an_unanswered_rule_refuses_the_first_frame() {
    for (rule, code) in [
        (translation as Rule, "display_map_unresolved"),
        (unanswered as Rule, "runtime_operation_unsupported"),
    ] {
        let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
        let asked = RefCell::new(Vec::new());
        let before = bench.files();
        let out = bench.temp.path().join("existing.png");
        fs::write(&out, b"original").expect("existing file");
        let refused = record_attach_frame_with_output(
            &bench.lock,
            captured(pattern_png(1920, 1080)),
            &mut |question| {
                asked.borrow_mut().push(question.clone());
                rule(question)
            },
            Some(&out),
        )
        .expect_err("a first frame the rule does not take");
        assert_eq!(fs::read(out).expect("existing file"), b"original");
        assert_eq!(refused.code, code, "{}", refused.message);
        assert_eq!(*asked.borrow(), [question(1920, 1080)], "{code}");
        if code == "display_map_unresolved" {
            let details = refused.details.clone().unwrap_or(Value::Null);
            assert_eq!(
                details["display_problem"], "translation_unsupported",
                "{details}"
            );
        }
        let mut ports = Screens::of(1920, 1080, &asked, rule);
        let (pressed, inputs) = bench.press(&tap(640, 360), &mut ports);
        let pressed = pressed.expect_err("a press on such a first frame");
        assert_eq!(pressed.code, code, "{}", pressed.message);
        assert!(inputs.is_empty(), "{code}: nothing sent");
        assert_eq!(bench.files(), before, "{code}: nothing written");
    }

    // A caller that asks no rule: never taken unasked.
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    let before = bench.files();
    let refused = record_attach_frame(&bench.lock, captured(pattern_png(1920, 1080)))
        .expect_err("a first frame of a scaled display, unasked");
    assert_eq!(refused.code, "device_error", "{}", refused.message);
    assert_eq!(bench.files(), before, "nothing written");
}

#[test]
fn record_scaled_g9_the_question_before_a_recorded_operation_press() {
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), Some(GAME));
    assert_eq!(
        record_display_question(&bench.lock, (1280, 720)).expect("the base size"),
        None
    );
    assert_eq!(
        record_display_question(&bench.lock, (1920, 1080)).expect("a scaled display"),
        Some(question(1920, 1080))
    );
    assert_eq!(
        record_display_question(&bench.lock, (2400, 1080)).expect("another ratio"),
        None
    );
    let bench = Bench::new(Some(RECORDING_BASE_SIZE), None);
    let refused = record_display_question(&bench.lock, (1920, 1080))
        .expect_err("a scaled display and no game");
    assert_eq!(refused.code, "record_game_missing", "{}", refused.message);
}
