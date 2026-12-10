// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-IDENTITY, the Lab's half (contracts/lab-recording.md, "Reading the choice back on the next
// step"; contracts/linear-steps.md, "Reading the choice back"; the coordinator's ruling, I1 to I6,
// not the owner's words): an OCR mark of the request form on the step right after a select step
// declares `identity_of`, the select step's serial number. It is no mark of its step's page; on
// every live frame it maps, by the select's own identity declaration, to the name the select
// pressed; record stop writes it as an OCR target and the select operation's
// `expect_after.expect_identity`, and its cross-check reads it again.
//
// The fixture has the shape of a recorded purchase: a scrolling list, a select straight to the
// wanted item, the confirmation dialog the item's tap opens, its confirm button, then the screen of
// the items obtained and its close button, then the screen after. Recordings are made as stage one
// makes them (`record_press` with a fake Runtime whose captures take scripted screens and whose
// clock moves only by its waits) on S2-9b's synthetic list: 128x128 screens, a page square at
// (0, 0, 16, 16) of the screen's colour (green the list, yellow the dialog, blue the items
// obtained, cyan the screen after, orange an ending, purple a pop-up), the list's area at rows 20
// to 99 showing the content rows `offset` to `offset + 79`; eleven rows 12 px apart (row k at
// content row 4 + 12k), each an anchor of noise (8x6 at x 4) and a name marker pixel at
// (20, top + 2) whose grey value the stand-in name reader reads as its name; a start mark of noise
// at content rows 0 to 3, x 60 to 75. The dialog shows the name it confirms as one marker pixel at
// (40, 60), read in (30, 56, 40, 10). Steps: 1 and 2 the forward swipes (offsets 0 to 24, 24 to 48),
// folded into 3, the press on `india` (row 8, at frame rows 72 to 79 at offset 48), the package's
// first step; 4 the dialog, confirmed at (64, 100); 5 the items obtained, closed at (64, 100); 6 the
// screen after. The kernel's runs take a device that shows `screens[n]` after `n` inputs on the
// scripted clock. No Runtime, no device, no OCR model but the stand-in reader; the tests read no
// clock and never sleep. Every expected value comes from the ruling and the geometry above.
// - `li_lab_a_dialog_mark_reads_the_choice_back_into_the_package_and_its_probe` (I1, I4, I5, I6;
//   the ruling's test 1)
// - `li_lab_the_generated_package_presses_confirm_only_on_the_chosen_name` (test 2)
// - `li_lab_an_ending_beside_a_select_that_is_not_the_last_step_is_taken` (test 3)
// - `li_lab_each_misplaced_mark_is_refused_with_its_problem` (I2, test 4)
// - `li_lab_a_dialog_showing_another_name_or_none_refuses_the_mark_with_what_it_read` (I3, test 5)
// - `li_lab_without_identity_of_the_package_is_the_one_generated_before` (test 6)
// - `li_lab_a_shape_changed_after_the_mark_is_listed_by_ready_and_refused_by_stop` (I2's last
//   sentence, test 7)
// - `li_lab_a_dialog_step_that_reads_the_choice_back_is_not_turned_into_a_transition` (the
//   ruling's revision of I2)
// - `li_lab_a_mark_taken_without_a_model_is_refused_by_the_cross_check_when_it_reads_no_name`
//   (the ruling's revision of I5)

use crate::recording::crosscheck::admit;
use crate::recording::generate::{render, select_probe_plan};
use crate::recording::model::LabRecording;
use crate::recording::scan::template_assets;
use crate::recording::store::{lab_dir, old_record_path, recording_path};
use crate::scripted_clock::ScriptedClock;
use crate::{
    AfterCapture, AttachFrameRequest, CapturedFrame, ClickEffect, ClickPlan, CommitClickRequest,
    LAB_RECORD_MARK_SCHEMA, LabOcr, MarkOutcome, MarkRequest, PlanClickRequest, PlannedSwipe,
    PointPress, RecordFramePorts, RecordPoint, RecordPressRequest, RecordRect, RecordReviewRequest,
    RecordStartOptions, RecordStopOptions, RecordingLock, record_mark, record_press, record_ready,
    record_review, record_start, record_status, record_stop,
};
use actingcommand_contract::{
    InputAction, InputFrameReference, InstanceFactContext, InstanceFactSnapshot, LabError,
    LabResult, TaskOutcome,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_execution_kernel::{
    ContainedTaskOutcome, ContainedTaskRunError, ContainedTaskRuntime, ContainedTaskTrace,
    ExecutionKernelCode, InputFrameContext, ObservedFrame, PreparedContainedTask, RunParameters,
    SelectionState, SelectionStateRequest,
};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    OcrProviderTextBlock, PackRect, VisionProvider, VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_linear_identity_lab";
const TASK_ID: &str = "neutral_task";
const STARTED_AT: u64 = 1_700_000_000_000;
const NOW_UNIX_MS: u64 = 1_700_000_000_000;
const WIDTH: u32 = 128;
const HEIGHT: u32 = 128;
const GRAY: [u8; 3] = [60, 60, 60];
const GREEN: [u8; 3] = [20, 230, 20];
const YELLOW: [u8; 3] = [230, 230, 20];
const BLUE: [u8; 3] = [20, 20, 230];
const CYAN: [u8; 3] = [20, 230, 230];
const ORANGE: [u8; 3] = [230, 120, 20];
const PURPLE: [u8; 3] = [120, 20, 230];
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The mark that reads the select's choice back on the dialog, and the select's operation.
const NAME_MARK: &str = "text/dialog_name";
const SELECT_OPERATION: &str = "step_01_select";

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

/// Each screen's page square.
const SQUARE: RecordRect = rect(0, 0, 16, 16);
/// The list's area: the frame's rows 20 to 99.
const LIST_TOP: u32 = 20;
const LIST_HEIGHT: u32 = 80;
const LIST: RecordRect = rect(0, 20, 128, 80);
/// The rows of the content: eleven, 12 px apart, row 0 at content row 4.
const ROWS: u32 = 11;
const PITCH: u32 = 12;
const FIRST_ROW: u32 = 4;
/// The names the list may show, the eleven of its rows and `lima`, which no row shows; the names'
/// positions: `hotel` 7, `india` 8.
const NAMES: [&str; 12] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
    "kilo", "lima",
];
const ALIASES: [&str; 12] = [
    "ALPHA", "BRAVO", "CHARLIE", "DELTA", "ECHO", "FOXTROT", "GOLF", "HOTEL", "INDIA", "JULIET",
    "KILO", "LIMA",
];
const HOTEL: u32 = 7;
const INDIA: u32 = 8;
/// The start mark: noise at x 60 to 75, content rows 0 to 3.
const MARK_X: u32 = 60;
const MARK_WIDTH: u32 = 16;
const START_ROWS: u32 = 4;
/// The agent's regions on the list's first screen (offset 0): row 0 at frame row 24.
const ROW: RecordRect = rect(2, 24, 40, 8);
const ANCHOR: RecordRect = rect(4, 24, 8, 6);
const NAME: RecordRect = rect(18, 24, 16, 6);
const START_MARK: RecordRect = rect(60, 20, 16, 4);
/// The press on `india` (row 8, at frame rows 72 to 79 on the screen at offset 48), and the
/// buttons of the dialog and of the items obtained.
const WANTED_POINT: (i32, i32) = (10, 76);
const CONFIRM_POINT: (i32, i32) = (64, 100);
const CLOSE_POINT: (i32, i32) = (64, 100);
/// The dialog's name: one marker pixel, and the region the mark reads.
const DIALOG_MARKER: (u32, u32) = (40, 60);
const DIALOG_NAME: RecordRect = rect(30, 56, 40, 10);
/// A pop-up's close button, inserted after the stop.
const POPUP_CLICK: RecordRect = rect(50, 100, 20, 10);

/// A swipe by its two points: up the list by 24 px.
type Swipe = ((i32, i32), (i32, i32));
const FORWARD: Swipe = ((64, 80), (64, 56));

// Deterministic pixel noise: a shifted copy of it correlates with it near zero.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 256 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        (state & 0xff) as u8
    };
    [next(), next(), next()]
}

// Whether `area` covers the pixel at `(x, y)`.
fn covers(area: RecordRect, x: u32, y: u32) -> bool {
    let (column, row) = (i64::from(x), i64::from(y));
    column >= i64::from(area.x)
        && row >= i64::from(area.y)
        && column < i64::from(area.x) + i64::from(area.width)
        && row < i64::from(area.y) + i64::from(area.height)
}

// The PNG of a screen whose pixels `pixel` gives.
fn image(pixel: impl Fn(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            pixels.extend(pixel(x, y));
        }
    }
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

// The grey value of the name marker of the name at position `name`.
fn marker(name: u32) -> [u8; 3] {
    [200 + u8::try_from(name).expect("a name"); 3]
}

// A gray screen with its page square in `color`.
fn squared(color: [u8; 3]) -> Vec<u8> {
    image(|x, y| if covers(SQUARE, x, y) { color } else { GRAY })
}

// The list scrolled by `offset` px, row k showing the name at position `name_of(k)`.
fn list_showing(offset: u32, name_of: impl Fn(u32) -> u32) -> Vec<u8> {
    image(|x, y| {
        if covers(SQUARE, x, y) {
            return GREEN;
        }
        if !(LIST_TOP..LIST_TOP + LIST_HEIGHT).contains(&y) {
            return GRAY;
        }
        let row = y - LIST_TOP + offset;
        if (MARK_X..MARK_X + MARK_WIDTH).contains(&x) && row < START_ROWS {
            return noise(x - MARK_X + 100, row + 100);
        }
        for k in 0..ROWS {
            let top = FIRST_ROW + PITCH * k;
            if (top..top + 6).contains(&row) && (4..12).contains(&x) {
                return noise(x - 4, row - top);
            }
            if row == top + 2 && x == 20 {
                return marker(name_of(k));
            }
        }
        GRAY
    })
}

// The demonstration's list scrolled by `offset` px: row k shows the name at position k.
fn list_at(offset: u32) -> Vec<u8> {
    list_showing(offset, |k| k)
}

// The list on a run's day, at offset 0: `india` in row 2 and `charlie` in row 8, so that the
// wanted name shows on the first screen and the scan moves nothing.
fn run_list() -> Vec<u8> {
    list_showing(0, |k| match k {
        2 => INDIA,
        8 => 2,
        other => other,
    })
}

// The confirmation dialog showing the name at position `shown`, or no name.
fn dialog(shown: Option<u32>) -> Vec<u8> {
    image(|x, y| {
        if covers(SQUARE, x, y) {
            return YELLOW;
        }
        match shown {
            Some(name) if (x, y) == DIALOG_MARKER => marker(name),
            _ => GRAY,
        }
    })
}

fn obtained() -> Vec<u8> {
    squared(BLUE)
}

fn after() -> Vec<u8> {
    squared(CYAN)
}

// Reads one block per name marker pixel inside the requested region, its text the alias of the
// name its grey value stands for, at confidence 0.9; a region without one reads nothing.
#[derive(Debug)]
struct RowNames;

impl VisionProvider for RowNames {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        let region = request.region;
        let (right, bottom) = (region.x + region.width, region.y + region.height);
        let mut blocks = Vec::new();
        for y in region.y..bottom {
            for x in region.x..right {
                let index = (y as usize * request.frame.width as usize + x as usize) * 3;
                let Some(alias) = request
                    .frame
                    .rgb8_pixels
                    .get(index)
                    .and_then(|red| red.checked_sub(200))
                    .and_then(|k| ALIASES.get(usize::from(k)))
                else {
                    continue;
                };
                blocks.push(OcrProviderTextBlock {
                    text: (*alias).to_owned(),
                    rect: PackRect {
                        x,
                        y,
                        width: 1,
                        height: 1,
                    },
                    confidence: Some(0.9),
                });
            }
        }
        let text = blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            confidence: (!blocks.is_empty()).then_some(0.9),
            text,
            blocks,
            detection: None,
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The colour mark `id` over `area`.
fn color(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "color", "region": area})
}

// The OCR mark `id` over the dialog's name that reads back the choice of the step `select_step`.
// Its own `expected` decides nothing.
fn reading_back_as(id: &str, select_step: u32) -> Value {
    json!({"id": id, "family": "ocr", "region": DIALOG_NAME, "languages": ["en"],
           "timeout_ms": 1000, "match_mode": "exact", "expected": ["INDIA"],
           "case_sensitive": false, "minimum_confidence": 0.8, "model_ref": "neutral-ocr",
           "model_sha256": MODEL_SHA256, "identity_of": select_step})
}

fn reading_back(select_step: u32) -> Value {
    reading_back_as(NAME_MARK, select_step)
}

// The same mark declaring `locate`, a located-text mark.
fn located_reading_back(select_step: u32) -> Value {
    let mut mark = reading_back(select_step);
    mark["locate"] = json!({"normalize": "identity_v1", "blocks": "region"});
    mark
}

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

// The scrolling select straight to the wanted value's default `india`, the row the demonstration
// pressed, without an end mark.
fn straight() -> Value {
    json!({
        "rows": {"row": ROW, "anchor": ANCHOR, "name": NAME},
        "scan": {"list": LIST, "start": START_MARK, "stop": "wanted"},
        "read": {"languages": ["en"], "timeout_ms": 1000, "minimum_confidence_milli": 800,
                 "model_ref": "neutral-ocr", "model_sha256": MODEL_SHA256},
        "names": NAMES
            .iter()
            .zip(ALIASES)
            .map(|(id, alias)| json!({"id": id, "aliases": [alias]}))
            .collect::<Vec<_>>(),
        "match": {"max_distance": 1, "minimum_margin": 1},
        "wanted": {"name": "list_item", "default": "india"}
    })
}

fn point(at: (i32, i32)) -> RecordPoint {
    RecordPoint { x: at.0, y: at.1 }
}

// What the command hands the recording for a performed input.
fn receipt() -> CommitClickRequest {
    CommitClickRequest {
        effect: ClickEffect::Performed,
        has_failure: false,
        carrier_package: None,
        req_id: None,
        correlation_id: None,
        action_id: None,
        lease_id: None,
        failure: None,
        before: None,
        after: None,
    }
}

/// The fake Runtime's captures and the caller's clock, which moves only by the waits.
struct Screens {
    shots: VecDeque<Vec<u8>>,
    taken: u32,
    now: Duration,
}

impl RecordFramePorts for Screens {
    fn wait(&mut self, duration: Duration) {
        self.now += duration;
    }

    fn elapsed(&mut self) -> Duration {
        self.now
    }

    fn capture(&mut self) -> LabResult<CapturedFrame> {
        let png = self
            .shots
            .pop_front()
            .expect("a capture the test did not script");
        self.taken += 1;
        Ok(CapturedFrame {
            frame: AttachFrameRequest {
                png,
                source: "lab_capture".to_owned(),
                runtime_artifact: None,
                capture_backend: Some("adb_screencap".to_owned()),
                freshness: None,
            },
            input_frame: Some(InputFrameReference {
                frame_id: serde_json::from_value(json!(format!("frame_{:032x}", self.taken)))
                    .expect("a frame id"),
                width: WIDTH,
                height: HEIGHT,
            }),
        })
    }
}

// The screen after a press as one capture 800 ms after it, without a stillness test.
fn one_capture_after() -> AfterCapture {
    AfterCapture {
        still_ms: Some(0),
        ..AfterCapture::for_press(Some(800))
    }
}

// Every file under `dir`, by its `/`-separated path relative to it, with its bytes, in name order.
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

// The task document of a package's files.
fn task(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    serde_json::from_slice(
        entries
            .get(&format!("resources/operations/{TASK_ID}/task.json"))
            .expect("task.json"),
    )
    .expect("task JSON")
}

// The operation `id` of `task`.
fn operation(task: &Value, id: &str) -> Value {
    task["operations"]
        .as_array()
        .and_then(|operations| operations.iter().find(|operation| operation["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("no operation {id} in {task}"))
}

// The package's files without the generation time its task's provenance records.
fn without_generation_time(mut entries: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    for (name, bytes) in &mut entries {
        if !name.ends_with("/task.json") {
            continue;
        }
        let mut task: Value = serde_json::from_slice(bytes).expect("task JSON");
        task["provenance"]
            .as_object_mut()
            .expect("provenance")
            .remove("generated_at_unix_ms")
            .expect("the generation time");
        *bytes = serde_json::to_vec(&task).expect("task bytes");
    }
    entries
}

// The refusal of the mark `id` with `reason` inside `record_mark_rejected`.
fn rejection(error: LabError, id: &str, reason: &str) -> Value {
    assert_eq!(
        error.code, "record_mark_rejected",
        "{}: {:?}",
        error.message, error.details
    );
    let details = error.details.expect("details");
    details["marks"]
        .as_array()
        .and_then(|marks| {
            marks
                .iter()
                .find(|mark| mark["id"] == id && mark["reason"] == reason)
        })
        .cloned()
        .unwrap_or_else(|| panic!("no {id} {reason} refusal in {details}"))
}

// Whether the point `(x, y)` lies in `area`.
fn inside(area: RecordRect, x: i32, y: i32) -> bool {
    x >= area.x && y >= area.y && x < area.x + area.width && y < area.y + area.height
}

/// A state directory with an active session of `INSTANCE` and its Lab recording, its game, server
/// and locale known, with the stand-in name reader (`ocr`) and without an OCR model (`none`). The
/// lock is dropped before the directory.
struct Bench {
    lock: RecordingLock,
    ocr: LabOcr,
    none: LabOcr,
    temp: TempDir,
}

impl Bench {
    fn new() -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        let lock = RecordingLock::acquire(&state, INSTANCE, "gate_linear_identity_lab", "Lab-CLI")
            .expect("recording lock");
        let bench = Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(RowNames)),
            none: LabOcr::from_vision_root(&temp.path().join("no-vision")),
            temp,
        };
        fs::write(
            old_record_path(&bench.state(), INSTANCE),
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
        record_start(
            &bench.lock,
            &RecordStartOptions {
                game: Some("neutral".to_owned()),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        bench
    }

    fn state(&self) -> PathBuf {
        self.temp.path().join("state")
    }

    // Writes `bytes` as the frame file `name` on the caller's side and returns its path.
    fn frame(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.temp.path().join(format!("{name}.png"));
        fs::write(&path, bytes).expect("frame file");
        path.display().to_string()
    }

    // `record_press` of `pressed`, the fake Runtime performing the input and its captures taking
    // `shots`: the screen before the press, then the screen after it.
    fn press_with(&self, pressed: &RecordPressRequest, shots: [Vec<u8>; 2]) {
        let mut device = Screens {
            shots: shots.into(),
            taken: 0,
            now: Duration::ZERO,
        };
        let mut send = |_: &ClickPlan, _: InputFrameReference| -> LabResult<CommitClickRequest> {
            Ok(receipt())
        };
        if let Err(error) = record_press(&self.lock, pressed, &mut send, &mut device) {
            panic!(
                "the press: {}: {} {:?}",
                error.code, error.message, error.details
            );
        }
    }

    // A point press recorded at `at` on the first of `shots`.
    fn press_at(&self, at: (i32, i32), shots: [Vec<u8>; 2]) {
        let pressed = RecordPressRequest {
            click: PlanClickRequest::default(),
            point_press: Some(PointPress::Tap { point: point(at) }),
            after: one_capture_after(),
        };
        self.press_with(&pressed, shots);
    }

    // A drag of the list over 300 ms recorded on the first of `shots`.
    fn drag_list(&self, (from, to): Swipe, shots: [Vec<u8>; 2]) {
        let pressed = RecordPressRequest {
            click: PlanClickRequest {
                swipe: Some(PlannedSwipe {
                    from: point(from),
                    to: point(to),
                    duration_ms: 300,
                }),
                ..PlanClickRequest::default()
            },
            point_press: None,
            after: one_capture_after(),
        };
        self.press_with(&pressed, shots);
    }

    fn mark_with(&self, value: Value, ocr: &LabOcr) -> Result<MarkOutcome, LabError> {
        record_mark(&self.lock, &request(value), false, ocr)
    }

    // `record mark` of `value`, which must stand.
    fn marked(&self, value: Value) -> MarkOutcome {
        self.mark_with(value, &self.ocr).unwrap_or_else(|error| {
            panic!(
                "record mark: {}: {} {:?}",
                error.code, error.message, error.details
            )
        })
    }

    // `record mark` of `value`, which must be refused, every file as it was; the refusal.
    fn refused(&self, value: Value) -> LabError {
        let before = self.files();
        let error = self
            .mark_with(value.clone(), &self.ocr)
            .expect_err("a refused record mark");
        assert_eq!(self.files(), before, "a file changed: {value}");
        error
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        files_under(&lab_dir(&self.state(), RECORD_ID))
    }

    // `record status`'s recording view.
    fn status(&self) -> Value {
        let status = record_status(&self.state(), INSTANCE)
            .unwrap_or_else(|error| panic!("record status: {}: {}", error.code, error.message))
            .expect("a Lab recording");
        serde_json::to_value(&status).expect("record status JSON")
    }

    // `record review --step <k> --no-preview`.
    fn review(&self, step: u32) -> Value {
        let asked = RecordReviewRequest {
            record_id: None,
            step: Some(step),
            no_preview: true,
            ruler: None,
        };
        let outcome = record_review(
            &self.state(),
            INSTANCE,
            &asked,
            &RecordStopOptions::default(),
            &self.ocr,
        )
        .unwrap_or_else(|error| panic!("record review: {}: {}", error.code, error.message));
        serde_json::to_value(&outcome).expect("record review JSON")
    }

    // `record ready`, read as the command reads it.
    fn ready(&self) -> Value {
        let outcome = record_ready(
            &self.state(),
            INSTANCE,
            None,
            &RecordStopOptions::default(),
            &self.ocr,
        )
        .unwrap_or_else(|error| panic!("record ready: {}: {}", error.code, error.message));
        serde_json::to_value(&outcome).expect("record ready JSON")
    }

    // `record stop`: the `lab` output with its status.
    fn stop(&self) -> Result<Value, LabError> {
        record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr).map(|outcome| {
            let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
            lab["lab_status"] = json!(outcome.lab_status);
            lab
        })
    }

    fn stopped(&self) -> Value {
        self.stop().unwrap_or_else(|error| {
            panic!(
                "record stop: {}: {} {:?}",
                error.code, error.message, error.details
            )
        })
    }

    // `record stop`, then the session file stopped as the command leaves it, so that the stopped
    // recording takes `record mark` ("Marking after stop").
    fn stop_session(&self) -> Value {
        let lab = self.stopped();
        let path = old_record_path(&self.state(), INSTANCE);
        let mut session: Value =
            serde_json::from_slice(&fs::read(&path).expect("session file")).expect("session");
        session["status"] = json!("stopped");
        fs::write(&path, serde_json::to_vec(&session).expect("session JSON"))
            .expect("session file");
        lab
    }

    // The files of the package `record stop` wrote.
    fn package(&self, lab: &Value) -> BTreeMap<String, Vec<u8>> {
        let bytes = fs::read(lab["path"].as_str().expect("package path")).expect("package");
        let container = if lab["container"] == "zip" {
            ContentContainer::Zip
        } else {
            ContentContainer::Json
        };
        expand_content_container(&bytes, container, ContainmentLimits::default())
            .expect("package container")
    }

    fn recording(&self) -> LabRecording {
        serde_json::from_slice(
            &fs::read(recording_path(&self.state(), RECORD_ID)).expect("recording file"),
        )
        .expect("the recording")
    }
}

// Steps 1 to 3 and the dialog they arrive at, step 4, open: the two forward swipes, the press on
// `india` into the dialog showing the name at position `shown`; the list's page marked on step 3,
// the swipes folded into it (`first` 1) and its scrolling select straight to `india` declared.
fn opened(shown: Option<u32>) -> Bench {
    let bench = Bench::new();
    for (from, to) in [(0, 24), (24, 48)] {
        bench.drag_list(FORWARD, [list_at(from), list_at(to)]);
    }
    bench.press_at(WANTED_POINT, [list_at(48), dialog(shown)]);
    bench.marked(json!({"step": 3, "add": [color("ui/list", SQUARE)]}));
    bench.marked(json!({"step_action": {"kind": "fold_scan", "step": 3, "first": 1}}));
    bench.marked(json!({"step": 3, "select": straight()}));
    bench
}

// The whole path: `opened`, then the dialog confirmed (step 4), the items obtained closed (step 5)
// and the screen after (step 6, open), each page marked by its square.
fn whole(shown: Option<u32>) -> Bench {
    let bench = opened(shown);
    bench.press_at(CONFIRM_POINT, [dialog(shown), obtained()]);
    bench.press_at(CLOSE_POINT, [obtained(), after()]);
    bench.marked(json!({"step": 4, "add": [color("ui/dialog", SQUARE)]}));
    bench.marked(json!({"step": 5, "add": [color("ui/obtained", SQUARE)]}));
    bench.marked(json!({"step": 6, "add": [color("ui/after", SQUARE)]}));
    bench
}

// A device for the kernel's interpreter (`PreparedContainedTask::run`): each capture shows the
// screen of the inputs sent so far, the last screen once they are spent; each input is kept and
// performs nothing; a select step's fact snapshot holds `values`, overlaid at `NOW_UNIX_MS`. Its
// clock moves only by the run's pauses.
struct Device {
    screens: Vec<Vec<u8>>,
    inputs: Vec<InputAction>,
    values: RunParameters,
    clock: ScriptedClock,
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let index = self.inputs.len().min(self.screens.len().saturating_sub(1));
        let png = self.screens.get(index).ok_or("no screen")?.clone();
        Frame::from_png(png, CaptureBackendName::AdbScreencap)
            .map(ObservedFrame::from)
            .map_err(|_| "a screen that does not decode")
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        let mut snapshot = InstanceFactSnapshot {
            snapshot_id: "lab.linear.identity".to_owned(),
            ledger_position: 1,
            context: InstanceFactContext {
                instance_id: INSTANCE.to_owned(),
                server_id: request.server,
                game_id: request.game,
            },
            records: Vec::new(),
        };
        self.values.overlay(&mut snapshot, NOW_UNIX_MS);
        Ok(SelectionState::Snapshot {
            snapshot,
            now_unix_ms: NOW_UNIX_MS,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inputs.push(action);
        Ok(())
    }

    fn record(&mut self, _trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        Ok(())
    }

    fn monotonic_now(&mut self) -> Instant {
        self.clock.now()
    }

    fn pause(&mut self, duration: Duration) {
        self.clock.pause(duration);
    }
}

/// One kernel run of `prepared` on a run's list, the dialog showing the name at position `shown`
/// (or none) after the list's tap, the items obtained and the screen after: its end and the inputs
/// it sent.
type RunEnd = (
    Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
    Vec<InputAction>,
);

fn run_on(prepared: &PreparedContainedTask, shown: Option<u32>) -> RunEnd {
    let mut device = Device {
        screens: vec![run_list(), dialog(shown), obtained(), after()],
        inputs: Vec::new(),
        values: prepared.default_run_values(),
        clock: ScriptedClock::started(),
    };
    let run = prepared.run(&mut device);
    (run, device.inputs)
}

// `selection_identity_mismatch` at `select_expect_identity` with `state`, `india` expected and
// `observed`, as the run ends.
fn assert_mismatch(run: RunEnd, state: &str, observed: Option<&str>) {
    let (end, inputs) = run;
    let error = match end {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("a run refused by the reading, got {other:?}"),
    };
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::SelectionIdentityMismatch.as_str(),
        "{error}"
    );
    let outcome = error.outcome();
    let value = |key: &str| outcome.value(key).cloned().unwrap_or(Value::Null);
    assert_eq!(value("stage"), json!("select_expect_identity"), "{error}");
    assert_eq!(value("identity_state"), json!(state), "{error}");
    assert_eq!(value("expected_identity"), json!("india"), "{error}");
    assert_eq!(
        value("observed_identity"),
        observed.map_or(Value::Null, |name| json!(name)),
        "{error}"
    );
    // The list's tap alone: the dialog's confirm button is never pressed.
    assert_eq!(inputs.len(), 1, "{inputs:?}");
}

// The ruling's test 1 (I1, I4, I5, I6): on the whole path, the dialog's OCR mark with identity_of 3
// is accepted, its self-test passed, the mark keeping identity_of; record status shows it on the
// mark and the select step its identity_read, as record review does; the select declared again
// after it is self-tested through a probe that holds the reading, which the kernel admits; record
// ready lists nothing. record stop generates the select operation's expect_after.expect_identity
// naming the operation itself and the mark, the mark an OCR target that no page rule names (the
// dialog's page requiring its square alone), and the kernel admits the package; the cross-check
// reads the mark on the dialog's frames as the pressed name. The probe built from the stopped
// recording's select step holds the package's select operation but for expect_after's timeout,
// its layout and its OCR targets.
#[test]
fn li_lab_a_dialog_mark_reads_the_choice_back_into_the_package_and_its_probe() {
    let bench = whole(Some(INDIA));
    let marked = bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    let added = serde_json::to_value(&marked.marks).expect("marks JSON");
    assert_eq!(added[0]["id"], NAME_MARK, "{added}");
    assert_eq!(added[0]["identity_of"], 3, "{added}");
    assert_eq!(added[0]["self_test"]["status"], "passed", "{added}");

    let status = bench.status();
    let step = |index: u32| {
        status["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["index"] == index))
            .cloned()
            .unwrap_or_else(|| panic!("no step {index} in {status}"))
    };
    let shown = json!({"mark_id": NAME_MARK, "step": 4});
    assert_eq!(step(3)["identity_read"], shown, "{status}");
    assert_eq!(step(4)["marks"][1]["identity_of"], 3, "{status}");
    assert_eq!(step(4).get("identity_read"), None, "{status}");
    assert_eq!(bench.review(3)["steps"][0]["identity_read"], shown);

    // The select declared again: its probe holds the mark and the kernel admits it.
    let again = bench.marked(json!({"step": 3, "select": straight()}));
    let select = serde_json::to_value(&again.select).expect("select JSON");
    assert_eq!(select["self_test"]["status"], "passed", "{select}");

    let ready = bench.ready();
    assert_eq!(ready["missing"], json!([]), "{ready}");
    assert_eq!(ready["status"], "ready", "{ready}");

    let lab = bench.stopped();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = bench.package(&lab);
    let task = task(&entries);
    let chooser = operation(&task, SELECT_OPERATION);
    assert_eq!(
        chooser["expect_after"]["expect_identity"],
        json!({"choice_of": SELECT_OPERATION, "target_id": NAME_MARK}),
        "{chooser}"
    );
    assert_eq!(chooser["expect_after"]["page_id"], "step_02", "{chooser}");
    let target = task["ocr_targets"]
        .as_array()
        .and_then(|targets| targets.iter().find(|target| target["id"] == NAME_MARK))
        .cloned()
        .unwrap_or_else(|| panic!("no {NAME_MARK} target in {task}"));
    assert_eq!(
        target["region"],
        json!({"mode": "rect", "rect": DIALOG_NAME}),
        "{target}"
    );
    assert_eq!(
        task["page_rules"]["step_02"]["required"],
        json!(["ui/dialog"]),
        "{task}"
    );
    if let Err(error) = admit(&entries, &bench.ocr) {
        panic!("admission: {} {:?}", error.code, error.details);
    }
    let reads = &lab["cross_check"]["identity_reads"];
    assert_eq!(reads[0]["step"], 2, "{lab}");
    assert_eq!(reads[0]["record_index"], 4, "{lab}");
    assert_eq!(reads[0]["mark_id"], NAME_MARK, "{lab}");
    assert_eq!(reads[0]["select_step"], 1, "{lab}");
    assert_eq!(reads[0]["select_record_index"], 3, "{lab}");
    assert_eq!(reads[0]["pressed"], "india", "{lab}");
    let frames = reads[0]["frames"].as_array().expect("the frames read");
    assert!(!frames.is_empty(), "{lab}");
    assert!(
        frames.iter().all(|frame| frame["result"] == "pressed"),
        "{lab}"
    );
    assert_eq!(lab["cross_check"].get("identities_not_evaluated"), None);

    let recording = bench.recording();
    let select_step = recording
        .steps
        .iter()
        .find(|step| step.index == 3)
        .cloned()
        .expect("the select step");
    let plan = select_probe_plan(&recording, &select_step, select_step.marks.clone())
        .unwrap_or_else(|error| panic!("probe plan: {} {:?}", error.code, error.details));
    let crops = template_assets(&plan)
        .into_iter()
        .map(|(id, _)| (id, vec![0_u8]))
        .collect::<BTreeMap<_, _>>();
    let probe = render(&plan, None, &crops)
        .unwrap_or_else(|error| panic!("probe render: {} {:?}", error.code, error.details));
    let probe_task = self::task(&probe);
    for member in ["candidate_layouts", "ocr_targets"] {
        assert_eq!(probe_task[member], task[member], "{member}");
    }
    let without_timeout = |task: &Value| {
        let mut chosen = operation(task, SELECT_OPERATION);
        chosen["expect_after"]
            .as_object_mut()
            .expect("expect_after")
            .remove("timeout_ms")
            .expect("a timeout");
        chosen
    };
    assert_eq!(without_timeout(&probe_task), without_timeout(&task));
}

// The ruling's test 2, on the package record stop generated: the kernel's interpreter runs it over
// a run's list showing `india` on its first screen. The dialog showing `india`: the select's tap,
// the confirm button and the close button are pressed and the run completes on the screen after,
// three steps. Showing `hotel`: selection_identity_mismatch `different`, `india` expected and
// `hotel` observed, the list's tap alone sent. Showing no name: `unknown` once the reading's time
// is up, the list's tap alone sent.
#[test]
fn li_lab_the_generated_package_presses_confirm_only_on_the_chosen_name() {
    let bench = whole(Some(INDIA));
    bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    let lab = bench.stopped();
    let entries = bench.package(&lab);
    let prepared = admit(&entries, &bench.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));

    let (end, inputs) = run_on(&prepared, Some(INDIA));
    let outcome = end.unwrap_or_else(|error| panic!("the run: {error:?}"));
    assert_eq!(outcome.outcome, TaskOutcome::Success, "{outcome:?}");
    assert_eq!(
        outcome.final_page.as_deref(),
        Some("neutral/step_04"),
        "{outcome:?}"
    );
    assert_eq!(outcome.executed_steps, 3, "{outcome:?}");
    assert_eq!(inputs.len(), 3, "{inputs:?}");
    // Row 2 at offset 0 stands at frame rows 48 to 55.
    match &inputs[0] {
        InputAction::Tap { x, y } => assert!(inside(rect(2, 48, 40, 8), *x, *y), "({x}, {y})"),
        other => panic!("the list's tap, got {other:?}"),
    }

    assert_mismatch(run_on(&prepared, Some(HOTEL)), "different", Some("hotel"));
    assert_mismatch(run_on(&prepared, None), "unknown", None);
}

// The ruling's test 3 (the kernel review's point): a recording with an ending, its select not the
// last step: on the stopped whole path an ending is taken from the screen of a short balance, then
// the dialog's mark is declared; it is accepted, record stop generates the select's
// expect_identity beside the ending's mapping, and the kernel admits the package (its
// `expect_identity_ending` holds only where the select is the last step).
#[test]
fn li_lab_an_ending_beside_a_select_that_is_not_the_last_step_is_taken() {
    let bench = whole(Some(INDIA));
    bench.stop_session();
    let short = bench.frame("short", &squared(ORANGE));
    bench.marked(
        json!({"ending": {"outcome_key": "neutral_task_short", "frame": short,
                                   "add": [color("ui/short", SQUARE)]}}),
    );

    let marked = bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    let added = serde_json::to_value(&marked.marks).expect("marks JSON");
    assert_eq!(added[0]["identity_of"], 3, "{added}");

    let lab = bench.stopped();
    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = bench.package(&lab);
    let task = task(&entries);
    assert_eq!(
        operation(&task, SELECT_OPERATION)["expect_after"]["expect_identity"],
        json!({"choice_of": SELECT_OPERATION, "target_id": NAME_MARK}),
        "{task}"
    );
    assert!(
        task["scheduling_outcome"]["mappings"]
            .as_array()
            .is_some_and(|mappings| mappings
                .iter()
                .any(|mapping| mapping["outcome_key"] == "neutral_task_short")),
        "{task}"
    );
    if let Err(error) = admit(&entries, &bench.ocr) {
        panic!("admission: {} {:?}", error.code, error.details);
    }
}

// The ruling's test 4 (I2): each misplaced mark is refused, record_mark_rejected with the reason
// identity_of_invalid and its problem, nothing written. On the whole path: a mark of step 5 naming
// step 4, which selects nothing (not_select); a mark of step 5 naming step 3, step 4 between
// (not_next_step); a mark of step 4 made optional in the same request (expect_identity_optional).
// The mark accepted on step 4, step 5 reusing it (other_gate) and a second mark of step 4 naming
// step 3 (second_mark). On the dialog still open: the mark declaring locate (with_locate), and with
// the step's click following it (followed). On the path whose dialog is the last step, stopped
// with an ending: the dialog's mark (expect_identity_ending).
#[test]
fn li_lab_each_misplaced_mark_is_refused_with_its_problem() {
    let problem = |error: LabError, id: &str, word: &str| {
        let refused = rejection(error, id, "identity_of_invalid");
        assert_eq!(refused["problem"], word, "{refused}");
        refused
    };

    let bench = whole(Some(INDIA));
    let refused = problem(
        bench.refused(json!({"step": 5, "add": [reading_back(4)]})),
        NAME_MARK,
        "not_select",
    );
    assert_eq!(refused["select_step"], 4, "{refused}");
    let refused = problem(
        bench.refused(json!({"step": 5, "add": [reading_back(3)]})),
        NAME_MARK,
        "not_next_step",
    );
    assert_eq!(refused["between"], json!([4]), "{refused}");
    problem(
        bench.refused(json!({"step": 4, "add": [reading_back(3)], "optional": true})),
        NAME_MARK,
        "expect_identity_optional",
    );
    bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    problem(
        bench.refused(json!({"step": 5, "reuse": [NAME_MARK]})),
        NAME_MARK,
        "other_gate",
    );
    let second = "text/dialog_name_again";
    let refused = problem(
        bench.refused(json!({"step": 4, "add": [reading_back_as(second, 3)]})),
        second,
        "second_mark",
    );
    assert_eq!(refused["first_mark"], NAME_MARK, "{refused}");

    let open = opened(Some(INDIA));
    open.marked(json!({"step": 4, "add": [color("ui/dialog", SQUARE)]}));
    problem(
        open.refused(json!({"step": 4, "add": [located_reading_back(3)]})),
        NAME_MARK,
        "with_locate",
    );
    problem(
        open.refused(json!({"step": 4, "add": [located_reading_back(3)],
                            "click": {"follow": NAME_MARK}})),
        NAME_MARK,
        "followed",
    );

    let last = opened(Some(INDIA));
    last.marked(json!({"step": 4, "add": [color("ui/dialog", SQUARE)]}));
    last.stop_session();
    let short = last.frame("short", &squared(ORANGE));
    last.marked(
        json!({"ending": {"outcome_key": "neutral_task_short", "frame": short,
                                  "add": [color("ui/short", SQUARE)]}}),
    );
    problem(
        last.refused(json!({"step": 4, "add": [reading_back(3)]})),
        NAME_MARK,
        "expect_identity_ending",
    );
}

// The ruling's test 5 (I3): on the dialog still open, its square and the mark declared together.
// The dialog showing `hotel`: identity_mismatch, `different`, `india` expected, `hotel` observed,
// the text read `HOTEL` and its nearest name `hotel`, on the step's frame, the select naming step
// 3; nothing written. The dialog showing no name: identity_mismatch, `unknown`, the text read empty
// and no name observed; nothing written. Without an OCR model the mark is not evaluated, never
// passed.
#[test]
fn li_lab_a_dialog_showing_another_name_or_none_refuses_the_mark_with_what_it_read() {
    let marks = json!({"step": 4, "add": [color("ui/dialog", SQUARE), reading_back(3)]});

    let another = opened(Some(HOTEL));
    let refused = rejection(
        another.refused(marks.clone()),
        NAME_MARK,
        "identity_mismatch",
    );
    assert_eq!(refused["identity_state"], "different", "{refused}");
    assert_eq!(refused["expected_identity"], "india", "{refused}");
    assert_eq!(refused["observed_identity"], "hotel", "{refused}");
    assert_eq!(refused["read"]["text"], "HOTEL", "{refused}");
    assert_eq!(refused["read"]["nearest"]["key"], "hotel", "{refused}");
    assert_eq!(refused["select_step"], 3, "{refused}");
    assert!(refused["frame_id"].is_string(), "{refused}");

    let nothing = opened(None);
    let refused = rejection(
        nothing.refused(marks.clone()),
        NAME_MARK,
        "identity_mismatch",
    );
    assert_eq!(refused["identity_state"], "unknown", "{refused}");
    assert_eq!(refused["expected_identity"], "india", "{refused}");
    assert_eq!(refused.get("observed_identity"), None, "{refused}");
    assert_eq!(refused["read"]["text"], "", "{refused}");

    let marked = nothing
        .mark_with(marks, &nothing.none)
        .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details));
    let added = serde_json::to_value(&marked.marks).expect("marks JSON");
    let reader = added
        .as_array()
        .and_then(|marks| marks.iter().find(|mark| mark["id"] == NAME_MARK))
        .cloned()
        .expect("the mark");
    assert_eq!(reader["self_test"]["status"], "not_evaluated", "{reader}");
}

// The ruling's test 6: a recording without the mark generates the package it generated before.
// The whole path stopped (A); the mark declared after the stop regenerates another package, whose
// select reads the choice back; the mark taken off again regenerates A byte for byte but for its
// generation time, its select's expect_after the page, the timeout and the interval alone.
#[test]
fn li_lab_without_identity_of_the_package_is_the_one_generated_before() {
    let bench = whole(Some(INDIA));
    let first = bench.stop_session();
    let before = without_generation_time(bench.package(&first));
    let expect_after = operation(&task(&before), SELECT_OPERATION)["expect_after"].clone();
    assert_eq!(expect_after.get("expect_identity"), None, "{expect_after}");
    assert_eq!(
        expect_after.as_object().map(|members| members.len()),
        Some(3),
        "{expect_after}"
    );

    bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    let with_mark = bench.stopped();
    let read_back = without_generation_time(bench.package(&with_mark));
    assert_ne!(read_back, before);

    bench.marked(json!({"step": 4, "remove": [NAME_MARK]}));
    let again = bench.stopped();
    assert_eq!(again["lab_status"], "regenerated", "{again}");
    assert_eq!(without_generation_time(bench.package(&again)), before);
}

// The ruling's test 7 (I2's last sentence): the whole path with the dialog's mark, stopped; a
// pop-up inserted after step 3 as an optional step now stands between the select and the dialog.
// record ready lists the mark (identity_of_invalid, expect_identity_optional, the pop-up's step
// between) on step 4, and record stop refuses with the same refusal, nothing written.
#[test]
fn li_lab_a_shape_changed_after_the_mark_is_listed_by_ready_and_refused_by_stop() {
    let bench = whole(Some(INDIA));
    bench.marked(json!({"step": 4, "add": [reading_back(3)]}));
    bench.stop_session();
    let popup = bench.frame("popup", &squared(PURPLE));
    let inserted = bench.marked(json!({"optional_after": {
        "step": 3, "frame": popup, "page": "notice",
        "add": [color("ui/popup", SQUARE)], "click": {"region": POPUP_CLICK},
        "settle_ms": 1000}}));
    let popup_step = inserted.step.expect("the inserted step");

    let ready = bench.ready();
    let item = ready["missing"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["what"] == "identity_of_invalid")
        })
        .cloned()
        .unwrap_or_else(|| panic!("no identity_of_invalid item in {ready}"));
    assert_eq!(item["step"], 4, "{item}");
    assert_eq!(item["code"], "record_mark_rejected", "{item}");
    assert_eq!(item["details"]["marks"][0]["id"], NAME_MARK, "{item}");
    assert_eq!(
        item["details"]["marks"][0]["reason"], "identity_of_invalid",
        "{item}"
    );
    assert_eq!(
        item["details"]["marks"][0]["problem"], "expect_identity_optional",
        "{item}"
    );

    let before = bench.files();
    let error = bench.stop().expect_err("a mark out of place");
    let refused = rejection(error, NAME_MARK, "identity_of_invalid");
    assert_eq!(refused["problem"], "expect_identity_optional", "{refused}");
    assert_eq!(refused["between"], json!([popup_step]), "{refused}");
    assert_eq!(bench.files(), before, "nothing written");
}

// The ruling's revision of I2: a mark that reads a choice back never reaches the package as a mark
// of a page transition. On the dialog still open (showing india), its square and the mark declared
// together, accepted; `to_transition` of the dialog's step is record_to_transition_invalid with the
// reason mark_reads_choice_back, nothing written, and the mark stays the step's own: record status
// still shows it on step 4 and on the select step.
#[test]
fn li_lab_a_dialog_step_that_reads_the_choice_back_is_not_turned_into_a_transition() {
    let open = opened(Some(INDIA));
    open.marked(json!({"step": 4, "add": [color("ui/dialog", SQUARE), reading_back(3)]}));

    let error = open.refused(json!({"step_action": {"kind": "to_transition", "step": 4}}));
    assert_eq!(
        error.code, "record_to_transition_invalid",
        "{}: {:?}",
        error.message, error.details
    );
    let details = error.details.expect("details");
    assert_eq!(details["reason"], "mark_reads_choice_back", "{details}");
    assert_eq!(details["step"], 4, "{details}");

    let status = open.status();
    let step = |index: u32| {
        status["steps"]
            .as_array()
            .and_then(|steps| steps.iter().find(|step| step["index"] == index))
            .cloned()
            .unwrap_or_else(|| panic!("no step {index} in {status}"))
    };
    assert_eq!(
        step(3)["identity_read"],
        json!({"mark_id": NAME_MARK, "step": 4}),
        "{status}"
    );
    assert_eq!(step(4)["converted_to_transition"], false, "{status}");
}

// The ruling's revision of I5: the cross-check's refusal. On the whole path whose dialog shows no
// name, the dialog's mark declared without an OCR model is accepted, its self-test not_evaluated.
// With the stand-in reader, record ready lists the cross-check's failures alone, each on step 4
// (the package's step 2) about the mark, record_step_self_mismatch; record stop refuses with it,
// the reason identity_mismatch, identity_state unknown, india expected and no name observed, the
// mark's step 2 (serial 4) and the select's step 1 (serial 3); nothing written.
#[test]
fn li_lab_a_mark_taken_without_a_model_is_refused_by_the_cross_check_when_it_reads_no_name() {
    let bench = whole(None);
    let marked = bench
        .mark_with(json!({"step": 4, "add": [reading_back(3)]}), &bench.none)
        .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details));
    let added = serde_json::to_value(&marked.marks).expect("marks JSON");
    assert_eq!(added[0]["id"], NAME_MARK, "{added}");
    assert_eq!(added[0]["self_test"]["status"], "not_evaluated", "{added}");

    let ready = bench.ready();
    assert_eq!(ready["status"], "draft", "{ready}");
    let missing = ready["missing"].as_array().expect("the items missing");
    assert!(!missing.is_empty(), "{ready}");
    for item in missing {
        assert_eq!(item["what"], "cross_check", "{item}");
        assert_eq!(item["code"], "record_step_self_mismatch", "{item}");
        assert_eq!(item["step"], 4, "{item}");
        assert_eq!(item["artifact_step"], 2, "{item}");
        assert_eq!(item["details"]["target"], NAME_MARK, "{item}");
    }

    let before = bench.files();
    let error = bench.stop().expect_err("a dialog that shows no name");
    assert_eq!(
        error.code, "record_step_self_mismatch",
        "{}: {:?}",
        error.message, error.details
    );
    let details = error.details.expect("details");
    assert_eq!(details["reason"], "identity_mismatch", "{details}");
    assert_eq!(details["identity_state"], "unknown", "{details}");
    assert_eq!(details["expected_identity"], "india", "{details}");
    assert_eq!(details.get("observed_identity"), None, "{details}");
    assert_eq!(details["mark_id"], NAME_MARK, "{details}");
    assert_eq!(details["step"], 2, "{details}");
    assert_eq!(details["record_index"], 4, "{details}");
    assert_eq!(details["select_step"], 1, "{details}");
    assert_eq!(details["select_record_index"], 3, "{details}");
    assert_eq!(bench.files(), before, "nothing written");
}
