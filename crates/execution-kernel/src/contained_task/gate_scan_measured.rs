// SPDX-License-Identifier: AGPL-3.0-only

// SCAN-MEASURED (contracts/business-identity-consensus.md, the select step's budget;
// contracts/selection-graph.md, the scan's deadline; contracts/runtime-config.md, "A scan's need
// from what it measured"). A select step's scan checks the first viewport it reads against its
// layout's declared worst need, and every later one against the smaller of that and the longest
// projection it has measured on the budget clock times the step's margin
// (`StepPacing::scan_margin_milli`, `execution.scan.measured_margin_milli`); a refusal by the
// measured need carries `required_measured`. The step's deadline and admission are unchanged. The
// recognition pack's own time check before each recognition of a projection is reported by the
// sampling's codes: `candidate_sample_budget_insufficient` with that recognition's limit when
// something was left, `candidate_sample_deadline_exceeded` when nothing was; a recognition that
// fails is still `candidate_feature_failed`.
//
// The scans run K-b's list (`gate_463_kbc`): a synthetic linear `neutral` package whose one select
// step reads a list of ten cards over a scan in a 64 x 96 frame, four cards to a viewport, each
// card's name read by one OCR target. Its card layout evaluates 16 instances at most, so its
// declared need is 16 times the name read's timeout: 32 000 ms for a timeout of 2 000 ms. The
// variable wants the last card, which the scan reads on its last coverage viewport (offsets 0, 24,
// 48, 72 and 76). The device keeps its own clock: a pause moves it by its length, and every
// successful candidate evaluation it records by 1 000 ms, so each viewport's projection measures
// 4 000 ms; the scan's settle waits 100 ms before each capture, the first viewport is read at
// 100 ms and each later one 4 200 ms after the one before it (100, 4 300, 8 500, 12 700, 16 900).
// A step whose device hands no margin checks every viewport against the declared need, as before.
//
// The recognition pack compares its own deadline with the wall clock. The device's clock starts
// where a scripted runtime's does, an hour ahead of it, in the scans, so the pack's check never
// decides them; no gate file reads the wall clock itself. The pack's own check is tested on a
// page-graph package of the same frame whose one slot reads a colour mark and then a count by an
// OCR target of 60 000 ms, projected once at the start of a step of 60 000 ms: with the device's
// clock 1 ms behind the wall clock, the pack finds less than 60 000 ms left for the count (and
// more than nothing while the test takes less than a minute to get there); 61 s behind, its
// deadline already passed. The same check decides two runs' paths: the page graph's run of that
// package 90 s behind, whose step observes again without input, and a linear package whose slot's
// open mark stands for a count of 0 (`when_seen`), 45 s behind, whose empty end on a frame with the
// mark is refused its confirmation on a frame without it, where the count is read. The pack's view
// of what is left does not move with the device's clock, so only a read that one frame makes and
// the other does not tells the two frames apart.

use super::tests::scripted::{CLOCK_LEAD, ScriptedFrame, ScriptedRuntime};
use super::*;
use actingcommand_contract::{
    IdentifierIssuer, InputFrameReference, InstanceFactContext, InstanceFactSnapshot,
    TaskSelectionOutcome, TaskSelectionRecord,
};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 96;
// The list area: the frame's rows 4 to 55.
const LIST_TOP: u32 = 4;
const LIST_HEIGHT: u32 = 52;
// The cards on the list, and how far the list scrolls.
const CARDS: u32 = 10;
const MAX_OFFSET: u32 = 12 * CARDS - 44;
const NAMES: [&str; 10] = [
    "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf", "hotel", "india", "juliet",
];
const IDS: [&str; 10] = [
    "card_a", "card_b", "card_c", "card_d", "card_e", "card_f", "card_g", "card_h", "card_i",
    "card_j",
];
// The card the variable wants: the last, on the last coverage viewport.
const CARD_J: &str = "card_j";
const BACKGROUND: [u8; 3] = [30, 31, 32];
const GREEN: [u8; 3] = [0, 255, 0];
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NOW_UNIX_MS: u64 = 1_000_000;
const INSTANCE: &str = "neutral.instance";
const VARIABLE: &str = "card";
const VARIABLE_FACT: &str = "session.dispatch.parameter.card";
const NOT_FOUND: &str = "card_empty";
const DETAIL_PAGE: &str = "neutral/detail";
// The declared advance between its rectangles' centres (no action seed is drawn).
const ADVANCE: InputAction = InputAction::Swipe {
    x1: 30,
    y1: 44,
    x2: 30,
    y2: 20,
    duration_ms: 300,
};
// The name read's timeout and the card layout's declared need with it (16 instances).
const NAME_TIMEOUT_MS: u64 = 2_000;
const CARD_NEED_MS: u64 = 16 * NAME_TIMEOUT_MS;
// What one successful candidate evaluation takes on the device's clock: a viewport's projection
// of four cards measures 4 000 ms.
const EVALUATION: Duration = Duration::from_millis(1_000);
const PROJECTION_MS: u64 = 4 * 1_000;
// The margin of the defaults file, and the largest.
const DEFAULT_MARGIN: u32 = 1_500;
const LARGEST_MARGIN: u32 = 5_000;
// The count layout's one OCR target, its declared need, and the step it is projected in: the
// longest a recognition and a step may declare.
const COUNT_TIMEOUT_MS: u64 = 60_000;
const COUNT_STEP_MS: u64 = 60_000;
// The linear count package whose slot's open mark stands for a count of 0: its count read's
// timeout, half its step's, the key its `pick` ends an empty run with, and the page it ends on.
const SEEN_COUNT_TIMEOUT_MS: u64 = 30_000;
const EMPTY_KEY: &str = "item_empty";
const LIST_PAGE: &str = "neutral/list";
// Where the count slot's open mark (`slot/open`) lies.
const OPEN_MARK: (u32, u32) = (18, 62);

type RunResult = Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>;

// Deterministic pixel noise: the anchor marker.
fn noise(x: u32, y: u32) -> [u8; 3] {
    let mut state = u64::from(y * 64 + x).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ 0x2545_f491;
    let mut next = || {
        state ^= state >> 33;
        state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
        state ^= state >> 33;
        (state & 0xff) as u8
    };
    [next(), next(), next()]
}

// The red level of card k's patch, which the reader reads as its name.
fn patch_level(card: u32) -> u8 {
    u8::try_from(20 + 20 * card).expect("level")
}

fn image(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [u8; 3]) -> Frame {
    let pixel = &pixel;
    Frame::from_pixels(
        width,
        height,
        (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| pixel(x, y)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
}

// What the device shows: the list scrolled by its offset, or the detail page.
#[derive(Clone, Copy)]
enum Shown {
    List(u32),
    Detail,
}

// One pixel of what the device shows: row 0 holds the page (red on the list, blue on the detail
// page), the list's start mark (green at offset 0), its end mark (blue at the last offset) and the
// guard (green); rows 4 to 55 show the cards scrolled by the offset.
fn shown_pixel(shown: Shown, x: u32, y: u32) -> [u8; 3] {
    let Shown::List(offset) = shown else {
        return if (x, y) == (0, 0) {
            [0, 0, 255]
        } else {
            BACKGROUND
        };
    };
    if y == 0 && x < 4 {
        return match x {
            0 => [255, 0, 0],
            1 if offset == 0 => GREEN,
            2 if offset == MAX_OFFSET => [0, 0, 255],
            3 => GREEN,
            _ => BACKGROUND,
        };
    }
    if !(LIST_TOP..LIST_TOP + LIST_HEIGHT).contains(&y) {
        return BACKGROUND;
    }
    let row = y + offset;
    for card in 0..CARDS {
        let top = 10 + 12 * card;
        if (top..top + 6).contains(&row) && (4..12).contains(&x) {
            return noise(x - 4, row - top);
        }
        if (top..top + 4).contains(&row) && (12..16).contains(&x) {
            let red = patch_level(card);
            return [red, 220 - red / 2, 90];
        }
    }
    BACKGROUND
}

fn screen(shown: Shown) -> Frame {
    image(WIDTH, HEIGHT, |x, y| shown_pixel(shown, x, y))
}

// What the device shows with the count slot's open mark green.
fn marked_screen(shown: Shown) -> Frame {
    image(WIDTH, HEIGHT, |x, y| {
        if (x, y) == OPEN_MARK {
            GREEN
        } else {
            shown_pixel(shown, x, y)
        }
    })
}

fn marker_png() -> Vec<u8> {
    image(8, 6, noise).png_for_artifact().expect("marker PNG")
}

// Reads a card's name from the colour of its patch, 8 px right of its anchor; a region without a
// patch reads no text. With `failing`, every read fails as a provider that cannot read does.
#[derive(Debug)]
struct Reader {
    failing: bool,
}

impl VisionProvider for Reader {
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
        if self.failing {
            return Err(VisionProviderError::new(
                VisionProviderErrorCode::Internal,
                "this fixture reads nothing",
            ));
        }
        let x = usize::try_from(request.region.x + 9).expect("x");
        let y = usize::try_from(request.region.y + 1).expect("y");
        let width = usize::try_from(request.frame.width).expect("width");
        let red = request.frame.rgb8_pixels[(y * width + x) * 3];
        let text = (0..CARDS)
            .position(|card| patch_level(card) == red)
            .map_or("", |card| NAMES[card]);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.to_owned(),
            blocks: Vec::new(),
            confidence: Some(0.99),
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

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

fn zip_entries(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(*path, options).expect("zip entry");
        zip.write_all(content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn colour(id: &str, x: u32, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": id, "region": {"x": x, "y": 0, "width": 1, "height": 1},
           "expected": expected})
}

fn ocr(id: &str, region: Value, timeout_ms: u64) -> Value {
    json!({"type": "ocr", "id": id, "region": region, "languages": ["en"],
           "timeout_ms": timeout_ms, "match_mode": "exact", "expected": ["alpha"],
           "case_sensitive": true, "minimum_confidence": 0.8,
           "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256})
}

// The step's guard: the green mark of row 0 on the list.
fn guard() -> Value {
    json!({"page_id": "list", "target_id": "guard/list",
           "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
           "color_probe": "guard/list"})
}

fn pages() -> Value {
    let pages = ["list", "detail"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    json!({"schema_version": "0.3", "pages": pages})
}

// The recognition pack of `targets` beside the page marks, the guard and the list's checks.
fn pack(targets: Vec<Value>, layout: &Value) -> Value {
    let mut all = vec![
        colour("page/list", 0, [255, 0, 0]),
        colour("page/detail", 0, [0, 0, 255]),
        colour("check/list_start", 1, GREEN),
        colour("check/list_end", 2, [0, 0, 255]),
        colour("guard/list", 3, GREEN),
    ];
    all.extend(targets);
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": all,
        "candidate_layouts": [layout]
    })
}

// K-b's `repeated_anchor` card layout: each card names its card, readable in the list area.
fn card_layout() -> Value {
    let entries = IDS
        .iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"id": id, "aliases": [name]}))
        .collect::<Vec<_>>();
    json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": LIST_TOP, "width": WIDTH, "height": LIST_HEIGHT},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 0, "y": 0},
                      "identity": {
                          "entries": entries,
                          "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                          "minimum_margin": 1,
                                          "minimum_confidence_milli": 800}}}]
    })
}

// K-b's scan to the end of the list within `max_ms`, its settle waiting 100 ms before each capture.
fn scan(max_ms: u64) -> Value {
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag",
                    "from": {"x": 20, "y": 40, "width": 20, "height": 8},
                    "to": {"x": 20, "y": 16, "width": 20, "height": 8},
                    "duration_ms": 300, "min_content_step_px": 1, "max_content_step_px": 44},
        "reposition": {"kind": "drag",
                       "from": {"x": 20, "y": 44, "width": 20, "height": 8},
                       "to": {"x": 20, "y": 8, "width": 20, "height": 8},
                       "duration_ms": 300, "max_content_step_px": 52},
        "settle": {"interval_ms": 100, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": LIST_TOP, "width": WIDTH, "height": LIST_HEIGHT},
                  "edge_margin_px": 2,
                  "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 1,
                  "min_overlap_instances": 2,
                  "spacing": {"max_axis_gap_px": 20, "columns": 1,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": true},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 16, "max_reposition_viewports": 8, "max_ms": max_ms}
    })
}

// K-b's policy: the ordered variable `card`, a card it ranks kept and scored by its rank.
fn policy() -> Value {
    let rank = json!({"source": "keyed_fact", "fact_key": VARIABLE_FACT, "key_field": "member",
                      "value_column": "rank", "absent": {"type": "integer", "value": 0}});
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "pick",
        "applies_to": {
            "candidate_layout_id": "layout/cards",
            "outcome_keys": {"selected": "card_selected", "empty": NOT_FOUND,
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "member", "value_type": {"type": "enum_string", "allowed": IDS}}],
        "facts": [{"fact_key": VARIABLE_FACT, "max_age_ms": 31_536_000_000_u64,
                   "minimum_confidence_milli": 1000,
                   "value_type": {"type": "record_list", "key_column": "key",
                                  "columns": {"rank": {"type": "integer"}}}}],
        "gates": [{"gate_id": "wanted.card",
                   "predicate": {"kind": "integer_at_least", "value": rank, "threshold": 1},
                   "on_unknown": {"kind": "abort_evaluation"}}],
        "scoring": [{"term_id": "rank.card", "value": rank, "transform": {"kind": "identity"},
                     "weight_milli": -1000, "on_unknown": {"kind": "abort_evaluation"}}],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

fn mapping(key: &str, page: &str) -> Value {
    json!({"outcome_key": key, "effect": "no_designated_effect", "terminal_pages": [page]})
}

// K-b's linear package: one select step `pick` over the list's scan within `max_ms`, its name read
// timing out at `name_timeout_ms`, the variable wanting the last card.
fn scan_package(name_timeout_ms: u64, max_ms: u64) -> Vec<u8> {
    let layout = card_layout();
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "candidate_layouts": [layout],
        "scheduling_outcome": {"mappings": [mapping("card_selected", "detail"),
                                            mapping(NOT_FOUND, "list")]},
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
            "guard": guard(),
            "select": {"layout_id": "layout/cards", "policy": {"path": "policies/select.json"},
                       "scan": scan(max_ms), "on_empty": {"outcome_key": NOT_FOUND}}
        }]
    });
    let options = IDS
        .iter()
        .zip(NAMES)
        .map(|(id, name)| json!({"value": id, "title": {"en": name}}))
        .collect::<Vec<_>>();
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.scan.measured",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": 32_000,
        "timeout_ms": 300_000,
        "max_steps": 1,
        "variables": [{"name": VARIABLE, "type": "ordered", "title": {"en": "Card"},
                       "options": options, "min_count": 1, "max_count": IDS.len(),
                       "default": [CARD_J]}]
    });
    let targets = vec![
        json!({"type": "template", "id": "ui/card", "template_path": "assets/card.png",
               "region": "full_frame", "threshold": 0.95}),
        ocr(
            "card/name",
            json!({"x": 0, "y": 0, "width": 12, "height": 4}),
            name_timeout_ms,
        ),
    ];
    zip_entries(&[
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&policy()),
        ),
        ("resources/assets/card.png", marker_png()),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack(targets, &layout)),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ])
}

// The count layout: one slot below the list area, whose colour mark `open` is read first and its
// count after it, by an OCR target of `COUNT_TIMEOUT_MS`.
fn count_layout() -> Value {
    json!({
        "id": "layout/counts", "page_id": "neutral/list", "kind": "fixed_slots",
        "features": [
            {"name": "open", "value": "passed"},
            {"name": "count", "value": "ocr_integer",
             "integer": {"min": 0, "max": 999, "minimum_confidence_milli": 800}}
        ],
        "slots": [{"rect": {"x": 16, "y": 60, "width": 40, "height": 24},
                   "click": {"x": 20, "y": 64, "width": 8, "height": 8},
                   "targets": {"open": "slot/open", "count": "count/0"}}]
    })
}

// Every slot with a count of at least 1 is a candidate.
fn count_policy() -> Value {
    json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "counts",
        "applies_to": {"candidate_layout_id": "layout/counts",
                       "outcome_keys": {"selected": "item_selected", "empty": "item_empty",
                                        "insufficient": "item_insufficient",
                                        "ambiguous": "item_ambiguous",
                                        "unknown": "item_unknown"}},
        "fields": [{"name": "count", "value_type": {"type": "integer"}},
                   {"name": "open", "value_type": {"type": "boolean"}}],
        "facts": [],
        "gates": [{"gate_id": "counted",
                   "predicate": {"kind": "integer_at_least",
                                 "value": {"source": "field", "field": "count"},
                                 "threshold": 1},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    })
}

// A page-graph package whose one step `pick` is a single-frame select over the count layout, its
// step timeout the layout's declared need.
fn count_package() -> Vec<u8> {
    let layout = count_layout();
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "target_page": "detail",
        "scheduling_outcome": {"mappings": [mapping("item_selected", "detail")]},
        "candidate_layouts": [layout],
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
            "guard": guard(),
            "select": {"layout_id": "layout/counts", "policy": {"path": "policies/select.json"}}
        }]
    });
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.measured.counts",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": COUNT_STEP_MS,
        "timeout_ms": 300_000
    });
    let targets = vec![
        json!({"type": "color", "id": "slot/open",
               "region": {"x": 18, "y": 62, "width": 1, "height": 1}, "expected": GREEN}),
        ocr(
            "count/0",
            json!({"x": 30, "y": 66, "width": 20, "height": 10}),
            COUNT_TIMEOUT_MS,
        ),
    ];
    zip_entries(&[
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&count_policy()),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack(targets, &layout)),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ])
}

// The count layout whose open mark stands for a count of 0 (`when_seen`): a slot whose mark is seen
// counts 0 and its count is not read; a slot whose mark is not seen has its count read.
fn seen_count_layout() -> Value {
    let mut layout = count_layout();
    layout["features"][1]["integer"]["when_seen"] = json!([{"feature": "open", "value": 0}]);
    layout
}

// A linear package whose one step `pick` is a single-frame select over the count layout whose open
// mark stands for a count of 0, its count read timing out at `SEEN_COUNT_TIMEOUT_MS` within a step
// of `COUNT_STEP_MS`. It declares `on_empty`: no slot counting at least 1 ends the run on the list
// with `EMPTY_KEY`.
fn seen_count_package() -> Vec<u8> {
    let layout = seen_count_layout();
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "list",
        "target_page": "detail",
        "max_steps": 1,
        "candidate_layouts": [layout],
        "scheduling_outcome": {"mappings": [mapping("item_selected", "detail"),
                                            mapping(EMPTY_KEY, "list")]},
        "operations": [{
            "id": "pick", "from": "list", "to": "detail",
            "expect_after": {"page_id": "detail", "timeout_ms": 5000, "interval_ms": 200},
            "guard": guard(),
            "select": {"layout_id": "layout/counts", "policy": {"path": "policies/select.json"},
                       "on_empty": {"outcome_key": EMPTY_KEY}}
        }]
    });
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.linear.measured.counts",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": HEIGHT},
        "entry_task_id": "task",
        "capture_interval_ms": 100,
        "step_timeout_ms": COUNT_STEP_MS,
        "timeout_ms": 300_000,
        "max_steps": 1
    });
    let targets = vec![
        json!({"type": "color", "id": "slot/open",
               "region": {"x": OPEN_MARK.0, "y": OPEN_MARK.1, "width": 1, "height": 1},
               "expected": GREEN}),
        ocr(
            "count/0",
            json!({"x": 30, "y": 66, "width": 20, "height": 10}),
            SEEN_COUNT_TIMEOUT_MS,
        ),
    ];
    zip_entries(&[
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        ("resources/operations/task/task.json", bytes(&task)),
        (
            "resources/operations/task/policies/select.json",
            bytes(&count_policy()),
        ),
        (
            "resources/recognition/neutral.test.pack.json",
            bytes(&pack(targets, &layout)),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages()),
        ),
    ])
}

fn admitted(case: &str, bytes: &[u8], failing: bool) -> PreparedContainedTask {
    PreparedContainedTask::load_with_vision_provider(INSTANCE, bytes, Arc::new(Reader { failing }))
        .unwrap_or_else(|error| panic!("{case}: refused: {error}"))
}

fn snapshot() -> InstanceFactSnapshot {
    InstanceFactSnapshot {
        snapshot_id: "snapshot:test:empty".to_owned(),
        ledger_position: 1,
        context: InstanceFactContext {
            instance_id: INSTANCE.to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        },
        records: Vec::new(),
    }
}

// The device's clock starts where a scripted runtime's starts, an hour ahead of the wall clock: the
// recognition pack's own comparison of its deadline with the wall clock never decides.
fn ahead() -> Instant {
    let mut clock = ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(1, 1, &[BACKGROUND])]]);
    clock.monotonic_now()
}

// The device's clock starts `lag` behind the wall clock, read as a scripted runtime's start less
// its lead: the recognition pack's own comparison finds at least that much less left than the
// device's clock does.
fn behind(lag: Duration) -> Instant {
    ahead()
        .checked_sub(CLOCK_LEAD + lag)
        .expect("the wall clock has run longer than the lag")
}

// The device (see the header): its own clock, the list it shows, the inputs and traces it got.
struct Device {
    base: Instant,
    offset: Duration,
    evaluation: Duration,
    margin_milli: Option<u32>,
    // The observe-only retries its pacing hands each step.
    retries: u32,
    shown: Shown,
    // Whether the count slot's open mark shows: until the device records a decision.
    marked: bool,
    snapshot: InstanceFactSnapshot,
    ids: IdentifierIssuer,
    captured: Vec<InputFrameReference>,
    inputs: Vec<InputAction>,
    traces: Vec<ContainedTaskTrace>,
    // Each target whose recognition it recorded as a success, in order.
    evaluated: Vec<String>,
}

impl Device {
    // The device for a run of `task` whose clock starts at `base`, its pacing handing
    // `margin_milli` and no observe-only retry, the list at its top, no open mark shown.
    fn new(task: &PreparedContainedTask, base: Instant, margin_milli: Option<u32>) -> Self {
        let mut snapshot = snapshot();
        task.default_run_values()
            .overlay(&mut snapshot, NOW_UNIX_MS);
        Self {
            base,
            offset: Duration::ZERO,
            evaluation: EVALUATION,
            margin_milli,
            retries: 0,
            shown: Shown::List(0),
            marked: false,
            snapshot,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            captured: Vec::new(),
            inputs: Vec::new(),
            traces: Vec::new(),
            evaluated: Vec::new(),
        }
    }

    // Each decision record, in order.
    fn records(&self) -> Vec<&TaskSelectionRecord> {
        self.traces
            .iter()
            .filter_map(|trace| match trace {
                ContainedTaskTrace::SelectionEvaluated { selection, .. } => {
                    Some(selection.as_ref())
                }
                _ => None,
            })
            .collect()
    }
}

// The list's offset after a swipe that moves its content by `by` px, within its ends.
fn moved(offset: u32, by: i32) -> u32 {
    let target = i64::from(offset) + i64::from(by);
    u32::try_from(target.clamp(0, i64::from(MAX_OFFSET))).expect("an offset on the list")
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let mut observed = ObservedFrame::from(if self.marked {
            marked_screen(self.shown)
        } else {
            screen(self.shown)
        });
        let frame_id = *self
            .ids
            .mint_frame_id()
            .map_err(|_| "a frame id")?
            .transport();
        let reference = InputFrameReference {
            frame_id,
            width: observed.frame.width,
            height: observed.frame.height,
        };
        observed.input_reference = Some(reference);
        self.captured.push(reference);
        Ok(observed)
    }

    fn committed_input_frame(
        &mut self,
        reference: InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        Ok(self
            .captured
            .contains(&reference)
            .then(|| InputFrameContext::for_test(reference)))
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.shown = match (self.shown, &action) {
            (Shown::List(offset), InputAction::Swipe { y1, y2, .. }) => {
                Shown::List(moved(offset, *y1 - *y2))
            }
            (Shown::List(_), InputAction::Tap { .. }) => Shown::Detail,
            (shown, _) => shown,
        };
        self.inputs.push(action);
        Ok(())
    }

    // A decision recorded takes the open mark away.
    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        if matches!(trace, ContainedTaskTrace::SelectionEvaluated { .. }) {
            self.marked = false;
        }
        self.traces.push(trace);
        Ok(())
    }

    fn sampling_supported(&self) -> bool {
        true
    }

    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        let pacing = StepPacing::new(self.retries);
        Ok(match self.margin_milli {
            Some(margin_milli) => pacing.with_scan_margin_milli(margin_milli),
            None => pacing,
        })
    }

    fn monotonic_now(&mut self) -> Instant {
        self.base + self.offset
    }

    fn pause(&mut self, duration: Duration) {
        self.offset += duration;
    }

    fn selection_state(
        &mut self,
        _request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        Ok(SelectionState::Snapshot {
            snapshot: self.snapshot.clone(),
            now_unix_ms: NOW_UNIX_MS,
        })
    }

    // A recognition that succeeded took `evaluation` of the device's clock.
    fn record_candidate_evaluation(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<TargetEvaluation>,
        _timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        if result.is_ok() {
            self.offset += self.evaluation;
            self.evaluated.push(target_id.to_owned());
        }
        Ok(())
    }

    fn is_bookkeeping_failure(_error: &Self::Error) -> bool {
        false
    }
}

// A run of the scan package `task` whose step's pacing hands `margin_milli`.
fn run(task: &PreparedContainedTask, margin_milli: Option<u32>) -> (RunResult, Device) {
    let mut device = Device::new(task, ahead(), margin_milli);
    let result = task.run(&mut device);
    (result, device)
}

fn failed(case: &str, result: RunResult) -> ContainedTaskError {
    match result {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("{case}: expected a task failure, got {other:?}"),
        Ok(outcome) => panic!("{case}: expected a task failure, the run ended {outcome:?}"),
    }
}

fn value(error: &ContainedTaskError, key: &str) -> Value {
    error.outcome().value(key).cloned().unwrap_or(Value::Null)
}

// The run's normal end on the detail page after its one step, the card selected and tapped.
#[track_caller]
fn assert_selected_and_tapped(case: &str, result: RunResult, device: &Device) {
    let outcome =
        result.unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));
    assert_eq!(
        outcome,
        ContainedTaskOutcome {
            outcome: TaskOutcome::Success,
            final_page: Some(DETAIL_PAGE.to_owned()),
            executed_steps: 1,
            selected_scheduling_outcome: None,
            designated_effect_caps: Vec::new(),
        },
        "{case}"
    );
    let records = device.records();
    assert_eq!(records.len(), 1, "{case}: one decision record");
    assert_eq!(
        records[0].selection_result,
        TaskSelectionOutcome::Selected { count: 1 },
        "{case}"
    );
    assert_eq!(
        device.inputs[..4],
        [ADVANCE; 4],
        "{case}: {:?}",
        device.inputs
    );
    assert!(
        matches!(device.inputs.last(), Some(InputAction::Tap { .. })),
        "{case}: {:?}",
        device.inputs
    );
}

// `candidate_sample_budget_insufficient` with `required_ms` and, when `measured`, the mark that it
// is the scan's measured need; what is left is less than it.
#[track_caller]
fn assert_budget_refusal(case: &str, error: &ContainedTaskError, required_ms: u64, measured: bool) {
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::CandidateSampleBudgetInsufficient.as_str(),
        "{case}: {error}"
    );
    assert_eq!(value(error, "required_ms"), json!(required_ms), "{case}");
    let remaining = value(error, "remaining_ms")
        .as_u64()
        .unwrap_or_else(|| panic!("{case}: remaining_ms: {error}"));
    assert!(remaining < required_ms, "{case}: {remaining} left");
    assert_eq!(
        value(error, "required_measured"),
        if measured { json!(true) } else { Value::Null },
        "{case}"
    );
}

// Test 1, the production case: a scan whose declared need is 32 000 ms within `max_ms` 40 000 ms,
// each of whose projections measures 4 000 ms. Checked against the declared need at every
// viewport, as before, the scan refuses its third viewport (8 500 ms in, 31 500 ms left) after two
// advances, nothing decided. With the default margin 1500, its later viewports need 6 000 ms: it
// reads to the end of the list, selects the last card and taps it.
#[test]
fn scan_measured_a_fast_scan_with_a_large_declared_need_reaches_its_card() {
    let task = admitted(
        "max_ms 40 000",
        &scan_package(NAME_TIMEOUT_MS, 40_000),
        false,
    );

    let case = "the declared need at every viewport";
    let (result, device) = run(&task, None);
    let error = failed(case, result);
    assert_budget_refusal(case, &error, CARD_NEED_MS, false);
    assert_eq!(device.inputs, [ADVANCE; 2], "{case}");
    assert!(device.records().is_empty(), "{case}: nothing decided");

    let case = "the measured need after the first viewport";
    let (result, device) = run(&task, Some(DEFAULT_MARGIN));
    assert_selected_and_tapped(case, result, &device);
}

// Test 2: the first viewport a scan reads has measured nothing, so it is checked against the
// declared need whatever the margin: within `max_ms` equal to that need (32 000 ms, which
// admission takes), the settle's first wait leaves less than it, and the step ends there with the
// declared need, no mark and no input.
#[test]
fn scan_measured_the_first_viewport_is_checked_against_the_declared_need() {
    let task = admitted(
        "max_ms equal to the need",
        &scan_package(NAME_TIMEOUT_MS, CARD_NEED_MS),
        false,
    );
    let case = "the first viewport";
    let (result, device) = run(&task, Some(DEFAULT_MARGIN));
    let error = failed(case, result);
    assert_budget_refusal(case, &error, CARD_NEED_MS, false);
    assert!(device.inputs.is_empty(), "{case}: {:?}", device.inputs);
}

// Test 3: the margin decides the measured need. Within `max_ms` 36 000 ms, the default 1500
// (6 000 ms) reaches the card and taps it; the largest margin, 5000, needs 20 000 ms from the
// second viewport on, less than the declared 32 000, and the fifth viewport (16 900 ms in, 19 100
// ms left) is refused with that need and its mark, after four advances and no tap.
#[test]
fn scan_measured_the_margin_takes_the_need_of_later_viewports() {
    let task = admitted(
        "max_ms 36 000",
        &scan_package(NAME_TIMEOUT_MS, 36_000),
        false,
    );

    let case = "the default margin";
    let (result, device) = run(&task, Some(DEFAULT_MARGIN));
    assert_selected_and_tapped(case, result, &device);

    let case = "the largest margin";
    let (result, device) = run(&task, Some(LARGEST_MARGIN));
    let error = failed(case, result);
    assert_budget_refusal(
        case,
        &error,
        PROJECTION_MS * u64::from(LARGEST_MARGIN) / 1_000,
        true,
    );
    assert_eq!(device.inputs, [ADVANCE; 4], "{case}");
}

// Test 4: a measured need above the declared one takes the declared one. The name read times out
// at 1 000 ms, so the declared need is 16 000 ms, less than the 20 000 ms the largest margin makes
// of a 4 000 ms projection: within `max_ms` 24 000 ms the third viewport (8 500 ms in, 15 500 ms
// left) is refused with the declared need and no mark, after two advances.
#[test]
fn scan_measured_a_measured_need_above_the_declared_one_takes_the_declared_one() {
    let task = admitted(
        "a name read of 1 000 ms",
        &scan_package(1_000, 24_000),
        false,
    );
    let case = "the largest margin over a smaller declared need";
    let (result, device) = run(&task, Some(LARGEST_MARGIN));
    let error = failed(case, result);
    assert_budget_refusal(case, &error, 16 * 1_000, false);
    assert_eq!(device.inputs, [ADVANCE; 2], "{case}");
}

// The count layout's projection at the start of a fresh step of `COUNT_STEP_MS` on a device whose
// clock starts at `base`, as gate_448's run check takes it.
fn project_counts(
    task: &PreparedContainedTask,
    base: Instant,
) -> Result<(), ContainedTaskRunError<&'static str>> {
    let mut device = Device::new(task, base, None);
    let started = device.monotonic_now();
    let timing = ContainedTaskTimingContext::new(
        started,
        started + Duration::from_millis(COUNT_STEP_MS),
        actingcommand_contract::TaskTimingBudgetOrigin::Task,
    );
    let observed = task
        .capture_frame(&mut device, None, None, timing, None, None)?
        .expect("the step's frame shows the list page");
    let operation = &task.program.operations[0];
    let layout = task
        .evaluator
        .candidate_layout("layout/counts")
        .expect("the count layout");
    task.project_transaction(
        &mut device,
        operation,
        &observed,
        layout,
        timing,
        timing.deadline(),
    )
    .map(|_| ())
}

fn refused(
    case: &str,
    projected: Result<(), ContainedTaskRunError<&'static str>>,
) -> ContainedTaskError {
    match projected {
        Err(ContainedTaskRunError::Task(error)) => error,
        Err(other) => panic!("{case}: expected a task failure, got {other:?}"),
        Ok(()) => panic!("{case}: expected a refusal, the projection went on"),
    }
}

// Test 5: the run's check before the recognition passes (60 000 ms left of 60 000), the colour mark
// is read (1 000 ms on the device's clock), and the pack's own check before the count's read finds
// less than 60 000 ms left on the wall clock for its 60 000: `candidate_sample_budget_insufficient`,
// the read's own limit and what the device's clock has left, never the feature failure.
#[test]
fn scan_measured_the_packs_own_check_short_of_a_reads_limit_is_the_budget_code() {
    let task = admitted("the count layout", &count_package(), false);
    let case = "1 ms behind the wall clock";
    let error = refused(
        case,
        project_counts(&task, behind(Duration::from_millis(1))),
    );
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::CandidateSampleBudgetInsufficient.as_str(),
        "{case}: {error}"
    );
    assert_eq!(
        Value::Object(error.outcome().values().clone()),
        json!({"required_ms": COUNT_TIMEOUT_MS, "remaining_ms": COUNT_STEP_MS - 1_000}),
        "{case}"
    );
}

// Test 6: the pack's own check before the first read of the projection finds its deadline passed
// on the wall clock: `candidate_sample_deadline_exceeded`, never the feature failure.
#[test]
fn scan_measured_the_packs_own_check_past_the_deadline_is_the_deadline_code() {
    let task = admitted("the count layout", &count_package(), false);
    let case = "61 s behind the wall clock";
    let error = refused(case, project_counts(&task, behind(Duration::from_secs(61))));
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::CandidateSampleDeadlineExceeded.as_str(),
        "{case}: {error}"
    );
}

// Test 7: a read that fails with time to spare is still the feature failure.
#[test]
fn scan_measured_a_read_that_fails_keeps_the_feature_failure_code() {
    let task = admitted("the count layout read by nothing", &count_package(), true);
    let case = "a provider that reads nothing";
    let error = refused(case, project_counts(&task, ahead()));
    assert_eq!(
        error.code().as_str(),
        actingcommand_recognition_pack::CANDIDATE_FEATURE_FAILED.as_str(),
        "{case}: {error}"
    );
}

// Test 8, a run's single-frame select (the page graph's `pick` over the count layout, its step of
// 60 000 ms): with the device's clock 90 s behind the wall clock the run's own check before the
// projection passes, and the pack's own check before the slot's first read finds the step's window
// passed. That is the sampling's timeout, so the step observes again in a new window, as for the
// run's own timeout, and sends nothing; the new window has passed on the wall clock too, and with
// the one observe-only retry the step's pacing gives spent the run ends with
// `candidate_sample_deadline_exceeded` after that one retry, nothing decided and nothing sent.
#[test]
fn scan_measured_a_single_frame_select_past_the_packs_deadline_is_observed_again_without_input() {
    let task = admitted("the count layout", &count_package(), false);
    let case = "90 s behind the wall clock, one observe-only retry";
    let mut device = Device {
        retries: 1,
        ..Device::new(&task, behind(Duration::from_secs(90)), None)
    };
    let error = failed(case, task.run(&mut device));
    assert_eq!(
        error.code().as_str(),
        ExecutionKernelCode::CandidateSampleDeadlineExceeded.as_str(),
        "{case}: {error}"
    );
    assert_eq!(value(&error, "attempts"), json!(1), "{case}: {error}");
    assert!(device.records().is_empty(), "{case}: nothing decided");
    assert!(device.inputs.is_empty(), "{case}: {:?}", device.inputs);
}

// Test 9, an empty end whose confirmation the pack's own check refuses: the linear `pick` over the
// count layout whose open mark stands for a count of 0, with `on_empty`, its count read 30 000 ms
// in a step of 60 000 ms. The step's frame shows the slot's open mark (its read moves the device's
// clock 1 000 ms), so the slot counts 0 and its count is not read: the decision is `empty` with
// nothing unknown. The device takes the mark away once that decision is recorded, so the frame
// that is to confirm the end shows no mark: the run's own checks find more than 30 000 ms left of
// the step on the device's clock, the mark is read again, and the pack's own check before the
// count's read finds about 15 000 ms left on the wall clock (the device's clock 45 s behind it):
// `candidate_sample_budget_insufficient`, a check of the step's time on that frame. The end stands
// on the step's frame, unconfirmed: Completed on the list with the `on_empty` key, the step's
// frame's `empty` the one record, the mark read twice, the count never read, nothing sent.
#[test]
fn scan_measured_an_empty_end_the_pack_refuses_to_confirm_for_time_stands_on_its_frame() {
    let task = admitted("the seen count layout", &seen_count_package(), false);
    let case = "45 s behind the wall clock, the mark gone after the decision";
    let mut device = Device {
        marked: true,
        ..Device::new(&task, behind(Duration::from_secs(45)), None)
    };
    let outcome = task
        .run(&mut device)
        .unwrap_or_else(|error| panic!("{case}: expected a normal end, got {error:?}"));
    assert_eq!(
        outcome,
        ContainedTaskOutcome {
            outcome: TaskOutcome::Success,
            final_page: Some(LIST_PAGE.to_owned()),
            executed_steps: 1,
            selected_scheduling_outcome: Some(EMPTY_KEY.to_owned()),
            designated_effect_caps: Vec::new(),
        },
        "{case}"
    );
    let records = device.records();
    let [record] = records.as_slice() else {
        panic!("{case}: one decision record, got {}", records.len());
    };
    assert_eq!(
        record.selection_result,
        TaskSelectionOutcome::Empty,
        "{case}"
    );
    assert_eq!(record.outcome_key, EMPTY_KEY, "{case}");
    let reads = |target: &str| {
        device
            .evaluated
            .iter()
            .filter(|evaluated| evaluated.as_str() == target)
            .count()
    };
    assert_eq!(
        (reads("slot/open"), reads("count/0")),
        (2, 0),
        "{case}: {:?}",
        device.evaluated
    );
    assert!(device.inputs.is_empty(), "{case}: {:?}", device.inputs);
}
