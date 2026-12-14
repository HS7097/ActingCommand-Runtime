// SPDX-License-Identifier: AGPL-3.0-only

// #500 SEEK-REC (contracts/lab-recording.md, "A paged choice: straight to the wanted page"): a
// press step whose recorded taps on a paged list's two page controls are folded into it
// (`fold_scan` with `pages`) declares the kind `seek`: `select` with `rows` and `scan {list, start,
// stop: "seek"}`, `start` the region of the mark that tells the pages apart, the wanted value's name
// alone and the pressed name. Recordings are made as stage one makes them (taps through
// `record_press` with a fake Runtime, its captures taking the scripted screens and the caller's
// clock moving only by its waits). Frames are synthetic 128x128 screens: a page square of one
// colour at (0, 0, 16, 16) (red on the start screen, green on the list, yellow on the detail); on
// the list, the page's mark (noise of its own at x 100 to 115, rows 2 to 9), the back control's
// box at (0, 104, 24, 20) and the forward control's at (104, 104, 24, 20), and three rows at frame
// rows 24, 48 and 72, each an anchor of noise (8x6 at x 4) and a name marker pixel at (20, top + 2)
// whose grey value 200 + k the stand-in reader reads as the k-th name. Page p shows the names 3p to
// 3p + 2. The demonstration: a tap on the start screen opens the list on page 0 (step 1), two taps
// forward (steps 2 and 3: pages 1 and 2, the last), one tap back (step 4: page 1), the press on
// `echo`, page 1's second row (step 5), the detail screen (step 6). No Runtime, no device, no OCR
// model but the stand-in reader; the tests read no clock and never sleep. Every expected number
// comes from the work order's rules and the geometry above, never from the code.
// - `seekrec_page_taps_fold_and_generate_a_scan_that_seeks_its_page`
// - `seekrec_a_tap_outside_both_controls_and_every_other_fold_problem_is_refused`
// - `seekrec_each_refusal_of_a_paged_request_writes_nothing`
// - `seekrec_page_marks_too_alike_name_their_two_pages_and_a_threshold_too_high_its_page`
// - `seekrec_a_name_on_two_pages_on_none_or_a_page_shown_again_otherwise_is_refused`
// - `seekrec_the_package_is_generated_byte_for_byte_again_with_a_run_to_each_page`
// - `seekrec_a_paged_choice_on_the_first_step_decides_first_along_its_way`

use crate::recording::generate::{
    DEFAULT_APPLICATION_ARRIVAL_TIMEOUT_MS, DEFAULT_ARRIVAL_TIMEOUT_MS, StopSettings,
    plan as generate_plan,
};
use crate::recording::model::LabRecording;
use crate::recording::store::{lab_dir, old_record_path, recording_path};
use crate::recording_api::package_without_cases;
use crate::{
    AfterCapture, AttachFrameRequest, CapturedFrame, ClickEffect, ClickPlan, CommitClickRequest,
    LAB_RECORD_MARK_SCHEMA, LabCode, LabOcr, MarkOutcome, MarkRequest, PlanClickRequest,
    PointPress, RecordFramePorts, RecordPoint, RecordPressRequest, RecordRect, RecordStartOptions,
    RecordStopOptions, RecordingLock, record_mark, record_press, record_ready, record_start,
    record_stop,
};
use actingcommand_contract::{InputFrameReference, LabError, LabResult};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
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
use std::time::Duration;
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_0500_seek_rec";
const TASK_ID: &str = "neutral_task";
const STARTED_AT: u64 = 1_700_000_000_000;
const WIDTH: u32 = 128;
const HEIGHT: u32 = 128;
const GRAY: [u8; 3] = [60, 60, 60];
const RED: [u8; 3] = [230, 20, 20];
const GREEN: [u8; 3] = [20, 230, 20];
const YELLOW: [u8; 3] = [230, 230, 20];
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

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
/// The page's mark: noise of its own on each page.
const MARK: RecordRect = rect(100, 2, 16, 8);
/// The two page controls and a tap inside each.
const BACK: RecordRect = rect(0, 104, 24, 20);
const FORWARD: RecordRect = rect(104, 104, 24, 20);
const BACK_POINT: (i32, i32) = (10, 112);
const FORWARD_POINT: (i32, i32) = (116, 112);
/// The list: the frame's rows 20 to 99, three rows a page at frame rows 24, 48 and 72.
const LIST: RecordRect = rect(0, 20, 128, 80);
const ROW_TOPS: [u32; 3] = [24, 48, 72];
/// The agent's regions on the list's first screen: its first row.
const ROW: RecordRect = rect(2, 24, 40, 8);
const ANCHOR: RecordRect = rect(4, 24, 8, 6);
const NAME: RecordRect = rect(18, 24, 16, 6);
/// The names, three a page, and `juliet`, which no page shows.
const NAMES: [&str; 10] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
];
const ALIASES: [&str; 10] = [
    "ALPHA", "BRAVO", "CHARLIE", "DELTA", "ECHO", "FOXTROT", "GOLF", "HOTEL", "INDIA", "JULIET",
];
/// The tap on the start screen, and the press on `echo`, page 1's second row (frame rows 48 to 55).
const START_POINT: (i32, i32) = (64, 112);
const ECHO_POINT: (i32, i32) = (10, 52);
const ECHO_ROW: RecordRect = rect(2, 48, 40, 8);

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

// A gray screen with its page square in `color`.
fn squared(color: [u8; 3]) -> Vec<u8> {
    image(|x, y| if covers(SQUARE, x, y) { color } else { GRAY })
}

fn start() -> Vec<u8> {
    squared(RED)
}

fn detail() -> Vec<u8> {
    squared(YELLOW)
}

// A page of the list showing the mark of page `mark` and, in its three rows, the names `names` (by
// their index).
fn page_drawn(mark: u32, names: [u32; 3]) -> Vec<u8> {
    image(|x, y| {
        if covers(SQUARE, x, y) {
            return GREEN;
        }
        if covers(MARK, x, y) {
            return noise(x - 100 + 32 * mark, y - 2 + 64 * mark);
        }
        for (top, name) in ROW_TOPS.into_iter().zip(names) {
            if (top..top + 6).contains(&y) && (4..12).contains(&x) {
                return noise(x - 4, y - top);
            }
            if y == top + 2 && x == 20 {
                return [200 + u8::try_from(name).expect("a name"); 3];
            }
        }
        GRAY
    })
}

// Page `page` as the list shows it: its own mark and its three names.
fn page_at(page: u32) -> Vec<u8> {
    page_drawn(page, [3 * page, 3 * page + 1, 3 * page + 2])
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

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

// The paged choice over the list of the first `names` names: its variable `stage`, which a rule
// gives, and the demonstrated name `echo`.
fn paged_of(names: usize) -> Value {
    json!({
        "rows": {"row": ROW, "anchor": ANCHOR, "name": NAME},
        "scan": {"list": LIST, "start": MARK, "stop": "seek"},
        "read": {"languages": ["en"], "timeout_ms": 1000, "minimum_confidence_milli": 800,
                 "model_ref": "neutral-ocr", "model_sha256": MODEL_SHA256},
        "names": NAMES
            .iter()
            .zip(ALIASES)
            .take(names)
            .map(|(id, alias)| json!({"id": id, "aliases": [alias]}))
            .collect::<Vec<_>>(),
        "match": {"max_distance": 1, "minimum_margin": 1},
        "wanted": {"name": "stage"},
        "pressed": "echo"
    })
}

// The paged choice over the nine names the three pages show.
fn paged() -> Value {
    paged_of(9)
}

// The fold of the taps from step `first` into the press step `step`, its controls `forward` and
// `back`, the rows running down each page.
fn fold(step: u32, first: u32, forward: RecordRect, back: RecordRect) -> Value {
    json!({"step_action": {"kind": "fold_scan", "step": step, "first": first,
                           "pages": {"forward": forward, "back": back, "axis": "vertical"}}})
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

// The screen after a press as one capture 800 ms after it, without a stillness test: the after
// loop records the interval 100 and the wait 800.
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

// The entries of the package `record stop` wrote.
fn package(lab: &Value) -> BTreeMap<String, Vec<u8>> {
    let bytes = fs::read(lab["path"].as_str().expect("package path")).expect("package");
    let container = if lab["container"] == "zip" {
        ContentContainer::Zip
    } else {
        ContentContainer::Json
    };
    expand_content_container(&bytes, container, ContainmentLimits::default())
        .expect("package container")
}

fn document(entries: &BTreeMap<String, Vec<u8>>, path: &str) -> Value {
    serde_json::from_slice(
        entries
            .get(path)
            .unwrap_or_else(|| panic!("no {path} in {:?}", entries.keys().collect::<Vec<_>>())),
    )
    .expect("a JSON document")
}

// The details of a refusal with `code` whose value `key` is `word`, in the details and in the
// outcome's values.
fn refusal(error: LabError, code: &str, key: &str, word: &str) -> Value {
    assert_eq!(error.code, code, "{}: {:?}", error.message, error.details);
    let details = error.details.expect("details");
    assert_eq!(details[key], word, "{details}");
    assert_eq!(details["outcome"]["values"][key], word, "{details}");
    details
}

// The select's refusal of `record_mark_rejected` with `reason`.
fn rejection(error: LabError, reason: &str) -> Value {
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
                .find(|mark| mark["id"] == "select" && mark["reason"] == reason)
        })
        .cloned()
        .unwrap_or_else(|| panic!("no select {reason} rejection in {details}"))
}

/// A state directory with an active session of `INSTANCE` and its Lab recording, its game, server
/// and locale known, with the stand-in name reader. The lock is dropped before the directory.
struct Bench {
    lock: RecordingLock,
    ocr: LabOcr,
    temp: TempDir,
}

impl Bench {
    fn new() -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        let lock = RecordingLock::acquire(&state, INSTANCE, "gate_500_seek_rec", "Lab-CLI")
            .expect("recording lock");
        let bench = Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(RowNames)),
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

    // A point press recorded at `at`, the fake Runtime's captures taking `shots`: the screen before
    // the press, then the screen after it.
    fn press_at(&self, at: (i32, i32), shots: [Vec<u8>; 2]) {
        let pressed = RecordPressRequest {
            click: PlanClickRequest::default(),
            point_press: Some(PointPress::Tap { point: point(at) }),
            after: one_capture_after(),
        };
        let mut device = Screens {
            shots: shots.into(),
            taken: 0,
            now: Duration::ZERO,
        };
        let mut send = |_: &ClickPlan, _: InputFrameReference| -> LabResult<CommitClickRequest> {
            Ok(receipt())
        };
        if let Err(error) = record_press(&self.lock, &pressed, &mut send, &mut device) {
            panic!(
                "the press: {}: {} {:?}",
                error.code, error.message, error.details
            );
        }
    }

    fn mark(&self, value: Value) -> Result<MarkOutcome, LabError> {
        record_mark(&self.lock, &request(value), false, &self.ocr)
    }

    // `record mark` of `value`, which must stand.
    fn marked(&self, value: Value) -> MarkOutcome {
        self.mark(value).unwrap_or_else(|error| {
            panic!(
                "record mark: {}: {} {:?}",
                error.code, error.message, error.details
            )
        })
    }

    // `record mark` of `value`, which must be refused, every file as it was; the refusal.
    fn refused(&self, value: Value) -> LabError {
        let before = self.files();
        let error = self.mark(value.clone()).expect_err("a refused record mark");
        assert_eq!(self.files(), before, "a file changed: {value}");
        error
    }

    fn recording(&self) -> Value {
        serde_json::from_slice(
            &fs::read(recording_path(&self.state(), RECORD_ID)).expect("step table"),
        )
        .expect("step table JSON")
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        files_under(&lab_dir(&self.state(), RECORD_ID))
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

    // `record stop`: the `lab` output with its status, which must be generated.
    fn stopped(&self) -> Value {
        let outcome = record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr)
            .unwrap_or_else(|error| {
                panic!(
                    "record stop: {}: {} {:?}",
                    error.code, error.message, error.details
                )
            });
        let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
        lab["lab_status"] = json!(outcome.lab_status);
        lab
    }
}

// The demonstration on the list screens `screen` draws for each tap: steps 1 (the tap on the start
// screen, opening the list on page 0), 2 and 3 (forward: pages 1 and 2), 4 (back: page 1), 5 (the
// press on `echo`), 6 (the detail screen); each page marked (steps 1, 5 and 6), the taps not yet
// folded. `screen(k)` is the screen after the k-th tap (0 the list opened); the press is made on
// page 1 as the list shows it.
fn demonstrated_on(screen: &dyn Fn(u32) -> Vec<u8>) -> Bench {
    let bench = Bench::new();
    bench.press_at(START_POINT, [start(), screen(0)]);
    bench.press_at(FORWARD_POINT, [screen(0), screen(1)]);
    bench.press_at(FORWARD_POINT, [screen(1), screen(2)]);
    bench.press_at(BACK_POINT, [screen(2), screen(3)]);
    bench.press_at(ECHO_POINT, [page_at(1), detail()]);
    bench.marked(json!({"step": 1, "add": [color("ui/start", SQUARE)]}));
    bench.marked(json!({"step": 5, "add": [color("ui/list", SQUARE)]}));
    bench.marked(json!({"step": 6, "add": [color("ui/detail", SQUARE)]}));
    bench
}

// The screen after the k-th tap of the demonstration: pages 0, 1, 2, then 1 again.
fn shown(k: u32) -> Vec<u8> {
    page_at([0, 1, 2, 1][k as usize])
}

// The demonstration with its three page taps folded into the press step 5.
fn folded_on(screen: &dyn Fn(u32) -> Vec<u8>) -> Bench {
    let bench = demonstrated_on(screen);
    bench.marked(fold(5, 2, FORWARD, BACK));
    bench
}

fn folded() -> Bench {
    folded_on(&shown)
}

// One number as the select's scan holds it, labelled `origin`.
fn labelled(name: &str, value: u64, origin: &str, from: &str) -> Value {
    json!({"name": name, "value": value, "origin": origin, "from": from})
}

// Every number the paged choice writes on this demonstration, in order, by the work order's rules
// and the geometry: the list 80 px and the row 8 px along the axis (the reposition's largest step
// 72), 128 px across; the first forward tap's after loop's interval 100 (measured) and every tap's
// screen captured 800 ms after it (settle 2 x 800 + 100); tolerance max(2, 8 / 10) = 2 and the edge
// margin; the row 40 x 8, 5 cells of it, one across; the frame-change bound 1500, one overlapping
// row and one column (constants); the spacing the list's extents, 80 along the axis (and the
// trailing gap) and 128 across it; three anchors on a page's screen (3 + 2); two coverage viewports;
// three pages, 2 x (3 - 1) = 4 flips; the scan's time (2 + 4 + 1) x 1700 + 5 x 1000; the page step
// 80; the anchor's threshold the recording's default template threshold 0.95, and the page marks'
// the same, the noise of two pages' marks scoring far below 0.92.
fn every_number() -> Value {
    json!([
        labelled(
            "reposition_max_content_step_px",
            72,
            "derived",
            "list_and_row"
        ),
        labelled("settle_interval_ms", 100, "measured", "first_forward_tap"),
        labelled("settle_timeout_ms", 1700, "derived", "fold_taps"),
        labelled("position_tolerance_px", 2, "derived", "row"),
        labelled("edge_margin_px", 2, "derived", "row"),
        labelled("signature_columns", 5, "derived", "row"),
        labelled("signature_rows", 1, "derived", "row"),
        labelled(
            "signature_max_distance_milli",
            1500,
            "default",
            "frame_change_bound"
        ),
        labelled("min_overlap_instances", 1, "default", "generator"),
        labelled("spacing_columns", 1, "default", "generator"),
        labelled("spacing_max_axis_gap_px", 80, "derived", "list_and_row"),
        labelled("spacing_max_trailing_gap_px", 80, "derived", "list_and_row"),
        labelled("spacing_max_cross_lead_px", 128, "derived", "list_and_row"),
        labelled("spacing_max_cross_gap_px", 128, "derived", "list_and_row"),
        labelled("max_instances", 5, "derived", "screens"),
        labelled("max_viewports", 2, "default", "generator"),
        labelled("max_reposition_viewports", 4, "derived", "pages"),
        labelled("max_ms", 16_900, "derived", "scan_moves"),
        labelled("page_step_px", 80, "derived", "list_and_row"),
        labelled(
            "anchor_threshold_milli",
            950,
            "default",
            "recording_defaults"
        ),
        labelled("page_mark_threshold_milli", 950, "derived", "page_marks"),
    ])
}

// The names each page shows, page 0 first: the page order's `seek.members`.
fn members() -> Value {
    json!([
        ["alpha", "bravo", "charlie"],
        ["delta", "echo", "foxtrot"],
        ["golf", "hotel", "india"]
    ])
}

// The page checks, page 0 first.
fn checks() -> Value {
    json!([
        "select/step_02/page_00",
        "select/step_02/page_01",
        "select/step_02/page_02"
    ])
}

// The select operation of the package's task.
fn select_operation(task: &Value) -> &Value {
    task["operations"]
        .as_array()
        .and_then(|operations| {
            operations
                .iter()
                .find(|operation| operation["id"] == "step_02_select")
        })
        .unwrap_or_else(|| panic!("no step_02_select in {task}"))
}

// The work order's main case: three page taps folded with the controls' boxes, each told forward
// or back by its box, the fold keeping both boxes; the paged choice marked: its click the pressed
// row's box, every number by the rules above, each page's names read off its first screen, the
// screen after the tap back showing page 1 again, and the offline entry's run to each page from the
// first one (0, 1 and 2 flips), each stopping early there on the page's first name, and along the
// demonstrated way (one flip back) deciding `echo`; record ready lists nothing; record stop
// generates the select over a scan that seeks its page: no `on_empty` and no mapping of one, its
// variable one key a rule gives, the advance a tap on the forward control and its reverse on the
// back control, the page order's checks cut from each page's screen at the mark's region with the
// page step and `seek {stage, members}`, the start and end checks the first and last pages' marks,
// the bounds, the anchor and page marks' templates with their thresholds and assets; the kernel
// admits it (record stop's self-checks), and lab.selects carries each page's run.
#[test]
fn seekrec_page_taps_fold_and_generate_a_scan_that_seeks_its_page() {
    let bench = folded();
    let press = bench.recording()["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["index"] == 5))
        .expect("the press step")["scan_fold"]
        .clone();
    assert_eq!(press["axis"], "vertical", "{press}");
    assert_eq!(
        press["pages"],
        json!({"forward": FORWARD, "back": BACK}),
        "{press}"
    );
    assert_eq!(
        press["moves"],
        json!([{"step": 2, "direction": "forward"}, {"step": 3, "direction": "forward"},
               {"step": 4, "direction": "back"}]),
        "{press}"
    );

    let marked = bench.marked(json!({"step": 5, "select": paged()}));
    let click = serde_json::to_value(&marked.click).expect("click JSON");
    assert_eq!(click["source"], "select", "{click}");
    assert_eq!(click["rect"], json!(ECHO_ROW), "{click}");
    let select = serde_json::to_value(&marked.select).expect("select JSON");
    assert_eq!(select["self_test"]["status"], "passed", "{select}");
    let scan = &select["scan"];
    assert_eq!(scan["numbers"], every_number(), "{scan}");
    assert_eq!(scan["pages"]["forward"], json!(FORWARD), "{scan}");
    assert_eq!(scan["pages"]["back"], json!(BACK), "{scan}");
    assert_eq!(scan["pages"]["members"], members(), "{scan}");
    let screens = scan["screens"].as_array().expect("the screens");
    assert_eq!(
        screens
            .iter()
            .map(|screen| (
                screen["step"].clone(),
                screen["role"].clone(),
                screen["page"].clone(),
                screen["names"].clone()
            ))
            .collect::<Vec<_>>(),
        [
            (json!(2), json!("first"), json!(0), members()[0].clone()),
            (json!(2), json!("forward"), json!(1), members()[1].clone()),
            (json!(3), json!("forward"), json!(2), members()[2].clone()),
            (json!(4), json!("back"), json!(1), members()[1].clone())
        ],
        "{scan}"
    );
    assert_eq!(
        screens[0]["regions"],
        json!(["list", "row", "anchor", "name", "page_mark"])
    );
    assert_eq!(screens[2]["regions"], json!(["list", "page_mark"]));
    assert_eq!(screens[3]["regions"], json!(["list"]));
    let runs = scan["pages"]["runs"].as_array().expect("the runs");
    assert_eq!(
        runs.iter()
            .map(|run| (
                run["page"].clone(),
                run["name"].clone(),
                run["flips"].clone(),
                run["coverage"].clone(),
                run["decision"]["result"].clone(),
                run["decision"]["name"].clone()
            ))
            .collect::<Vec<_>>(),
        [
            (
                json!(0),
                json!("alpha"),
                json!(0),
                json!("early_stopped"),
                json!("selected"),
                json!("alpha")
            ),
            (
                json!(1),
                json!("delta"),
                json!(1),
                json!("early_stopped"),
                json!("selected"),
                json!("delta")
            ),
            (
                json!(2),
                json!("golf"),
                json!(2),
                json!("early_stopped"),
                json!("selected"),
                json!("golf")
            )
        ],
        "{scan}"
    );
    assert_eq!(scan["outcome"]["coverage"], "early_stopped", "{scan}");
    assert_eq!(scan["outcome"]["positions"], 3, "{scan}");
    assert_eq!(scan["outcome"]["pressed"]["result"], "selected", "{scan}");
    assert_eq!(scan["outcome"]["pressed"]["name"], "echo", "{scan}");
    let closest = &scan["pages"]["marks"]["closest"];
    assert!(
        closest["score_milli"]
            .as_i64()
            .is_some_and(|score| score < 920),
        "{scan}"
    );
    assert!(
        scan["pages"]["marks"]["own"]["score_milli"]
            .as_i64()
            .is_some_and(|score| score >= 980),
        "{scan}"
    );

    let ready = bench.ready();
    assert_eq!(ready["missing"], json!([]), "{ready}");
    assert_eq!(ready["status"], "ready", "{ready}");

    let lab = bench.stopped();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = package(&lab);
    let task = document(
        &entries,
        &format!("resources/operations/{TASK_ID}/task.json"),
    );
    let operation = select_operation(&task);
    assert_eq!(operation["select"].get("on_empty"), None, "{operation}");
    let scan = &operation["select"]["scan"];
    assert_eq!(
        scan["advance"],
        json!({"kind": "rect", "rect": FORWARD, "back_rect": BACK,
               "page_order": {"checks": checks(), "page_step_px": 80,
                              "seek": {"variable": "stage", "members": members()}}}),
        "{scan}"
    );
    assert_eq!(
        scan["reposition"],
        json!({"kind": "rect", "rect": FORWARD, "back_rect": BACK, "max_content_step_px": 72}),
        "{scan}"
    );
    assert_eq!(
        scan["start"],
        json!({"check": "select/step_02/page_00", "rewind": true})
    );
    assert_eq!(scan["end"], json!({"check": "select/step_02/page_02"}));
    assert_eq!(
        scan["bounds"],
        json!({"max_viewports": 2, "max_reposition_viewports": 4, "max_ms": 16_900})
    );
    assert_eq!(scan["track"]["area"], json!(LIST), "{scan}");
    assert_eq!(
        scan["track"]["spacing"],
        json!({"max_axis_gap_px": 80, "columns": 1, "max_trailing_gap_px": 80,
               "max_cross_lead_px": 128, "max_cross_gap_px": 128}),
        "{scan}"
    );
    assert_eq!(scan.get("early_stop"), None, "{scan}");
    // The task's one mapping is the usual ending's: no `on_empty` key is mapped.
    assert_eq!(
        task["scheduling_outcome"]["mappings"]
            .as_array()
            .map(Vec::len),
        Some(1),
        "{task}"
    );
    let layout = &task["candidate_layouts"][0];
    assert_eq!(layout["kind"], "repeated_anchor", "{layout}");
    assert_eq!(layout["anchor"], "select/step_02/anchor", "{layout}");
    assert_eq!(layout["max_instances"], 5, "{layout}");
    assert_eq!(layout["readable_band"], json!(LIST), "{layout}");
    let templates = task["verify_templates"].as_array().expect("the templates");
    let template = |id: &str| {
        templates
            .iter()
            .find(|target| target["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {templates:?}"))
    };
    assert_eq!(template("select/step_02/anchor")["threshold"], 0.95);
    assert_eq!(
        template("select/step_02/anchor")["region"]["rect"],
        json!(LIST)
    );
    for page in 0..3 {
        let mark = template(&format!("select/step_02/page_{page:02}"));
        assert_eq!(mark["threshold"], 0.95, "{mark}");
        assert_eq!(mark["region"]["rect"], json!(MARK), "{mark}");
        assert!(
            entries.contains_key(&format!(
                "resources/operations/{TASK_ID}/assets/select/step_02_page_{page:02}.png"
            )),
            "{:?}",
            entries.keys().collect::<Vec<_>>()
        );
    }
    let control = document(&entries, "control.json");
    let variable = &control["variables"][0];
    assert_eq!(variable["name"], "stage", "{variable}");
    assert_eq!(variable["type"], "ordered", "{variable}");
    assert_eq!(variable["min_count"], 1, "{variable}");
    assert_eq!(variable["max_count"], 1, "{variable}");
    assert_eq!(variable["given_by"], "rule", "{variable}");
    assert_eq!(variable.get("default"), None, "{variable}");
    assert_eq!(
        variable["options"].as_array().map(Vec::len),
        Some(9),
        "{variable}"
    );
    let checked = &lab["selects"][0];
    assert_eq!(checked["op"], "step_02_select", "{checked}");
    assert_eq!(checked["on_empty_key"], Value::Null, "{checked}");
    assert_eq!(checked["scan"]["coverage"], "early_stopped", "{checked}");
    assert_eq!(checked["scan"]["pressed"]["name"], "echo", "{checked}");
    assert_eq!(
        checked["scan"]["seeks"].as_array().map(|runs| runs
            .iter()
            .map(|run| run["flips"].clone())
            .collect::<Vec<_>>()),
        Some(vec![json!(0), json!(1), json!(2)]),
        "{checked}"
    );
    assert_eq!(lab["first_decision"]["status"], "would_click", "{lab}");
}

// The fold's refusals, each writing nothing: a forward control whose box holds no forward tap (the
// first tap, step 2, in neither box) is `tap_outside_controls`; the two boxes swapped, the first tap
// lies on the back control: `back_before_forward`; a tap forward after the tap back (another
// demonstration: forward, back, forward) is `move_after_back`; two boxes that overlap, or `pages`
// beside another step action, are `validation_failed`.
#[test]
fn seekrec_a_tap_outside_both_controls_and_every_other_fold_problem_is_refused() {
    let bench = demonstrated_on(&shown);
    let details = refusal(
        bench.refused(fold(5, 2, rect(80, 104, 20, 20), BACK)),
        LabCode::RecordScanInvalid.as_str(),
        "scan_problem",
        "tap_outside_controls",
    );
    assert_eq!(details["at"], 2, "{details}");
    assert_eq!(details["point"], json!(point(FORWARD_POINT)), "{details}");
    let details = refusal(
        bench.refused(fold(5, 2, BACK, FORWARD)),
        LabCode::RecordScanInvalid.as_str(),
        "scan_problem",
        "back_before_forward",
    );
    assert_eq!(details["at"], 2, "{details}");
    let overlapping = bench.refused(fold(5, 2, FORWARD, rect(100, 100, 10, 10)));
    assert_eq!(
        overlapping.code, "validation_failed",
        "{}",
        overlapping.message
    );
    let beside = bench.refused(json!({"step_action": {
        "kind": "unfold_scan", "step": 5,
        "pages": {"forward": FORWARD, "back": BACK, "axis": "vertical"}}}));
    assert_eq!(beside.code, "validation_failed", "{}", beside.message);

    let again = Bench::new();
    again.press_at(START_POINT, [start(), page_at(0)]);
    again.press_at(FORWARD_POINT, [page_at(0), page_at(1)]);
    again.press_at(BACK_POINT, [page_at(1), page_at(0)]);
    again.press_at(FORWARD_POINT, [page_at(0), page_at(1)]);
    again.press_at(ECHO_POINT, [page_at(1), detail()]);
    let details = refusal(
        again.refused(fold(5, 2, FORWARD, BACK)),
        LabCode::RecordScanInvalid.as_str(),
        "scan_problem",
        "move_after_back",
    );
    assert_eq!(details["at"], 4, "{details}");
}

// The paged request's refusals on the folded demonstration, each writing nothing: the kind `wanted`
// on a fold of page taps `stop_not_of_fold`; an end mark `end_with_seek`; a wanted default
// `wanted_value_with_seek`; an `on_empty_key` `on_empty_with_seek`; no pressed name
// `seek_pressed_missing`; a number of a scrolling select's advance, and a threshold above 1000,
// `validation_failed`.
#[test]
fn seekrec_each_refusal_of_a_paged_request_writes_nothing() {
    let bench = folded();
    let with = |patch: &dyn Fn(&mut Value)| {
        let mut select = paged();
        patch(&mut select);
        json!({"step": 5, "select": select})
    };
    for (value, word) in [
        (
            with(&|select| {
                select["scan"]["stop"] = json!("wanted");
                select["wanted"]["default"] = json!("echo");
            }),
            "stop_not_of_fold",
        ),
        (
            with(&|select| select["scan"]["end"] = json!(rect(100, 90, 16, 6))),
            "end_with_seek",
        ),
        (
            with(&|select| select["wanted"]["default"] = json!("echo")),
            "wanted_value_with_seek",
        ),
        (
            with(&|select| select["on_empty_key"] = json!("stage_absent")),
            "on_empty_with_seek",
        ),
        (
            with(&|select| {
                select
                    .as_object_mut()
                    .expect("the select")
                    .remove("pressed");
            }),
            "seek_pressed_missing",
        ),
    ] {
        refusal(
            bench.refused(value),
            LabCode::RecordSelectInvalid.as_str(),
            "select_problem",
            word,
        );
    }
    for numbers in [
        json!({"advance_duration_ms": 300}),
        json!({"page_mark_threshold_milli": 1001}),
    ] {
        let error = bench.refused(with(&|select| select["scan"]["numbers"] = numbers.clone()));
        assert_eq!(error.code, "validation_failed", "{}", error.message);
    }
}

// Page 2 shows page 1's mark: the two marks score alike on each other's screens, and the self-test
// refuses `seek_page_marks_alike` naming pages 1 and 2, nothing written. On the demonstration as
// shot, a page marks' threshold given as 0.99 leaves a page's own mark (1.0) less than the margin
// above it: `seek_page_mark_unmatched`, nothing written.
#[test]
fn seekrec_page_marks_too_alike_name_their_two_pages_and_a_threshold_too_high_its_page() {
    let alike = folded_on(&|k| {
        let page: u32 = [0, 1, 2, 1][k as usize];
        page_drawn(page.min(1), [3 * page, 3 * page + 1, 3 * page + 2])
    });
    let detail = rejection(
        alike.refused(json!({"step": 5, "select": paged()})),
        "seek_page_marks_alike",
    );
    assert_eq!(detail["pages"], json!([1, 2]), "{detail}");

    let bench = folded();
    let mut select = paged();
    select["scan"]["numbers"] = json!({"page_mark_threshold_milli": 990});
    let detail = rejection(
        bench.refused(json!({"step": 5, "select": select})),
        "seek_page_mark_unmatched",
    );
    assert_eq!(detail["threshold_milli"], 990, "{detail}");
}

// Each page's names, nothing written each time: page 2 shows `delta`, page 1's, in place of
// `india`: `seek_name_on_two_pages` naming `delta` and pages 1 and 2, and `india` on no page; the
// select's names hold `juliet`, which no page shows: `seek_name_on_no_page`; the screen after the tap
// back shows page 1 with `golf` in place of `foxtrot`: `seek_member_unread` naming page 1, `foxtrot`
// missing and `golf` other.
#[test]
fn seekrec_a_name_on_two_pages_on_none_or_a_page_shown_again_otherwise_is_refused() {
    let twice = folded_on(&|k| match k {
        2 => page_drawn(2, [6, 7, 3]),
        _ => shown(k),
    });
    let error = twice.refused(json!({"step": 5, "select": paged()}));
    let detail = rejection(error.clone(), "seek_name_on_two_pages");
    assert_eq!(detail["name"], "delta", "{detail}");
    assert_eq!(detail["pages"], json!([1, 2]), "{detail}");
    let detail = rejection(error, "seek_name_on_no_page");
    assert_eq!(detail["names"], json!(["india"]), "{detail}");

    let bench = folded();
    let detail = rejection(
        bench.refused(json!({"step": 5, "select": paged_of(10)})),
        "seek_name_on_no_page",
    );
    assert_eq!(detail["names"], json!(["juliet"]), "{detail}");

    let again = folded_on(&|k| match k {
        3 => page_drawn(1, [3, 4, 6]),
        _ => shown(k),
    });
    let detail = rejection(
        again.refused(json!({"step": 5, "select": paged()})),
        "seek_member_unread",
    );
    assert_eq!(detail["page"], 1, "{detail}");
    assert_eq!(detail["missing"], json!(["foxtrot"]), "{detail}");
    assert_eq!(detail["other"], json!(["golf"]), "{detail}");
}

// The package of a recording with a paged choice is generated byte for byte again: built twice
// from the same recording by the self-checks that build it, and written by record stop, the three
// are one; its self-checks ran the offline entry to each of the three pages.
#[test]
fn seekrec_the_package_is_generated_byte_for_byte_again_with_a_run_to_each_page() {
    let bench = folded();
    bench.marked(json!({"step": 5, "select": paged()}));
    let recording: LabRecording = serde_json::from_slice(
        &fs::read(recording_path(&bench.state(), RECORD_ID)).expect("step table"),
    )
    .expect("step table JSON");
    let settings = StopSettings {
        game: Some("neutral".to_owned()),
        server: Some("test".to_owned()),
        locale: Some("en-US".to_owned()),
        package_id: None,
        requires: None,
        timeout_ms: None,
        arrival_timeout_ms: DEFAULT_ARRIVAL_TIMEOUT_MS,
        application_arrival_timeout_ms: DEFAULT_APPLICATION_ARRIVAL_TIMEOUT_MS,
    };
    let build = || {
        let plan = generate_plan(&recording, &settings)
            .unwrap_or_else(|error| panic!("the plan: {}: {}", error.code, error.message));
        package_without_cases(&plan, &bench.ocr).expect("the package")
    };
    let first = build();
    let second = build();
    assert!(first == second, "the package was built otherwise again");
    let lab = bench.stopped();
    let written = fs::read(lab["path"].as_str().expect("package path")).expect("package");
    assert!(written == first, "record stop wrote another package");
    assert_eq!(
        lab["selects"][0]["scan"]["seeks"]
            .as_array()
            .map(|runs| runs
                .iter()
                .map(|run| run["name"].clone())
                .collect::<Vec<_>>()),
        Some(vec![json!("alpha"), json!("delta"), json!("golf")]),
        "{lab}"
    );
}

// The taps open the recording (no tap before them), so the press step 4 they fold into (`first` 1)
// is the package's first step: record stop's self-check `first_decision` is the kernel's offline
// entry along the demonstrated way to the pressed page with the pressed name as the rule's value:
// `would_select` of `step_01_select`, `echo`, its value `echo`.
#[test]
fn seekrec_a_paged_choice_on_the_first_step_decides_first_along_its_way() {
    let bench = Bench::new();
    bench.press_at(FORWARD_POINT, [page_at(0), page_at(1)]);
    bench.press_at(FORWARD_POINT, [page_at(1), page_at(2)]);
    bench.press_at(BACK_POINT, [page_at(2), page_at(1)]);
    bench.press_at(ECHO_POINT, [page_at(1), detail()]);
    bench.marked(json!({"step": 4, "add": [color("ui/list", SQUARE)]}));
    bench.marked(json!({"step": 5, "add": [color("ui/detail", SQUARE)]}));
    bench.marked(fold(4, 1, FORWARD, BACK));
    bench.marked(json!({"step": 4, "select": paged()}));
    let lab = bench.stopped();
    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let decision = &lab["first_decision"];
    assert_eq!(decision["status"], "would_select", "{lab}");
    assert_eq!(decision["operation_label"], "step_01_select", "{lab}");
    assert_eq!(decision["name"], "echo", "{lab}");
    assert_eq!(decision["value"], "echo", "{lab}");
}
