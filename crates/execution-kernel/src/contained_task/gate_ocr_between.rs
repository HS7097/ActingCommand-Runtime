// SPDX-License-Identifier: AGPL-3.0-only

// An OCR field whose region lies between two templates (`contracts/ocr-fields.md`, "A region
// between two templates"). Each package goes through `PreparedContainedTask::load`, which admits
// the field's target (`validate_post_admission_ocr_target`). A synthetic `neutral` package of the
// 200 x 120 base: one page told by a red first pixel, two 24 x 18 noise icons (each the anchor of
// one side, `unique`), and a three-digit reading between them. A scripted provider reads the
// digits whose whole cells its region holds: three 14 x 16 cells 30, 46 and 62 right of the left
// icon's left edge and 2 below its top. The region: the left icon's right edge plus 2 to the
// right icon's left edge less 2, its top the left icon's, 20 tall, at least 20 wide.
//
// Under a display rule (`contracts/display-adapter.md`, sections 2 to 4 and 8) the device frame
// shows a scale frame twice its size, each scale-frame pixel a 2 x 2 block, which the frame gate's
// one resample (area average) brings back exactly. The game draws the left icon in the first third
// across and the right one in the last, so the right one moves by the whole room across while the
// left one stays. Recognition reads the scale frame, the field's region placed between the two
// icons where they were found, its lengths in base pixels; the field's evidence names the device
// frame, both anchors' boxes and the region read doubled, the declared insets, top offset and least
// width as declared.

use super::unique_tests::encode_png;
use super::*;
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrExecutionProviderKind, OcrProviderObservation,
    OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock, VisionProviderError,
    VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use std::sync::Mutex;
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 200;
const HEIGHT: u32 = 120;
const ICON_WIDTH: u32 = 24;
const ICON_HEIGHT: u32 = 18;
const LEFT_SEED: u64 = 0x0b17_0101;
const RIGHT_SEED: u64 = 0x0b17_0102;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// An icon's gray values, row-major: neutral noise with no 0.
fn icon_values(seed: u64) -> Vec<u8> {
    let mut state = seed;
    (0..ICON_WIDTH * ICON_HEIGHT)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 33) % 255 + 1) as u8
        })
        .collect()
}

fn icon_png(seed: u64) -> Vec<u8> {
    let values = icon_values(seed);
    encode_png(ICON_WIDTH, ICON_HEIGHT, |x, y| {
        [values[(y * ICON_WIDTH + x) as usize]; 3]
    })
}

/// A device frame `device` showing a scale frame `scale` times smaller, each of its pixels a
/// `scale` x `scale` block: the page's red first pixel, the left icon at `left` and the right one
/// at `right` of the scale frame.
fn frame_on(device: (u32, u32), scale: u32, left: (u32, u32), right: (u32, u32)) -> Frame {
    let (width, height) = device;
    let mut pixels = vec![0_u8; (width * height * 3) as usize];
    let mut paint = |x: u32, y: u32, value: [u8; 3]| {
        for row in y * scale..(y + 1) * scale {
            for column in x * scale..(x + 1) * scale {
                let start = ((row * width + column) * 3) as usize;
                pixels[start..start + 3].copy_from_slice(&value);
            }
        }
    };
    paint(0, 0, [255, 0, 0]);
    for (seed, (x0, y0)) in [(LEFT_SEED, left), (RIGHT_SEED, right)] {
        let values = icon_values(seed);
        for y in 0..ICON_HEIGHT {
            for x in 0..ICON_WIDTH {
                paint(x0 + x, y0 + y, [values[(y * ICON_WIDTH + x) as usize]; 3]);
            }
        }
    }
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
}

/// The base's page with the left icon at `(left, 30)` and the right one at `(right, 30)`.
fn frame(left: u32, right: u32) -> Frame {
    frame_on((WIDTH, HEIGHT), 1, (left, 30), (right, 30))
}

/// The reading's three digit cells, 14 by 16, beside the left icon at `left`: 30, 46 and 62 right
/// of its left edge and 2 below its top.
fn printed_cells(left: (u32, u32)) -> Vec<(PackRect, char)> {
    let (x0, y0) = (left.0 as i32, left.1 as i32);
    [(30, '8'), (46, '5'), (62, '0')]
        .into_iter()
        .map(|(x, digit)| {
            (
                PackRect {
                    x: x0 + x,
                    y: y0 + 2,
                    width: 14,
                    height: 16,
                },
                digit,
            )
        })
        .collect()
}

/// Reads the digits whose whole cells the request's region holds, printed beside the left icon at
/// `left` of the frame recognition reads, and logs every region.
#[derive(Debug)]
struct PrintedCells {
    left: (u32, u32),
    regions: Mutex<Vec<PackRect>>,
}

impl PrintedCells {
    fn beside(left: (u32, u32)) -> Self {
        Self {
            left,
            regions: Mutex::new(Vec::new()),
        }
    }

    fn regions(&self) -> Vec<PackRect> {
        self.regions.lock().expect("region log").clone()
    }
}

impl VisionProvider for PrintedCells {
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
        self.read_text_with_execution_evidence(request)
            .map(|observation| observation.result)
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let region = request.region;
        let call = {
            let mut regions = self.regions.lock().expect("region log");
            regions.push(region);
            regions.len()
        };
        let text = printed_cells(self.left)
            .iter()
            .filter(|(cell, _)| {
                cell.x >= region.x
                    && cell.y >= region.y
                    && cell.x + cell.width <= region.x + region.width
                    && cell.y + cell.height <= region.y + region.height
            })
            .map(|(_, digit)| *digit)
            .collect::<String>();
        Ok(OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.clone(),
                blocks: vec![OcrProviderTextBlock {
                    text,
                    rect: region,
                    confidence: Some(0.9),
                }],
                confidence: Some(0.9),
                detection: None,
            },
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: format!("call-{call}"),
                session_id: "session-1".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: "PP-OCRv6_medium".to_owned(),
                model_sha256: MODEL_SHA256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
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

/// A zero-input fields task of schema 0.9: the page `panel` is its target, field and terminal
/// page; its one field is required.
fn task() -> Value {
    json!({
        "schema_version": "0.9", "task_id": "task", "game": "neutral", "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT}, "target_page": "panel",
        "post_admission_ocr": {
            "mode": "fields_v1", "page_ids": ["panel"],
            "fields": [{"id": "reading", "group": "snapshot", "target_id": "text/reading",
                        "required": true, "privacy": "public", "trim": "whitespace_v1",
                        "value": {"type": "unsigned_integer", "min": 0, "max": 9999}}],
            "limits": {"max_frames": 1, "max_items": 8, "max_string_bytes": 64,
                       "max_total_bytes": 4096, "max_truth_entries": 8},
            "outcome_key": "fields_recorded"
        },
        "scheduling_outcome": {"mappings": [{"outcome_key": "fields_recorded",
            "effect": "no_designated_effect", "terminal_pages": ["panel"]}]},
        "operations": []
    })
}

fn package() -> Vec<u8> {
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.fields.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 30_000,
        "timeout_ms": 60_000
    });
    let icon = |id: &str, path: &str| {
        json!({"type": "template", "id": id, "template_path": path, "region": "full_frame",
               "threshold": 0.9, "unique": {"margin_milli": 1}})
    };
    let pack = json!({
        "schema_version": "0.7", "game": "neutral", "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/panel",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
            icon("icon/left", "assets/left.png"),
            icon("icon/right", "assets/right.png"),
            {"type": "ocr", "id": "text/reading",
             "region": {"mode": "between_templates",
                        "left": {"anchor_target_id": "icon/left", "inset": 2},
                        "right": {"anchor_target_id": "icon/right", "inset": 2},
                        "top": {"from": "left", "offset": 0}, "height": 20, "min_width": 20},
             "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["850"],
             "case_sensitive": false, "minimum_confidence": 0.5,
             "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256}
        ]
    });
    let pages = json!({"schema_version": "0.3", "pages": [
        {"id": "neutral/panel", "required": ["page/panel"], "optional": [], "forbidden": []}
    ]});
    let bytes = |value: &Value| serde_json::to_vec(value).expect("JSON bytes");
    let entries = [
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task())),
        ("resources/assets/left.png", icon_png(LEFT_SEED)),
        ("resources/assets/right.png", icon_png(RIGHT_SEED)),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in &entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

/// A device that always shows one frame, under the run's display rule `layout` when there is one,
/// and records every trace and input.
struct ShowRuntime {
    frame: Frame,
    layout: Option<StandardPackDisplayLayout>,
    traces: Vec<ContainedTaskTrace>,
    inputs: Vec<InputAction>,
}

impl ContainedTaskRuntime for ShowRuntime {
    type Error = &'static str;

    fn display_layout(&self) -> Option<&StandardPackDisplayLayout> {
        self.layout.as_ref()
    }

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        Ok(self
            .frame
            .try_clone()
            .expect("copy the fixture frame")
            .into())
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inputs.push(action);
        Ok(())
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.traces.push(trace);
        Ok(())
    }
}

impl ShowRuntime {
    /// The one field of the run's fields report.
    fn field(&self) -> &OcrFieldResult {
        self.traces
            .iter()
            .find_map(|trace| match trace {
                ContainedTaskTrace::PostAdmissionOcrFields { report } => {
                    Some(&report.records[0].fields[0])
                }
                _ => None,
            })
            .expect("the fields report")
    }
}

/// A run's result, with the device and the provider afterwards.
type Ran = (
    Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
    ShowRuntime,
    Arc<PrintedCells>,
);

/// The package admitted and run on `frame` under the display rule `layout`, the reading printed
/// beside the left icon at `left` of the frame recognition reads.
fn run_on(frame: Frame, layout: Option<StandardPackDisplayLayout>, left: (u32, u32)) -> Ran {
    let provider = Arc::new(PrintedCells::beside(left));
    let vision: Arc<dyn VisionProvider> = provider.clone();
    let prepared = match PreparedContainedTask::load_with_vision_provider(
        "neutral.instance",
        &package(),
        vision,
    ) {
        Ok(prepared) => prepared,
        Err(error) => panic!("refused: {error}"),
    };
    assert!(prepared.has_ocr_fields(), "fields");
    let mut runtime = ShowRuntime {
        frame,
        layout,
        traces: Vec::new(),
        inputs: Vec::new(),
    };
    let result = prepared.run(&mut runtime);
    (result, runtime, provider)
}

/// The package admitted and run on a frame of its base with the left icon at x `left` and the
/// right one at x `right`.
fn run(left: u32, right: u32) -> Ran {
    run_on(frame(left, right), None, (left, 30))
}

// The icons at x 20 and 120: the field reads from 46 to 118, every digit, and its evidence names
// both anchors and no single one.
#[test]
fn between_a_field_reads_between_its_two_anchors() {
    let (result, runtime, provider) = run(20, 120);

    let outcome = result.expect("the fields task succeeds");
    assert_eq!(outcome.outcome, TaskOutcome::Success);
    let region = PackRect {
        x: 46,
        y: 30,
        width: 72,
        height: 20,
    };
    assert_eq!(provider.regions(), [region]);
    let field = runtime.field();
    assert_eq!(field.value, Some(OcrFieldValue::UnsignedInteger(850)));
    let evidence = field.region.as_ref().expect("region evidence");
    assert_eq!(
        evidence.roi,
        Some(actingcommand_contract::OcrRegionRect {
            x: 46,
            y: 30,
            width: 72,
            height: 20,
        })
    );
    assert_eq!(evidence.anchor_target_id, None);
    let between = evidence.between.as_ref().expect("both anchors");
    assert_eq!(
        (
            between.left.anchor_match.rect.x,
            between.right.anchor_match.rect.x
        ),
        (20, 120)
    );
    assert!(runtime.inputs.is_empty(), "zero inputs");
}

// The right icon at x 60: 12 between the bounds, below the least width 20. The required field is
// not read, the task ends in the named failure, the evidence says `region_too_narrow`, and no
// fixed box is read in its place.
#[test]
fn between_a_field_too_narrow_ends_in_the_named_failure_with_no_read() {
    let (result, runtime, provider) = run(20, 60);

    let Err(ContainedTaskRunError::Task(error)) = result else {
        panic!("a required field too narrow fails the task");
    };
    assert_eq!(
        error.code().as_str(),
        "contained_task_ocr_fields_unresolved"
    );
    assert!(provider.regions().is_empty(), "no provider call");
    let field = runtime.field();
    assert_eq!(field.reason, OcrFieldReason::RegionUnresolved);
    assert_eq!(field.value, None);
    let evidence = field.region.as_ref().expect("region evidence");
    assert_eq!(
        evidence.unresolved,
        Some(actingcommand_contract::OcrRegionUnresolvedReason::RegionTooNarrow)
    );
    assert_eq!(evidence.roi, None);
    let between = evidence.between.as_ref().expect("both anchors");
    assert!(between.left.anchor_match.passed && between.right.anchor_match.passed);
}

/// A rule of the game's, on the screen, scaling by `scale_by` (`height` or `width`).
fn rule(scale_by: &str) -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": scale_by, "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 16}
    }))
    .expect("display declaration")
}

/// An instance's rule, on the screen, by the factor 2 (2000 thousandths).
fn rule_by_factor_two() -> StandardPackDisplayLayout {
    let mut by_factor = rule("height");
    by_factor.scale.by = actingcommand_contract::DisplayScaleBy::Factor;
    by_factor.scale.factor_milli = Some(2000);
    by_factor
}

/// The box of an icon at `at` of the scale frame.
fn icon_at(at: (u32, u32)) -> PackRect {
    PackRect {
        x: at.0 as i32,
        y: at.1 as i32,
        width: ICON_WIDTH as i32,
        height: ICON_HEIGHT as i32,
    }
}

/// A scale-frame rectangle as the evidence of a device frame twice as large names it.
fn doubled(rect: PackRect) -> actingcommand_contract::OcrRegionRect {
    actingcommand_contract::OcrRegionRect {
        x: 2 * rect.x,
        y: 2 * rect.y,
        width: 2 * rect.width,
        height: 2 * rect.height,
    }
}

// Three rules, each on a device frame showing a scale frame half its size (s = 2), the left icon
// in the first third across and the right one in the last:
// - by height on 520 x 240: the scale frame 260 x 120, a room of 60 across; the right icon, at 150
//   of the base, is found at 210;
// - by width on 400 x 200: the scale frame 200 x 100, a room of -20 down and none across; both
//   icons, in the last third down at 90 of the base, are found at 70;
// - by the factor 2, an instance's rule, on 300 x 240: the scale frame 150 x 120, a room of -50
//   across; the right icon, at 150 of the base, is found at 100.
// Each time the field reads from the left icon's right edge plus 2 to the right icon's left edge
// less 2, where they were found: the base's 102 wide and the room across (162, 102 and 52), 20
// tall from the left icon's top, every digit. Its evidence names the device frame, both anchors'
// boxes and the region read doubled, so that the region still lies the insets doubled (4) from
// each anchor's box, as tall as its height doubled (40) and at its top's offset doubled (0) from
// the left one; the insets, the top's offset and the least width stay as declared.
#[test]
fn between_a_field_on_a_translated_frame_reads_where_its_anchors_were_found() {
    for (case, layout, device, left, right, room) in [
        (
            "by height",
            rule("height"),
            (520, 240),
            (20, 30),
            (210, 30),
            60,
        ),
        (
            "by width",
            rule("width"),
            (400, 200),
            (20, 70),
            (150, 70),
            0,
        ),
        (
            "by the factor 2",
            rule_by_factor_two(),
            (300, 240),
            (20, 30),
            (100, 30),
            -50,
        ),
    ] {
        let (result, runtime, provider) =
            run_on(frame_on(device, 2, left, right), Some(layout), left);

        let outcome = result.unwrap_or_else(|error| panic!("{case}: {error:?}"));
        assert_eq!(outcome.outcome, TaskOutcome::Success, "{case}");
        let (left_box, right_box) = (icon_at(left), icon_at(right));
        let region = PackRect {
            x: left_box.x + left_box.width + 2,
            y: left_box.y,
            width: right_box.x - 2 - (left_box.x + left_box.width + 2),
            height: 20,
        };
        assert_eq!(
            region.width,
            102 + room,
            "{case}: the base's width and the room"
        );
        assert_eq!(provider.regions(), [region], "{case}");
        let field = runtime.field();
        assert_eq!(
            field.value,
            Some(OcrFieldValue::UnsignedInteger(850)),
            "{case}"
        );
        let evidence = field.region.as_ref().expect("region evidence");
        assert_eq!(
            (evidence.frame_width, evidence.frame_height),
            device,
            "{case}"
        );
        assert_eq!(evidence.roi, Some(doubled(region)), "{case}");
        assert_eq!(
            (evidence.width, evidence.height),
            (2 * region.width, 40),
            "{case}"
        );
        assert_eq!(evidence.anchor_target_id, None, "{case}");
        let anchors = evidence.between.as_ref().expect("both anchors");
        let (left_match, right_match) = (
            anchors.left.anchor_match.rect,
            anchors.right.anchor_match.rect,
        );
        assert_eq!(
            (left_match, right_match),
            (doubled(left_box), doubled(right_box)),
            "{case}"
        );
        assert!(
            anchors.left.anchor_match.passed && anchors.right.anchor_match.passed,
            "{case}"
        );
        let roi = evidence.roi.expect("the region read");
        assert_eq!(
            roi.x - (left_match.x + left_match.width),
            2 * anchors.left.inset,
            "{case}"
        );
        assert_eq!(
            right_match.x - (roi.x + roi.width),
            2 * anchors.right.inset,
            "{case}"
        );
        assert_eq!(roi.y - left_match.y, 2 * anchors.top_offset, "{case}");
        assert_eq!(roi.height, 2 * 20, "{case}");
        assert_eq!(
            (
                anchors.left.inset,
                anchors.right.inset,
                anchors.top_from,
                anchors.top_offset,
                anchors.min_width
            ),
            (2, 2, actingcommand_contract::OcrBetweenSide::Left, 0, 20),
            "{case}"
        );
        assert!(runtime.inputs.is_empty(), "{case}: zero inputs");
    }
}

// The icons at 20 and 140 of the base: on the base the field reads 92 wide between them. By the
// factor 2 on 240 x 240 (the scale frame 120 x 120, a room of -80 across) the right icon, in the
// last third, is found at 60: the bounds lie 12 apart, below the least width 20, which stays base
// pixels. The required field is not read and the task ends in the named failure,
// `region_too_narrow`; its evidence names the device frame, both anchors' boxes doubled, and the
// declared least width and height.
#[test]
fn between_a_field_whose_anchors_close_in_under_a_negative_room_is_too_narrow() {
    let (result, _, provider) = run(20, 140);
    assert!(result.is_ok(), "the base reads it");
    assert_eq!(
        provider.regions(),
        [PackRect {
            x: 46,
            y: 30,
            width: 92,
            height: 20,
        }]
    );

    let (result, runtime, provider) = run_on(
        frame_on((240, 240), 2, (20, 30), (60, 30)),
        Some(rule_by_factor_two()),
        (20, 30),
    );
    let Err(ContainedTaskRunError::Task(error)) = result else {
        panic!("a required field too narrow fails the task");
    };
    assert_eq!(
        error.code().as_str(),
        "contained_task_ocr_fields_unresolved"
    );
    assert!(provider.regions().is_empty(), "no provider call");
    let field = runtime.field();
    assert_eq!(field.reason, OcrFieldReason::RegionUnresolved);
    assert_eq!(field.value, None);
    let evidence = field.region.as_ref().expect("region evidence");
    assert_eq!(
        evidence.unresolved,
        Some(actingcommand_contract::OcrRegionUnresolvedReason::RegionTooNarrow)
    );
    assert_eq!((evidence.frame_width, evidence.frame_height), (240, 240));
    assert_eq!(evidence.roi, None);
    assert_eq!((evidence.width, evidence.height), (20, 20));
    let anchors = evidence.between.as_ref().expect("both anchors");
    assert_eq!(anchors.left.anchor_match.rect, doubled(icon_at((20, 30))));
    assert_eq!(anchors.right.anchor_match.rect, doubled(icon_at((60, 30))));
    assert!(anchors.left.anchor_match.passed && anchors.right.anchor_match.passed);
    assert!(runtime.inputs.is_empty(), "zero inputs");
}
