// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 S4c fix round 1 (the independent review's items 1 and 2;
//! `contracts/display-adapter.md` sections 10 and 11): through the host's real entries, the input
//! that follows a recognition target that declares its anchor (`display_anchor`).
//!
//! The run test takes Workflow #392 DA-2b-B's run host: 1560x720 under the instance's rule by height
//! on the screen, a translation of scale 1 whose room across is 280 and down 0, so an anchor kept to
//! the start moves nothing; its scale frame is the device frame, 1560x720.
//!
//! The Lab test takes Workflow #392 DA-2b-C1's Lab host on a 1400x650 display under the instance's
//! rule by the factor 1000 (`s` = 1), its anchors on the screen: the scale frame is the device frame,
//! 1400x650, a room of 120 across and of -70 down, so an anchor kept to the middle moves a coordinate
//! by 60 across and -35 down, one kept to the end by 120 and -70. Across, the base's first third
//! (0 .. 426 2/3) lies at 0 .. 426 2/3 and its middle third at 486 2/3 .. 913 1/3: a box found wholly
//! between the two has no base box without an anchor (`between_zones`). Every expected pixel below is
//! worked out by hand from those numbers, never by the code under test.

use super::gate_392_da2b_b as da2b_b;
use super::gate_392_da2b_c1 as c1;
use super::gate_392_da3::{input_records, run};
use super::gate_412_b3_s2 as lab;
use super::*;
use actingcommand_contract::LabOperationStage;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::page_projection::{ElementRole, PageProjection};
use actingcommand_runtime_client::{VerifiedLabOperation, VerifiedPageObservation};
use serde_json::{Value, json};

/// The run hosts' one instance, which Workflow #392 DA-3's `run` presses on.
const RUN_ALIAS: &str = "neutral.instance";
/// The colours the run host's frames show in their 3x3 top-left block before any input, after one
/// and after two (Workflow #392 DA-2b-B's first three pages).
const RUN_PAGES: [[u8; 3]; 3] = [[255, 0, 0], [0, 255, 0], [255, 0, 255]];
/// The colours of `home` (before any input) and `terminal` (after one) on the Lab host's frames.
const LAB_HOME: [u8; 3] = [255, 0, 0];
const LAB_TERMINAL: [u8; 3] = [0, 255, 0];
/// A pixel no fixture paints.
const BLACK: [u8; 3] = [0, 0, 0];
/// The Lab test's display.
const LAB_SIZE: (u32, u32) = (1400, 650);
/// Where the Lab host's frames show the icon: its left and top device pixel and its side.
const LAB_ICON_AT: (usize, usize, usize) = (430, 300, c1::ICON);

/// A rectangle as a package writes it.
fn rect((x, y, width, height): (u32, u32, u32, u32)) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

/// The icon's PNG: [`c1::ICON`] pixels a side, four flat quadrants, as the hosts draw it.
fn icon_png() -> Vec<u8> {
    Frame::from_pixels(
        c1::ICON as u32,
        c1::ICON as u32,
        (0..c1::ICON)
            .flat_map(|down| (0..c1::ICON).flat_map(move |across| c1::quadrants(across, down)))
            .collect(),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("the icon")
    .png_for_artifact()
    .expect("the icon's PNG")
}

/// A package of `entries` (path, JSON), with the icon's PNG.
fn zipped(entries: &[(&str, Value)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in entries {
        zip.start_file(*path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(contents).expect("package JSON"))
            .expect("package content");
    }
    zip.start_file("resources/recognition/assets/icon.png", options)
        .expect("package entry");
    zip.write_all(&icon_png()).expect("package content");
    zip.finish().expect("finish package").into_inner()
}

/// The control of a 1280x720 package of the game `neutral`, server `test`.
fn control(package_id: &str, max_steps: u32) -> Value {
    json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": package_id,
        "execution_mode": "navigable_route",
        "game": c1::GAME,
        "server": "test",
        "resolution": {"width": c1::BASE.0, "height": c1::BASE.1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 20_000,
        "timeout_ms": 40_000,
        "max_steps": max_steps
    })
}

/// The run test's package: from `home` to `second` a guarded `offset` click (0, 110, 20, 20) from the
/// icon its guard finds in the base region (360, 580, 88, 88), the icon's target declaring `left`;
/// then from `second` to `terminal` a tap drawn in (100, 300, 40, 40). The pages are the run host's
/// colours before any input, after one and after two.
fn run_package() -> Vec<u8> {
    let space = json!({"width": c1::BASE.0, "height": c1::BASE.1});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": c1::GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [
            {"id": "open", "from": "home", "to": "second",
             "click": {"kind": "offset", "target_id": "icon",
                       "offset": {"x": 0, "y": 110, "width": 20, "height": 20}},
             "guard": {"page_id": "home", "target_id": "icon",
                       "expected_rect": rect((0, 0, c1::BASE.0, c1::BASE.1)),
                       "verify_template": "icon"}},
            {"id": "next", "from": "second", "to": "terminal",
             "click": {"kind": "rect", "x": 100, "y": 300, "width": 40, "height": 40},
             "unguarded_trusted_coordinate": true, "retryable": false}
        ]
    });
    let names = ["home", "second", "terminal"];
    let mark = rect((0, 0, 1, 1));
    let mut targets = names
        .iter()
        .zip(RUN_PAGES)
        .map(|(name, colour)| {
            json!({"type": "color", "id": format!("page/{name}"), "region": mark,
                   "expected": colour})
        })
        .collect::<Vec<_>>();
    targets.push(json!({
        "type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
        "region": rect((360, 580, 88, 88)), "threshold": 0.9, "display_anchor": "left"
    }));
    let recognition = json!({
        "schema_version": "0.7",
        "game": c1::GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": targets
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": names.iter().map(|name| json!({
            "id": format!("neutral/{name}"), "required": [format!("page/{name}")],
            "optional": [], "forbidden": []
        })).collect::<Vec<_>>()
    });
    zipped(&[
        ("control.json", control("neutral.test.s4c_run", 3)),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
    ])
}

/// Review item 2a: on the run host the icon drawn at (380, 600) is found there, its search region
/// declaring `left` (placed at (360, 580, 88, 88)). The `offset` click (0, 110, 20, 20) from it is
/// (380, 710, 20, 20) of the scale frame, whose base box under `left` is itself and whose rows run past
/// the frame's 720: the run fails `display_map_unresolved` (`outside_frame`) at `display_input_map`,
/// naming the target (`target_id` `icon`), in its receipt and its terminal record; no effect intent is
/// recorded and nothing is sent, so the later step, whose tap would record one and be sent, never ran.
#[test]
fn s4c_fix1_a_run_whose_anchored_click_does_not_fit_ends_naming_its_target_and_sends_nothing() {
    let temp = TempDir::new().expect("tempdir");
    let (host, state, _) = da2b_b::device_host_with(
        &temp,
        (1560, 720),
        None,
        Some(da2b_b::by_height()),
        (RUN_ALIAS, true, Some((380, 600))),
    );
    let run = run(&host, &temp, "outside", &run_package());
    let terminals = da2b_b::failed_terminals(&host);
    host.close().expect("close runtime host");
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    let outside = |outcome: &Outcome| {
        outcome.code().as_str() == "display_map_unresolved"
            && outcome.value("display_problem").and_then(Value::as_str) == Some("outside_frame")
            && outcome.value("stage").and_then(Value::as_str) == Some("display_input_map")
            && outcome.value("target_id").and_then(Value::as_str) == Some("icon")
    };
    assert!(outside(run.receipt.outcome()), "{:?}", run.receipt);
    assert!(
        terminals.iter().any(outside),
        "the terminal record: {terminals:?}"
    );
    assert!(
        run.effects.is_empty(),
        "no effect intent: {:?}",
        run.effects
    );
    assert!(run.inputs.is_empty(), "no input intent");
    assert_eq!(state.input_count.load(Ordering::Acquire), 0, "nothing sent");
}

/// The Lab test's package (Workflow #392 DA-2b-C1's layout): page `home` (its mark the Lab host's
/// first colour) with three optional targets and an edge from it to `terminal` following each, the
/// edges' source `neutral/spec`:
/// - the template `icon` searched in (360, 280, 88, 88), declaring `icon_anchor` when given;
/// - the colour `badge` reading black at (700, 100, 1, 1), declaring `right`, its click
///   (1100, 100, 40, 40);
/// - the colour `panel` reading black at (600, 400, 1, 1), declaring `top`, its click
///   (600, 660, 40, 40).
///
/// Its task's one operation is DA-2b-C1's trusted tap, which no test here runs.
fn lab_package(icon_anchor: Option<&str>) -> Vec<u8> {
    let space = json!({"width": c1::BASE.0, "height": c1::BASE.1});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": c1::GAME,
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "home",
        "target_page": "terminal",
        "operations": [c1::trusted_tap()]
    });
    let mark = rect((0, 0, 1, 1));
    let mut icon = json!({
        "type": "template", "id": "icon", "template_path": "recognition/assets/icon.png",
        "region": rect((360, 280, 88, 88)), "threshold": 0.9
    });
    if let Some(anchor) = icon_anchor {
        icon["display_anchor"] = json!(anchor);
    }
    let recognition = json!({
        "schema_version": "0.7",
        "game": c1::GAME,
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home", "region": mark, "expected": LAB_HOME},
            {"type": "color", "id": "page/terminal", "region": mark, "expected": LAB_TERMINAL},
            icon,
            {"type": "color", "id": "badge", "region": rect((700, 100, 1, 1)), "expected": BLACK,
             "click": rect((1100, 100, 40, 40)), "display_anchor": "right"},
            {"type": "color", "id": "panel", "region": rect((600, 400, 1, 1)), "expected": BLACK,
             "click": rect((600, 660, 40, 40)), "display_anchor": "top"}
        ]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"],
             "optional": ["icon", "badge", "panel"], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
        ]
    });
    let edge = |id: &str, target: &str| {
        json!({"id": id, "from_page": "neutral/home", "to_page": "neutral/terminal",
               "click": {"kind": "target", "target_id": target}, "source": "neutral/spec"})
    };
    let navigation = json!({
        "schema_version": "0.6",
        "game": c1::GAME,
        "server": "test",
        "navigation": [edge("to_icon", "icon"), edge("to_badge", "badge"), edge("to_panel", "panel")]
    });
    zipped(&[
        ("control.json", control("neutral.test.s4c_lab", 2)),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", recognition),
        ("resources/recognition/neutral.test.pages.json", pages),
        (
            "resources/navigation/neutral.test.navigation.json",
            navigation,
        ),
    ])
}

/// The instance's rule of the Lab test: by the factor 1000, the anchors on the screen.
fn by_factor_one() -> Value {
    json!({"scale": {"by": "factor", "factor_milli": 1000}, "anchor_area": "screen"})
}

/// What one Lab host of the Lab test answered and recorded.
struct LabRequests {
    /// The `observe --capture` asked before the press, when asked.
    observed: Option<VerifiedPageObservation>,
    /// The Lab operation pressing the element.
    pressed: VerifiedLabOperation,
    /// The inputs the host's input intents record.
    recorded: Vec<InputAction>,
    /// The inputs the device received.
    sent: Vec<InputAction>,
}

/// On a fresh Lab host on [`LAB_SIZE`] under [`by_factor_one`], its frames showing the icon at
/// [`LAB_ICON_AT`]: `observe --capture` of `bytes` when `observe` asks, then a Lab operation pressing
/// the element of the edge `edge`.
fn lab_requests(bytes: &[u8], edge: &str, observe: bool) -> LabRequests {
    let temp = TempDir::new().expect("tempdir");
    let (host, state) = c1::lab_host(
        &temp,
        LAB_SIZE,
        None,
        Some(by_factor_one()),
        Some(LAB_ICON_AT),
    );
    let path = c1::package_file(&temp, edge, bytes);
    let client = lab::lab_client(&temp);
    let observed = observe.then(|| c1::observe(&client, &path).expect("the observation"));
    let pressed = c1::press(&client, &path, c1::element(edge));
    let intents = host
        .query_persisted_events_for_test(EventQuery {
            event_type: Some(EventType::InputIntent),
            ..EventQuery::default()
        })
        .expect("the input intents");
    drop(client);
    host.close().expect("close host");
    let sent = state
        .input_actions
        .lock()
        .expect("fake input actions")
        .clone();
    LabRequests {
        observed,
        pressed,
        recorded: input_records(&intents).1,
        sent,
    }
}

/// The projection's element of the navigation edge `edge`, as the projection lists it.
fn element_entry<'p>(projection: &'p PageProjection, edge: &str) -> &'p Value {
    let id = serde_json::to_string(&(ElementRole::Navigate, "", "neutral/spec", edge))
        .expect("element ID");
    projection
        .elements
        .iter()
        .find(|element| element["id"].as_str() == Some(id.as_str()))
        .unwrap_or_else(|| panic!("the element {edge}: {:?}", projection.elements))
}

/// Review item 2b, on the Lab host (see the module header), the icon drawn at (430, 300):
/// - `observe --capture` recognises `home` on the 1400x650 scale frame. The icon, its search region
///   under `top` placed at (420, 280, 88, 88), is found at (430, 300, 48, 48), wholly between the
///   first third's stretch and the middle's, its point (454, 324). The badge's click under `right`
///   is placed at (1220, 65, 40, 40), its point (1240, 85) (without the member the zones of its
///   centre, the last third across and the first down, would place it at (1220, 100)). The panel's
///   click under `top` lands at 660 .. 700 down, past the frame's 650 rows: that element alone is
///   listed as recognised and not actionable, `invalid_frame_geometry`, with no input, and the
///   observation and every other element stand.
/// - Pressing the icon's element, its box goes back under `top` to the base box (370, 300, 48, 48),
///   its tap the centre (394, 324), which leaves under `top` at (454, 324), where it was found; the
///   input intent records that device tap and the device receives it.
/// - Pressing the badge's element, its box goes back under `right` to (1100, 100, 40, 40), its tap
///   (1120, 120), which leaves under `right` at (1240, 85), not at (1240, 120), where the zone of its
///   centre would send it.
/// - The same package whose icon declares no anchor finds the icon at the same place (its search
///   region grown by the rooms covers it), and pressing its element is refused before anything is
///   sent: `display_map_unresolved` (`between_zones`) at `display_input_map`.
#[test]
fn s4c_fix1_the_labs_projection_and_element_presses_take_each_targets_anchor() {
    let anchored = lab_package(Some("top"));
    let icon = lab_requests(&anchored, "to_icon", true);
    let observed = icon.observed.as_ref().expect("the observation");
    let projection = &observed.observation().projection;
    assert_eq!(projection.page, "neutral/home");
    assert!(projection.matched, "the page is recognised");
    assert_eq!(
        (projection.frame.width, projection.frame.height),
        LAB_SIZE,
        "the scale frame"
    );
    assert_eq!(
        c1::element_input(projection, "to_icon"),
        c1::tap((430, 300, 48, 48), (454, 324)),
        "the icon as found, in scale-frame pixels"
    );
    assert_eq!(
        c1::element_input(projection, "to_badge"),
        c1::tap((1220, 65, 40, 40), (1240, 85)),
        "the badge's click placed with its anchor"
    );
    let panel = element_entry(projection, "to_panel");
    assert_eq!(panel["target_id"], "panel", "{panel}");
    assert_eq!(panel["recognized"], json!(true), "{panel}");
    assert_eq!(panel["actionable"], json!(false), "{panel}");
    assert_eq!(panel["blocked_reason"], "invalid_frame_geometry", "{panel}");
    assert!(panel["input"].is_null(), "{panel}");

    for (edge, requests, geometry, device) in [
        (
            "to_icon",
            icon,
            c1::tap((430, 300, 48, 48), (454, 324)),
            (454, 324),
        ),
        (
            "to_badge",
            lab_requests(&anchored, "to_badge", false),
            c1::tap((1220, 65, 40, 40), (1240, 85)),
            (1240, 85),
        ),
    ] {
        let record = &requests.pressed.operation().record;
        assert!(record.failure.is_none(), "{edge}: {:?}", record.failure);
        assert_eq!(
            record.prepared.geometry.as_ref(),
            Some(&geometry),
            "{edge}: the element's box and point, in scale-frame pixels"
        );
        let tap = InputAction::Tap {
            x: device.0,
            y: device.1,
        };
        assert_eq!(
            requests.sent,
            std::slice::from_ref(&tap),
            "{edge}: the device"
        );
        assert_eq!(requests.recorded, [tap], "{edge}: the input intent");
    }

    let plain = lab_requests(&lab_package(None), "to_icon", false);
    let failure = plain
        .pressed
        .operation()
        .record
        .failure
        .as_ref()
        .expect("the press is refused");
    assert_eq!(failure.stage, LabOperationStage::Input);
    assert_eq!(failure.code, "display_map_unresolved");
    let outcome = plain.pressed.receipt().outcome();
    assert_eq!(
        outcome.value("display_problem").and_then(Value::as_str),
        Some("between_zones")
    );
    assert_eq!(
        outcome.value("stage").and_then(Value::as_str),
        Some("display_input_map")
    );
    assert!(plain.recorded.is_empty(), "no input intent");
    assert!(plain.sent.is_empty(), "nothing sent");
}
