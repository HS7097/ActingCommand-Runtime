// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.200 (`contracts/display-adapter.md` section 5, "The far edges"), through the host's
//! real entries: a run on a display whose side, divided by the instance's factor, is rounded up, with
//! a recognition target and a press at that far edge. Until then the first page a run recognised there
//! ended it: the target's region, brought back to the device, reached past the frame and the ledger's
//! content check refused the record (`invalid_task_recognition_targets`).
//!
//! The run hosts are Workflow #392 DA-2b-B's (their frames show the page of their input count in
//! their 3x3 top-left block and are black elsewhere) on 2400x1080, the package's base 1280x720. Every
//! expected pixel is worked out by hand from the factor, never by the code under test.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da3::run;
use super::*;
use actingcommand_contract::RecognizedTarget;
use serde_json::{Value, json};

/// The run hosts' one instance, which Workflow #392 DA-3's `run` presses on.
const RUN_ALIAS: &str = "neutral.instance";
/// Every host's display.
const SIZE: (u32, u32) = (2400, 1080);
/// The colours the run hosts' frames show before any input and after one.
const HOME: [u8; 3] = [255, 0, 0];
const TERMINAL: [u8; 3] = [0, 255, 0];
/// What their frames show everywhere else.
const BLACK: [u8; 3] = [0, 0, 0];

/// A package of the pages `home` and `terminal`, each requiring its own mark at (0, 0) and the
/// black one-pixel colour target `edge` at the base pixel `at`, and of one tap from `home` to
/// `terminal` drawn in that pixel.
fn edge_package((x, y): (u32, u32)) -> Vec<u8> {
    let space = json!({"width": 1280, "height": 720});
    let pixel = json!({"x": x, "y": y, "width": 1, "height": 1});
    let mut click = pixel.clone();
    click["kind"] = json!("rect");
    let control = json!({
        "schema_version": "Lab-1y.control.v1",
        "package_id": "neutral.test.edge",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
        "max_steps": 2
    });
    let task = json!({
        "schema_version": "0.6",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [
            {"id": "press", "from": "home", "to": "terminal", "click": click,
             "unguarded_trusted_coordinate": true, "retryable": false}
        ]
    });
    let colour = |id: &str, region: &Value, expected: [u8; 3]| json!({"type": "color", "id": id, "region": region, "expected": expected});
    let mark = json!({"x": 0, "y": 0, "width": 1, "height": 1});
    let recognition = json!({
        "schema_version": "0.3",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("page/home", &mark, HOME),
            colour("page/terminal", &mark, TERMINAL),
            colour("edge", &pixel, BLACK)
        ]
    });
    let page = |id: &str, target: &str| json!({"id": id, "required": [target, "edge"], "optional": [], "forbidden": []});
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            page("neutral/home", "page/home"),
            page("neutral/terminal", "page/terminal")
        ]
    });
    let manifest = json!({"schema_version": "0.3", "entry_task_id": "task"});
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in [
        ("control.json", control),
        ("resources/manifest.json", manifest),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

/// One completed recognition as the ledger holds it: the page it matched, its frame's size and its
/// targets.
#[derive(Debug)]
struct Recognition {
    page: Option<String>,
    frame: (u32, u32),
    targets: Vec<RecognizedTarget>,
}

/// Every completed recognition of `host`'s ledger, in order.
fn recognitions(host: &RuntimeHost) -> Vec<Recognition> {
    host.query_persisted_events_for_test(EventQuery {
        event_type: Some(EventType::TaskRecognitionCompleted),
        ..EventQuery::default()
    })
    .expect("the recognition records")
    .iter()
    .filter_map(|event| match event.payload() {
        EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
            TaskSemanticFact::RecognitionCompleted {
                matched_page,
                frame_width,
                frame_height,
                targets,
                ..
            } => Some(Recognition {
                page: matched_page.clone(),
                frame: (*frame_width, *frame_height),
                targets: targets.clone(),
            }),
            _ => None,
        },
        _ => None,
    })
    .collect()
}

/// A run whose pages require a target at the far edge completes, its tap drawn there too, on
/// 2400x1080 by three factors:
/// - 1734: the height 622.84 is a scale frame of 1384x623, rooms 104 and -97. The base's bottom
///   pixel (640, 719) lands at (692, 622), its evidence (1199, 1078, 3, 2): 1199.93 .. 1201.66
///   across, 1078.55 .. 1080.28 down, ending with the frame's 1080 rows, not at 1081; the tap leaves
///   at (1200, 1079);
/// - 1733: the width 1384.88 is 1385x623, rooms 105 and -97. The right pixel (1279, 300) lands at
///   (1384, 251), its evidence (2398, 434, 2, 3): 2398.47 .. 2400.21 across, ending with the
///   frame's 2400 columns, not at 2401, and 434.98 .. 436.72 down; the tap leaves at (2399, 435);
/// - 1920: the height 562.5 is 1250x563, rooms -30 and -157. The bottom pixel (640, 719) lands at
///   (625, 562), its evidence (1200, 1079, 2, 1): 1079.04 .. 1080.96 down; the tap leaves at
///   (1200, 1079), where its box took the row 1080, past the frame, and it was refused
///   (`contained_task_input_out_of_bounds`).
///
/// The run recognises `home`, sends its one tap, which its input intent records and the device
/// receives, and ends on `terminal`; every record of a recognition names the device frame's size and
/// has every target's region inside it, `edge`'s the one worked out above.
#[test]
fn far_edges_a_run_with_a_target_and_a_tap_at_a_rounded_up_edge_completes() {
    for (milli, scale_frame, at, evidence, (x, y)) in [
        (
            1734,
            (1384, 623),
            (640, 719),
            (1199, 1078, 3, 2),
            (1200, 1079),
        ),
        (
            1733,
            (1385, 623),
            (1279, 300),
            (2398, 434, 2, 3),
            (2399, 435),
        ),
        (
            1920,
            (1250, 563),
            (640, 719),
            (1200, 1079, 2, 1),
            (1200, 1079),
        ),
    ] {
        let temp = TempDir::new().expect("tempdir");
        let rule =
            json!({"scale": {"by": "factor", "factor_milli": milli}, "anchor_area": "screen"});
        let (host, state, _) =
            da2b_b::device_host_with(&temp, SIZE, None, Some(rule), (RUN_ALIAS, true, None));
        let run = run(&host, &temp, "edge", &edge_package(at));
        let recognised = recognitions(&host);
        host.close().expect("close runtime host");
        assert_eq!(
            run.receipt.state(),
            RuntimeReceiptState::Completed,
            "{milli}: {:?}",
            run.receipt
        );
        assert_eq!(
            run.geometry
                .first()
                .and_then(|observation| observation.display_map)
                .map(|map| (map.scale_width, map.scale_height)),
            Some(scale_frame),
            "{milli}: the scale frame"
        );

        let matched = recognised
            .iter()
            .filter_map(|recognition| recognition.page.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(matched.first(), Some(&"neutral/home"), "{milli}");
        assert_eq!(matched.last(), Some(&"neutral/terminal"), "{milli}");
        for recognition in &recognised {
            assert_eq!(recognition.frame, SIZE, "{milli}: {recognition:?}");
            let mut edges = 0_usize;
            for target in &recognition.targets {
                let region = target.region.expect("a colour target's region");
                assert!(
                    region.x + region.width <= SIZE.0 && region.y + region.height <= SIZE.1,
                    "{milli}: {recognition:?}"
                );
                if target.target_id == "edge" {
                    edges += 1;
                    assert_eq!(
                        (region.x, region.y, region.width, region.height),
                        evidence,
                        "{milli}: {recognition:?}"
                    );
                }
            }
            assert_eq!(edges, 1, "{milli}: {recognition:?}");
        }

        let tap = InputAction::Tap { x, y };
        assert_eq!(
            run.inputs,
            std::slice::from_ref(&tap),
            "{milli}: the input intent"
        );
        assert_eq!(
            *state.input_actions.lock().expect("fake input actions"),
            std::slice::from_ref(&tap),
            "{milli}: the device"
        );
    }
}
