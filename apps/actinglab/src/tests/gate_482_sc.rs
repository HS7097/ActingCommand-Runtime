// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 SC (`contracts/package-reference.md`, `package check`): a package written by hand
// whose scan declares a largest step beyond the window of its step (the execution kernel's
// `overlap_window` of the scan's declaration) is admitted, as before, with one warning
// `package_check_scan_step_beyond_overlap` naming the operation and by how many pixels; one whose
// step lies on the window has none.
//
// The package is LIST-A3's fixture (`gate_503_list_a3`), its one list reading's scan given the
// numbers here: cards in one column, 8 px long, at most 12 apart, over a tracking area 56 px long,
// one pair and the tolerance 1, so the window of its step is 56 - 8 - 12 - 1 = 35. Its advance's
// largest step 35 is on it, 36 one pixel past it, 48 (the band less a card, the most admission
// allows) 13 past it. The package is written to a temporary directory; no Runtime, no device, no
// OCR model (the check admits with the metadata-only vision capability).

use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use serde_json::{Value, json};
use std::fs;
use std::io::{Cursor, Write};
use tempfile::TempDir;
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 60;
const SCAN_STEP: &str = "package_check_scan_step_beyond_overlap";
/// The list reading of the fixture package.
const READING: &str = "read_every";

// Deterministic pixel noise, the SEL-L6b gate's.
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

// The anchor template: the noise marker, 8 x 6 px.
fn marker_png() -> Vec<u8> {
    let pixels = (0..6)
        .flat_map(|y| (0..8).flat_map(move |x| noise(x, y)))
        .collect();
    Frame::from_pixels(
        8,
        6,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("marker PNG")
}

fn card_layout() -> Value {
    json!({
        "id": "layout/cards", "page_id": "neutral/list", "kind": "repeated_anchor",
        "anchor": "ui/card", "max_instances": 16, "order": "top_to_bottom",
        "instance_rect": {"x": 0, "y": 0, "width": 16, "height": 8},
        "click": {"x": 2, "y": 1, "width": 4, "height": 4},
        "readable_band": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
        "unknown_identity": "reject",
        "features": [{"name": "member", "value": "identity", "target": "card/name",
                      "offset": {"x": 0, "y": 0},
                      "identity": {
                          "entries": [{"id": "member-a", "aliases": ["alpha"]},
                                      {"id": "member-b", "aliases": ["bravo"]}],
                          "recognition": {"kind": "ocr_aliases", "max_distance": 1,
                                          "minimum_margin": 1,
                                          "minimum_confidence_milli": 800}}}]
    })
}

// The scan of the list reading, its advance's largest step `largest`: the finger moves at most
// 21 px along the axis (from the box at y 40 to the one at y 20, each 1 px high), within every
// largest step here.
fn scan(largest: u32) -> Value {
    json!({
        "identity_feature": "member",
        "axis": "vertical",
        "advance": {"kind": "drag",
                    "from": {"x": 20, "y": 40, "width": 20, "height": 1},
                    "to": {"x": 20, "y": 20, "width": 20, "height": 1},
                    "duration_ms": 300, "min_content_step_px": 12,
                    "max_content_step_px": largest},
        "reposition": {"kind": "drag",
                       "from": {"x": 20, "y": 50, "width": 20, "height": 10},
                       "to": {"x": 20, "y": 8, "width": 20, "height": 10},
                       "duration_ms": 300, "max_content_step_px": 56},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": {"x": 0, "y": 4, "width": WIDTH, "height": 56},
                  "edge_margin_px": 2,
                  "signature": {"rect": {"x": 8, "y": 0, "width": 4, "height": 4},
                                "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": 1,
                  "min_overlap_instances": 1,
                  "spacing": {"max_axis_gap_px": 12, "columns": 1,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    })
}

fn task(largest: u32) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "entry_page": "home",
        "target_page": "done",
        "max_steps": 3,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "listed", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "candidate_layouts": [card_layout()],
        "operations": [
            {"id": "open", "from": "home", "to": "list",
             "click": {"kind": "point", "x": 1, "y": 1},
             "unguarded_trusted_coordinate": true,
             "expect_after": {"page_id": "list", "timeout_ms": 1000}},
            {"id": READING, "from": "list", "to": "list",
             "guard": {"page_id": "list", "target_id": "guard/list",
                       "expected_rect": {"x": 3, "y": 0, "width": 1, "height": 1},
                       "color_probe": "guard/list"},
             "read_list": {"layout_id": "layout/cards", "key_feature": "member",
                           "key_column": "id", "columns": [],
                           "fact_key": "inventory.list.example_kind_b",
                           "valid_for_ms": 86_400_000, "scan": scan(largest)}},
            {"id": "close", "from": "list", "to": "done",
             "click": {"kind": "point", "x": 30, "y": 30},
             "guard": {"page_id": "list", "target_id": "guard/end",
                       "expected_rect": {"x": 2, "y": 0, "width": 1, "height": 1},
                       "color_probe": "guard/end"},
             "expect_after": {"page_id": "done", "timeout_ms": 1000}}
        ]
    })
}

fn pack() -> Value {
    let colour = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": HEIGHT},
        "defaults": {"match_metric": "ccoeff_normed", "color_max_distance": 0.0},
        "targets": [
            colour("page/home", 0, [255, 0, 255]),
            colour("page/list", 0, [255, 0, 0]),
            colour("page/done", 0, [255, 255, 0]),
            colour("check/list_start", 1, [0, 255, 0]),
            colour("check/list_end", 2, [0, 0, 255]),
            colour("guard/list", 3, [0, 255, 0]),
            colour("guard/end", 2, [0, 0, 255]),
            {"type": "template", "id": "ui/card", "template_path": "assets/card.png",
             "region": "full_frame", "threshold": 0.95},
            {"type": "ocr", "id": "card/name",
             "region": {"x": 0, "y": 0, "width": 16, "height": 4},
             "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
             "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.1,
             "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)}
        ],
        "candidate_layouts": [card_layout()]
    })
}

// The package, a zip of the kernel's form, its advance's largest step `largest`.
fn package_zip(largest: u32) -> Vec<u8> {
    let json_bytes = |value: Value| serde_json::to_vec(&value).expect("JSON bytes");
    let pages = ["home", "list", "done"].map(|page| {
        json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
               "optional": [], "forbidden": []})
    });
    let entries = [
        (
            "control.json",
            json_bytes(json!({
                "schema_version": "Lab-1y.control.v2",
                "package_id": "neutral.linear.list",
                "execution_mode": "linear_steps",
                "game": "neutral",
                "server": "test",
                "resolution": {"width": WIDTH, "height": HEIGHT},
                "entry_task_id": "task",
                "capture_interval_ms": 100,
                "step_timeout_ms": 32_000,
                "timeout_ms": 300_000,
                "max_steps": 3
            })),
        ),
        (
            "resources/manifest.json",
            json_bytes(json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (
            "resources/operations/task/task.json",
            json_bytes(task(largest)),
        ),
        ("resources/assets/card.png", marker_png()),
        (
            "resources/recognition/neutral.test.pack.json",
            json_bytes(pack()),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json_bytes(json!({"schema_version": "0.3", "pages": pages})),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in entries {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

// `package check` of the fixture package whose largest step is `largest`, which must admit it; its
// warnings of the code `package_check_scan_step_beyond_overlap`, in order.
fn checked(largest: u32) -> Vec<Value> {
    let temp = TempDir::new().expect("a temporary directory");
    let package = temp.path().join("neutral.linear.list.zip");
    fs::write(&package, package_zip(largest)).expect("the package");
    let result = crate::run_cli(
        [
            "--json",
            "package",
            "check",
            "--package",
            package.to_str().expect("the package's path"),
        ],
        true,
    );
    let envelope = result.envelope_json();
    // The package still passes: the window is no admission check.
    assert_eq!(result.exit_code(), 0, "{largest}: {envelope}");
    let data = result
        .envelope
        .data
        .as_ref()
        .unwrap_or_else(|| panic!("{largest}: no answer: {envelope}"));
    assert_eq!(data["status"], "admitted", "{largest}: {envelope}");
    assert_eq!(
        data["package_id"], "neutral.linear.list",
        "{largest}: {envelope}"
    );
    data["warnings"]
        .as_array()
        .unwrap_or_else(|| panic!("{largest}: no warnings list: {envelope}"))
        .iter()
        .filter(|warning| warning["code"] == SCAN_STEP)
        .cloned()
        .collect()
}

#[test]
fn sc_a_step_past_the_window_is_a_warning_and_the_package_still_passes() {
    // On the window: no warning.
    assert_eq!(checked(35), Vec::<Value>::new());
    // One pixel past it, and the most admission allows: one warning each, naming the reading.
    for (largest, gap_px) in [(36, 1), (48, 13)] {
        let warnings = checked(largest);
        let [warning] = warnings.as_slice() else {
            panic!("{largest}: not one warning: {warnings:?}");
        };
        assert_eq!(warning["category"], "warning", "{largest}: {warning}");
        assert_eq!(
            warning["values"],
            json!({"pack_operation_id": READING, "gap_px": gap_px}),
            "{largest}: {warning}"
        );
    }
}
