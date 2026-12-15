// SPDX-License-Identifier: AGPL-3.0-only

// An OCR field whose region lies between two templates (`contracts/ocr-fields.md`, "A region
// between two templates"). Each package goes through `PreparedContainedTask::load`, which admits
// the field's target (`validate_post_admission_ocr_target`). A synthetic `neutral` package: one
// page told by a red first pixel, two noise icons (each the anchor of one side, `unique`), and a
// three-digit reading between them. A scripted provider reads the digits whose whole cells its
// region holds. The region: the left icon's right edge plus 2 to the right icon's left edge less
// 2, its top the left icon's, 20 tall, at least 20 wide.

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

/// The page with the left icon at `(left, 30)` and the right one at `(right, 30)`.
fn frame(left: u32, right: u32) -> Frame {
    let mut pixels = vec![0_u8; (WIDTH * HEIGHT * 3) as usize];
    pixels[0..3].copy_from_slice(&[255, 0, 0]);
    for (seed, x0) in [(LEFT_SEED, left), (RIGHT_SEED, right)] {
        let values = icon_values(seed);
        for y in 0..ICON_HEIGHT {
            for x in 0..ICON_WIDTH {
                let start = (((30 + y) * WIDTH + x0 + x) * 3) as usize;
                pixels[start..start + 3]
                    .copy_from_slice(&[values[(y * ICON_WIDTH + x) as usize]; 3]);
            }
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
}

/// The reading's three digit cells, 14 by 16 at x 50, 66 and 82 and y 32.
fn printed_cells() -> Vec<(PackRect, char)> {
    [(50, '8'), (66, '5'), (82, '0')]
        .into_iter()
        .map(|(x, digit)| {
            (
                PackRect {
                    x,
                    y: 32,
                    width: 14,
                    height: 16,
                },
                digit,
            )
        })
        .collect()
}

/// Reads the digits whose whole cells the request's region holds, and logs every region.
#[derive(Debug, Default)]
struct PrintedCells {
    regions: Mutex<Vec<PackRect>>,
}

impl PrintedCells {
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
        let text = printed_cells()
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

/// A device that always shows one frame and records every trace and input.
struct ShowRuntime {
    frame: Frame,
    traces: Vec<ContainedTaskTrace>,
    inputs: Vec<InputAction>,
}

impl ContainedTaskRuntime for ShowRuntime {
    type Error = &'static str;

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

/// The package admitted and run on a frame with the left icon at x `left` and the right one at x
/// `right`.
fn run(left: u32, right: u32) -> Ran {
    let provider = Arc::new(PrintedCells::default());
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
        frame: frame(left, right),
        traces: Vec::new(),
        inputs: Vec::new(),
    };
    let result = prepared.run(&mut runtime);
    (result, runtime, provider)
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
