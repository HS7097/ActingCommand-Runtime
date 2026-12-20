// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 S4e (`contracts/display-adapter.md` sections 3, 4 and 8, "Scans", "A layout's
// anchor"; `contracts/resource-declarations.md`, "A box's display anchor"; `package` 55; the
// coordinator's rulings of 12-20 on anchored scans): a candidate layout names the one anchor
// (`display_anchor`) its slots' rectangles, its readable band and its shared read's rectangle move
// with, and so do the tracking area and the drags of every scan of it. On a translation each such
// box lands whole where the anchor puts it, wholly inside the scale frame (item 4: a layout one of
// whose boxes does not fit is left alone unprojected, and a scan of it fails before any input,
// `outside_frame`); the scan draws its drags as declared, never cut to a part of the base nor
// refused `translation_unsupported` (item 3), and every sampling region of a drag carries the anchor
// (item 6), so the host's exit, which reads it by `sampled_input_boxes`, sends both ends in the
// anchor's zones. The Lab's scene brought under a rule places the layout as a run's frame does (item
// 8). A scan of a layout without the member is refused as before, byte for byte, and on the base, a
// pure scale and a display within a pixel of the base's shape a package whose layout writes the
// member records and sends what the same package without it does (item 5).
//
// The run gates take the row list of the DA-2b-S gates above (1560x720 by height on the screen:
// room 280 across, none down, so `center` moves a coordinate 140 across and `right` 280) and its
// scan whose reposition starts in the last third, at (1000, 340). The placement gates take the map
// of the S4a to S4d gates: 2400x1080 for the 1280x720 base by the factor 1734 with its anchors on
// the safe area, insets of 30 left and right, so the scale frame is 1384x623, the anchor area
// (17, 0, 1350, 623), and an anchor moves a coordinate by 17 + 0, 35 or 70 across and by 0, -49 or
// -97 down; a scale-frame column `v` is the device column round_half_up(v * 867 / 500). The outside
// gate takes 960x720 by height, whose scale frame is 960x720 (room -320 across). Every expected
// value is worked out by hand from contracts/display-adapter.md section 3.
//
// Fix round 1 (items 10 to 13): a layout's anchor reads and taps by the same map. The tap of the
// selected candidate of an anchored layout (a fixed slot's `click`, a `repeated_anchor` candidate's
// found `click`) and a scan's page flip leave in the anchor's zones, placed strictly, their sampling
// regions carrying the anchor; without the member, and off a translation, as before.

use super::*;
use crate::contained_task::selection::SelectedCandidate;
use actingcommand_contract::{
    CandidateLayoutKind, CaptureInsets, DisplayAnchor, DisplayMapKind, DisplayScaleBy,
};
use actingcommand_display_adapter::sampled_input_boxes;
use actingcommand_recognition_pack::{
    AssetResolver, CandidateLayout, PackRect, PackRegion, PlacedEvaluator, RecognitionPackError,
    RecognitionPackResult, load_pack_from_json_str,
};

/// The display narrower than the base's ratio, its own scale frame by height.
const NARROW: (u32, u32) = (960, 720);
/// The wide display of the placement gates, and the insets of the safe area it declares.
const FACTOR_WIDE: (u32, u32) = (2400, 1080);
const SAFE_AREA: CaptureInsets = CaptureInsets {
    left: 30,
    top: 0,
    right: 30,
    bottom: 0,
};

/// `layout` declaring the anchor `word`.
fn anchored(mut layout: Value, word: &str) -> Value {
    layout["display_anchor"] = json!(word);
    layout
}

/// The scan select of the row list over `layout`, read by its pack, whose scan's reposition starts
/// at (1000, 340), in the last third; its policy wants card 10.
fn far_row_pick(case: &str, layout: Value) -> PreparedContainedTask {
    admitted_with(
        case,
        &pick_task_with(layout.clone(), row_scan_far_reposition()),
        &pack_with(
            json!({"x": 300, "y": 290, "width": 700, "height": 44}),
            layout,
        ),
        Some(WANTED),
    )
}

/// The row list's three screens and the detail page after the tap.
fn row_run_screens() -> [Screen; 4] {
    let [top, middle, foot] = row_screens();
    [top, middle, foot, page(DETAIL)]
}

/// Each sampling region of an effect intent: its box and the anchor it carries.
type Region = ([i32; 4], Option<DisplayAnchor>);

/// Each effect intent of a run: its input and its sampling regions.
fn intents(device: &RunDevice) -> Vec<(InputAction, Vec<Region>)> {
    device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                action, sampling, ..
            } => Some((
                action.clone(),
                sampling.as_ref().map_or_else(Vec::new, |sampling| {
                    sampling
                        .source_regions()
                        .iter()
                        .map(|region| {
                            (
                                [region.x(), region.y(), region.width(), region.height()],
                                region.display_anchor(),
                            )
                        })
                        .collect()
                }),
            )),
            _ => None,
        })
        .collect()
}

/// What the host's exit sends for each effect intent of a run on a device of `size`: its boxes and
/// their anchors read by the one reading the task evidence takes (`sampled_input_boxes`).
fn sent_anchored(device: &RunDevice, size: Size) -> Vec<InputAction> {
    let map = map_of(size);
    let frame = CaptureExtent::new(size.0.0, size.0.1);
    device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                action, sampling, ..
            } => {
                let (boxes, anchors) = sampled_input_boxes(sampling.as_ref());
                Some(
                    map.send_input_anchored(action, &boxes, &anchors, frame)
                        .unwrap_or_else(|error| panic!("{action:?} leaves {size:?}: {error:?}")),
                )
            }
            _ => None,
        })
        .collect()
}

/// The JSON of each effect intent's input and sampling evidence, as a run records them.
fn evidence(device: &RunDevice) -> Vec<String> {
    device
        .script
        .traces()
        .iter()
        .filter_map(|trace| match trace {
            ContainedTaskTrace::EffectIntent {
                action, sampling, ..
            } => Some(serde_json::to_string(&(action, sampling)).expect("the intent's JSON")),
            _ => None,
        })
        .collect()
}

/// Items 2, 3 and 6: the row list's layout kept to `center` on 1560x720. Its tracking area and band
/// move 140 with it, as the list does, and the scan select reads the three screens and arrives with
/// the record of 1280x720. Its drags are drawn as declared, from (800, 340) to (480, 340) in their
/// one-pixel boxes, each region carrying `center`, and leave moved by 140 together, from (940, 340)
/// to (620, 340); the reposition from (1000, 340), in the last third, which would have moved 280,
/// is neither cut nor refused. The tap on card 10, found on the third screen at (866, 336), goes
/// back in the layout's zones (fix round 1, item 10) to its base box (726, 336, 1, 1), which carries
/// `center`, and leaves at (866, 336), where the card was read. The same package without the member
/// is refused before any input as before: `translation_unsupported`, the reposition's press box
/// named.
#[test]
fn s4e_an_anchored_scan_runs_where_its_drags_were_refused_and_its_drags_carry_the_anchor() {
    let task = far_row_pick(
        "the row kept to the centre",
        anchored(row_layout(), "center"),
    );
    let base = opened_over(&task, IDENTITY, row_screens());
    assert_eq!(base.outcome.outcome, TaskOutcome::Success);
    assert_eq!(base.outcome.final_page.as_deref(), Some(DETAIL_PAGE));

    let (result, device) = run(&task, WIDE, &row_run_screens());
    let outcome =
        result.unwrap_or_else(|error| panic!("the anchored scan on 1560x720 arrives: {error:?}"));
    assert_eq!(outcome, base.outcome);
    assert_eq!(decided(&record(&device)), base.decided);
    let centre = Some(DisplayAnchor::Center);
    let drag = (
        swipe(800, 340, 480, 340),
        vec![([800, 340, 1, 1], centre), ([480, 340, 1, 1], centre)],
    );
    assert_eq!(
        intents(&device),
        [
            drag.clone(),
            drag,
            (
                InputAction::Tap { x: 726, y: 336 },
                vec![([726, 336, 1, 1], centre)]
            ),
        ]
    );
    assert_eq!(
        sent_anchored(&device, WIDE),
        [
            swipe(940, 340, 620, 340),
            swipe(940, 340, 620, 340),
            InputAction::Tap { x: 866, y: 336 },
        ]
    );

    let plain = far_row_pick("the row without an anchor", row_layout());
    assert_eq!(
        refused_on_wide(&plain),
        "layout=layout/cards scan reposition.from=moved_unlike_track_area"
    );
}

/// The pixels of a 960x720 frame of `screen`: its page's blocks at the top left, in the first third
/// the map moves nothing, and nothing else.
fn narrow_pixels(screen: Screen) -> Vec<[u8; 3]> {
    (0..NARROW.1)
        .flat_map(|y| {
            (0..NARROW.0).map(move |x| {
                if y < ICON && x < 4 * ICON {
                    scale_pixel(BASE.0, screen, x, y)
                } else {
                    BACKGROUND
                }
            })
        })
        .collect()
}

/// Item 4: on 960x720 by height (room -320 across) the row list's layout kept to `left` puts its
/// tracking area (300, 280, 700, 120) at x 300 to 1000, past the scale frame's 960. The page is the
/// list, its guard passes, and the scan select fails before it sends anything:
/// `display_map_unresolved` (`outside_frame`) at `display_region_map` with the frame's and the base's
/// sizes, no effect intent, no input. On 1280x720 the same package arrives.
#[test]
fn s4e_an_anchored_tracking_area_out_of_the_scale_frame_fails_the_scan_before_any_input() {
    let task = far_row_pick("the row kept to the left", anchored(row_layout(), "left"));
    let base = opened_over(&task, IDENTITY, row_screens());
    assert_eq!(base.outcome.outcome, TaskOutcome::Success);

    let screen = row_at(0, false, CARDS);
    let script = ScriptedRuntime::new(
        (0..4)
            .map(|_| {
                vec![ScriptedFrame::rgb(
                    NARROW.0,
                    NARROW.1,
                    &narrow_pixels(screen),
                )]
            })
            .collect(),
    )
    .with_display_layout(declaration());
    let mut device = RunDevice {
        script,
        ids: IdentifierIssuer::new().expect("identifier issuer"),
        captured: Vec::new(),
    };
    let error = match task.run(&mut device) {
        Err(ContainedTaskRunError::Task(error)) => error,
        other => panic!("a refusal on 960x720, got {other:?}"),
    };
    assert_eq!(error.code().as_str(), "display_map_unresolved");
    let values = error.outcome().values().clone();
    for (key, expected) in [
        ("display_problem", json!("outside_frame")),
        ("stage", json!("display_region_map")),
        ("frame_width", json!(NARROW.0)),
        ("frame_height", json!(NARROW.1)),
        ("base_width", json!(BASE.0)),
        ("base_height", json!(BASE.1)),
    ] {
        assert_eq!(values.get(key), Some(&expected), "{key}");
    }
    assert!(device.script.inputs().is_empty(), "no input");
    assert!(intents(&device).is_empty(), "no effect intent");
}

/// Item 5: on 1280x720, on 2560x1440 (a pure scale) and on 1334x750 with no rule (a display within
/// a pixel of the base's shape) the row list's package whose layout is kept to `right` runs as the
/// same package without the member: the same outcome, the same effect intents and sampling
/// evidence, byte for byte, the same inputs and the same record.
#[test]
fn s4e_on_the_base_a_pure_scale_and_a_near_shape_an_anchored_layout_runs_byte_for_byte() {
    let plain = far_row_pick("the row without an anchor", row_layout());
    let kept = far_row_pick("the row kept to the right", anchored(row_layout(), "right"));
    for (size, declared) in [(IDENTITY, true), (DOUBLE, true), (NEAR_BARE, false)] {
        let (plain_result, plain_device) = run_declared(&plain, size, &row_run_screens(), declared);
        let (kept_result, kept_device) = run_declared(&kept, size, &row_run_screens(), declared);
        let plain_outcome =
            plain_result.unwrap_or_else(|error| panic!("{size:?} without: {error:?}"));
        assert_eq!(plain_outcome.outcome, TaskOutcome::Success, "{size:?}");
        assert_eq!(
            kept_result.unwrap_or_else(|error| panic!("{size:?} kept: {error:?}")),
            plain_outcome,
            "{size:?}"
        );
        assert_eq!(evidence(&kept_device), evidence(&plain_device), "{size:?}");
        assert_eq!(
            kept_device.script.inputs().to_vec(),
            plain_device.script.inputs().to_vec(),
            "{size:?}"
        );
        assert_eq!(
            decided(&record(&kept_device)),
            decided(&record(&plain_device)),
            "{size:?}"
        );
    }
}

/// The instance's rule by the factor 1734, its anchors on the safe area.
fn by_factor() -> StandardPackDisplayLayout {
    let mut layout: StandardPackDisplayLayout = serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "safe_area",
        "correction": {"radius_px": 16}
    }))
    .expect("display rule");
    layout.scale.by = DisplayScaleBy::Factor;
    layout.scale.factor_milli = Some(1734);
    layout
}

/// The card anchor's picture, the one asset the placement pack reads.
#[derive(Debug)]
struct CardAsset;

impl AssetResolver for CardAsset {
    fn read_asset(&self, path: &str) -> RecognitionPackResult<Vec<u8>> {
        if path == "assets/card.png" {
            Ok(encode_png(ICON, ICON, icon_pixel))
        } else {
            Err(RecognitionPackError::fatal("no such fixture asset"))
        }
    }
}

/// The placement gates' pack: the card list's pack whose list page also shows a slot with its shared
/// read and a second list, and whose detail page shows a slot low on the screen. With `anchors` the
/// cards are kept to `top`, the second list to `bottom_left`, the slot to `right` and the low slot
/// to `center`; without them none names one.
fn placement_pack(anchors: bool) -> Value {
    let word = |layout: Value, anchor: &str| {
        if anchors {
            anchored(layout, anchor)
        } else {
            layout
        }
    };
    let cards = card_layout_banded(json!({"x": 1180, "y": 100, "width": 80, "height": 400}));
    let mut list = card_layout_banded(json!({"x": 100, "y": 220, "width": 300, "height": 160}));
    list["id"] = json!("layout/list");
    let slots = json!({
        "id": "layout/slots", "page_id": "neutral/list", "kind": "fixed_slots",
        "features": [{"name": "shown", "value": "passed"}],
        "slots": [{"rect": {"x": 512, "y": 300, "width": 60, "height": 40},
                   "click": {"x": 512, "y": 300, "width": 60, "height": 40},
                   "targets": {"shown": "slot/name"}}],
        "shared_ocr": {"region": {"x": 500, "y": 290, "width": 200, "height": 100},
                       "languages": ["en"], "timeout_ms": 2000,
                       "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64),
                       "blocks": "detect", "line_merge": {"gap_factor": 0}}
    });
    let low = json!({
        "id": "layout/low", "page_id": "neutral/detail", "kind": "fixed_slots",
        "features": [{"name": "seen", "value": "passed"}],
        "slots": [{"rect": {"x": 600, "y": 650, "width": 40, "height": 30},
                   "click": {"x": 600, "y": 650, "width": 40, "height": 30},
                   "targets": {"seen": "check/list_start"}}]
    });
    let mut pack = pack_with(
        json!({"x": 610, "y": 96, "width": 40, "height": 624}),
        word(cards, "top"),
    );
    pack["targets"]
        .as_array_mut()
        .expect("the targets")
        .push(json!({
            "type": "ocr", "id": "slot/name",
            "region": {"x": 520, "y": 310, "width": 40, "height": 20},
            "languages": ["en"], "timeout_ms": 2000, "match_mode": "exact",
            "expected": ["alpha"], "case_sensitive": true, "minimum_confidence": 0.1,
            "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)
        }));
    pack["candidate_layouts"]
        .as_array_mut()
        .expect("the layouts")
        .extend([
            word(list, "bottom_left"),
            word(slots, "right"),
            word(low, "center"),
        ]);
    pack
}

/// The evaluator of [`placement_pack`].
fn placement_evaluator(anchors: bool) -> RecognitionEvaluator {
    let pack = load_pack_from_json_str(&placement_pack(anchors).to_string())
        .unwrap_or_else(|error| panic!("the placement pack reads: {error}"));
    RecognitionEvaluator::with_vision_provider(pack, Arc::new(CardAsset), Arc::new(CardNames))
        .unwrap_or_else(|error| panic!("the placement evaluator: {error}"))
}

/// A black 2400x1080 frame brought to its scale frame under the rule by the factor 1734 with the
/// safe area's insets: by a run's frame gate (its map and its scene) and as the Lab's request
/// brings a frame it reads back (its scene).
fn factor_scenes() -> (DisplayMap, Scene, Scene) {
    let pixels = vec![0_u8; FACTOR_WIDE.0 as usize * FACTOR_WIDE.1 as usize * 3];
    let frame = actingcommand_device::Frame::from_pixels(
        FACTOR_WIDE.0,
        FACTOR_WIDE.1,
        pixels.clone(),
        actingcommand_device::PixelFormat::Rgb8,
        actingcommand_device::CaptureBackendName::FixtureSimulation,
    )
    .expect("a device frame");
    let scale = Resolution {
        width: BASE.0,
        height: BASE.1,
    }
    .validate_frame_with(&frame, Some(&by_factor()), Some(SAFE_AREA))
    .unwrap_or_else(|error| panic!("the run's frame passes the gate: {error:?}"));
    assert_eq!(scale.map().kind(), DisplayMapKind::Translate);
    let extent = scale.map().scale_frame_extent();
    assert_eq!((extent.width(), extent.height()), (1384, 623));
    let run_scene = scale.scene().expect("the run's scale frame");
    let read_back =
        actingcommand_recognition::Scene::from_rgb8(FACTOR_WIDE.0, FACTOR_WIDE.1, &pixels)
            .expect("the Lab's frame");
    let lab = lab_scene_under(BASE, &read_back, Some(&by_factor()), Some(SAFE_AREA))
        .unwrap_or_else(|error| panic!("the Lab's frame passes the gate: {error:?}"))
        .expect("a frame of another size than the base");
    (*scale.map(), run_scene, lab.scene)
}

/// The copy of `evaluator` placed for `scene`.
fn placed_on(evaluator: &RecognitionEvaluator, scene: &Scene) -> Arc<RecognitionEvaluator> {
    match evaluator.on_scene(scene) {
        Ok(PlacedEvaluator::Placed(placed)) => placed,
        Ok(PlacedEvaluator::Base(_)) => panic!("a translated scene is read by a placed copy"),
        Err(error) => panic!("the pack is placed: {error:?}"),
    }
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> PackRect {
    PackRect {
        x,
        y,
        width,
        height,
    }
}

/// The slot's rectangle, its shared read's rectangle and the cards' band of a placed copy.
fn layout_boxes(placed: &RecognitionEvaluator) -> (PackRect, PackRect, Option<PackRect>) {
    let layout = |id: &str| {
        placed
            .candidate_layout(id)
            .unwrap_or_else(|| panic!("no layout {id}"))
    };
    let slots = layout("layout/slots");
    let shared = match slots.shared_ocr.as_ref().map(|shared| &shared.region) {
        Some(PackRegion::Rect(rect)) => *rect,
        other => panic!("a shared read's rectangle, got {other:?}"),
    };
    (
        slots.slots[0].rect,
        shared,
        layout("layout/cards").readable_band,
    )
}

/// Items 1, 4 and 8: on 2400x1080 by 1734 on the safe area each box of a layout lands whole where its
/// anchor puts it. The slot (512, 300, 60, 40) kept to `right` (the end across, the middle down) at
/// (599, 251, 60, 40), its left edge the device column 1039 (599 * 1.734 = 1038.7); its shared read
/// (500, 290, 200, 100) at (587, 241, 200, 100), whole and kept to the frame; the cards' band
/// (1180, 100, 80, 400) kept to `top` (the middle across, the start down) at (1232, 100, 80, 400).
/// Without the member the slot and the band move whole with the zones of their centres, (564, 251)
/// and (1267, 51), and the shared read, a search hint under a rule by `factor`, spans its start's
/// and its end's places, (517, 193, 270, 197). The Lab's frame of the same size brought under the
/// same rule places every layout of the pack as the run's frame does. A scan of the second list kept
/// to `bottom_left` (the start across, the end down) places its tracking area (100, 200, 300, 200) at
/// (117, 103, 300, 200) and its band (100, 220, 300, 160) at (117, 123, 300, 160); without the member
/// both move with the zones of their centres, the start across and the middle down, to
/// (117, 151, 300, 200) and (117, 171, 300, 160). Its drags, inside the first third across and the
/// middle third down, fit either way.
#[test]
fn s4e_a_layouts_boxes_and_its_scans_rulers_land_where_its_anchor_puts_them_in_a_run_and_the_lab() {
    let (map, run_scene, lab_scene) = factor_scenes();
    let anchored_pack = placement_evaluator(true);
    let run_copy = placed_on(&anchored_pack, &run_scene);
    assert_eq!(
        layout_boxes(&run_copy),
        (
            rect(599, 251, 60, 40),
            rect(587, 241, 200, 100),
            Some(rect(1232, 100, 80, 400)),
        )
    );
    let lab_copy = placed_on(&placement_evaluator(true), &lab_scene);
    assert_eq!(
        lab_copy.pack().candidate_layouts,
        run_copy.pack().candidate_layouts
    );
    let plain = placed_on(&placement_evaluator(false), &run_scene);
    assert_eq!(
        layout_boxes(&plain),
        (
            rect(564, 251, 60, 40),
            rect(517, 193, 270, 197),
            Some(rect(1267, 51, 80, 400)),
        )
    );

    let list = anchored_pack
        .candidate_layout("layout/list")
        .expect("the second list");
    let point = |x: u32, y: u32| json!({"x": x, "y": y, "width": 1, "height": 1});
    let mut declared = list_scan();
    declared["track"]["area"] = json!({"x": 100, "y": 200, "width": 300, "height": 200});
    declared["advance"]["from"] = point(200, 300);
    declared["advance"]["to"] = point(200, 260);
    let scan = ScanDeclaration::for_test(declared);
    let geometry = |layout: &CandidateLayout| {
        let mut session = ScanSession::for_list(
            &scan,
            layout,
            Vec::new(),
            (1384, 623),
            Duration::from_secs(60),
        )
        .expect("a list reading's session");
        session
            .place_on(&map)
            .unwrap_or_else(|error| panic!("{:?}: placed: {error}", layout.display_anchor));
        session.geometry_for_test()
    };
    assert_eq!(geometry(list), ([117, 103, 300, 200], [117, 123, 300, 160]));
    let mut unanchored = list.clone();
    unanchored.display_anchor = None;
    assert_eq!(
        geometry(&unanchored),
        ([117, 151, 300, 200], [117, 171, 300, 160])
    );
}

/// Item 4: the low slot (600, 650, 40, 30) kept to `center` lands at y 601 to 631, past the scale
/// frame's 623: its layout alone is left unprojected, its refusal `display_map_unresolved`
/// (`outside_frame`, `display_region_map`) naming no target, and a projection of it answers that
/// code with that outcome as its cause; every other layout and every target of the pack is placed.
/// Without the member the slot moves whole with the zones of its centre, the middle across and the
/// end down, to (652, 553, 40, 30), inside the frame.
#[test]
fn s4e_a_layout_whose_anchored_box_does_not_fit_is_left_alone_unprojected() {
    let (_, run_scene, _) = factor_scenes();
    let evaluator = placement_evaluator(true);
    let placed = placed_on(&evaluator, &run_scene);
    let refusal = placed
        .unplaced_layout_refusal("layout/low")
        .expect("the low slot does not fit");
    let outcome = refusal.outcome().expect("the placement's outcome");
    assert_eq!(outcome.code().as_str(), "display_map_unresolved");
    assert_eq!(
        outcome.value("display_problem"),
        Some(&json!("outside_frame"))
    );
    assert_eq!(outcome.value("stage"), Some(&json!("display_region_map")));
    assert_eq!(outcome.value("target_id"), None);
    for id in ["layout/slots", "layout/cards", "layout/list"] {
        assert!(placed.unplaced_layout_refusal(id).is_none(), "{id}");
    }
    assert!(placed.unplaced_refusal("check/list_start").is_none());

    let failure = evaluator
        .scene_context(&run_scene)
        .project_candidates("layout/low")
        .expect_err("the low layout projects nothing");
    assert_eq!(failure.code().as_str(), "display_map_unresolved");
    assert_eq!(failure.item(), "layout_id");
    assert_eq!(
        failure
            .cause()
            .and_then(RecognitionPackError::outcome)
            .map(|cause| cause.values().clone()),
        Some(outcome.values().clone())
    );

    let plain = placed_on(&placement_evaluator(false), &run_scene);
    assert!(plain.unplaced_layout_refusal("layout/low").is_none());
    assert_eq!(
        plain
            .candidate_layout("layout/low")
            .expect("the low layout")
            .slots[0]
            .rect,
        rect(652, 553, 40, 30)
    );
}

/// A confirmation frame on `scene` under `map`, for a select's tap (its clock read from a scripted
/// runtime, never the system's).
fn confirmation(map: DisplayMap, scene: Scene) -> PageObservation {
    PageObservation {
        page_label: "neutral/list".to_owned(),
        scene,
        stability_sample: None,
        input_context: None,
        captured_at: std::time::SystemTime::UNIX_EPOCH,
        frame_started: ScriptedRuntime::new(vec![vec![ScriptedFrame::rgb(1, 1, &[[0, 0, 0]])]])
            .monotonic_now(),
        sample_scenes: Vec::new(),
        sampling: None,
        display_map: map,
    }
}

fn click(x: i32, y: i32, width: i32, height: i32) -> ClickRect {
    ClickRect {
        x,
        y,
        width,
        height,
    }
}

/// What a select's tap gives: the input the kernel drew, its sampling regions, and the input the
/// host's exit sends for it.
type Tapped = Result<(InputAction, Vec<Region>, InputAction), ContainedTaskError>;

/// The tap of the selected candidate whose click rectangle is `rect`, of a layout of `kind`
/// declaring `anchor`, on a confirmation frame under `map` of the device size `frame`, drawn with
/// the seed 7, and what the host's exit sends for it, reading its boxes and anchors by the one
/// reading the task evidence takes (`sampled_input_boxes`).
fn tapped(
    (map, scene, frame): (DisplayMap, &Scene, (u32, u32)),
    (rect, kind, anchor): (ClickRect, CandidateLayoutKind, Option<DisplayAnchor>),
) -> Tapped {
    let (action, sampling) =
        SelectedCandidate::for_test_anchored(rect, confirmation(map, scene.clone()), kind, anchor)
            .draw_input::<std::convert::Infallible>(
                &Resolution {
                    width: BASE.0,
                    height: BASE.1,
                },
                PointDraw::uniform(Some(7)),
                &mut no_touch_choice,
            )
            .map_err(uniform_draw_error)?;
    let regions = sampling.as_ref().map_or_else(Vec::new, |sampling| {
        sampling
            .source_regions()
            .iter()
            .map(|region| {
                (
                    [region.x(), region.y(), region.width(), region.height()],
                    region.display_anchor(),
                )
            })
            .collect()
    });
    let (boxes, anchors) = sampled_input_boxes(sampling.as_ref());
    let sent = map
        .send_input_anchored(
            &action,
            &boxes,
            &anchors,
            CaptureExtent::new(frame.0, frame.1),
        )
        .unwrap_or_else(|error| panic!("{action:?} leaves {frame:?}: {error:?}"));
    Ok((action, regions, sent))
}

/// The code and the problem, the stage of a refusal.
fn refusal_of(error: &ContainedTaskError) -> (String, Option<Value>, Option<Value>) {
    let outcome = error.outcome();
    (
        error.code().as_str().to_owned(),
        outcome.value("display_problem").cloned(),
        outcome.value("stage").cloned(),
    )
}

/// Fix round 1, items 10, 12 and 13: on 2400x1080 by 1734 on the safe area the slot
/// (512, 300, 60, 40) of the fixed slots kept to `right` is read at (599, 251, 60, 40), its centre
/// (629, 271) the device pixel (1091, 470) (629 * 1.734 = 1090.7, 271 * 1.734 = 469.9). Its click,
/// the one-pixel box (542, 320, 1, 1) at its centre, whose own centre lies in the middle third
/// across where the anchor keeps to the end, is drawn there, its region carrying `right`, and
/// leaves at (1091, 470): read and tapped at one pixel. Without the member the same click leaves by
/// the zones of its centre, as before, at (1030, 470) (594 * 1.734 = 1030.0), its region carrying
/// nothing. The low slot's click (600, 650, 40, 30) kept to `center` lands at y 601 to 631, past the
/// scale frame's 623: `display_map_unresolved` (`outside_frame`) at `display_input_map`, nothing
/// drawn; without the member it moves with its centre's zones and leaves. A `repeated_anchor`
/// candidate's click found at (450, 100, 20, 20), between the start's stretch and the middle's, is
/// `between_zones` without the member and goes back to (398, 100, 20, 20) under `top`, its region
/// carrying it. On the base's display a slot kept to `right` taps as one kept to nothing, byte for
/// byte, at its base point.
#[test]
fn s4e_fix1_a_slot_of_an_anchored_layout_is_tapped_where_it_is_read() {
    let (map, scene, _) = factor_scenes();
    let placed = placed_on(&placement_evaluator(true), &scene);
    assert_eq!(
        placed
            .candidate_layout("layout/slots")
            .expect("the slots")
            .slots[0]
            .rect,
        rect(599, 251, 60, 40)
    );
    let wide = (map, &scene, FACTOR_WIDE);
    let slot = click(542, 320, 1, 1);
    let fixed = CandidateLayoutKind::FixedSlots;
    let right = Some(DisplayAnchor::Right);
    let tap = |x: i32, y: i32| InputAction::Tap { x, y };

    let kept = tapped(wide, (slot, fixed, right)).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(
        kept,
        (
            tap(542, 320),
            vec![([542, 320, 1, 1], right)],
            tap(1091, 470)
        )
    );
    let plain = tapped(wide, (slot, fixed, None)).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(
        plain,
        (
            tap(542, 320),
            vec![([542, 320, 1, 1], None)],
            tap(1030, 470)
        )
    );

    let low = click(600, 650, 40, 30);
    let refused = tapped(wide, (low, fixed, Some(DisplayAnchor::Center)))
        .expect_err("the low slot's click does not fit");
    assert_eq!(
        refusal_of(&refused),
        (
            "display_map_unresolved".to_owned(),
            Some(json!("outside_frame")),
            Some(json!("display_input_map"))
        )
    );
    tapped(wide, (low, fixed, None)).unwrap_or_else(|error| panic!("without: {error:?}"));

    let found = click(450, 100, 20, 20);
    let repeated = CandidateLayoutKind::RepeatedAnchor;
    let between = tapped(wide, (found, repeated, None)).expect_err("a box between two stretches");
    assert_eq!(
        refusal_of(&between),
        (
            "display_map_unresolved".to_owned(),
            Some(json!("between_zones")),
            Some(json!("display_input_map"))
        )
    );
    let (_, regions, _) = tapped(wide, (found, repeated, Some(DisplayAnchor::Top)))
        .unwrap_or_else(|error| panic!("under top: {error:?}"));
    assert_eq!(regions, [([398, 100, 20, 20], Some(DisplayAnchor::Top))]);

    let base = (
        crate::contained_task::display_gate::identity_for_test(BASE.0, BASE.1),
        &scene,
        BASE,
    );
    let on_base = tapped(base, (slot, fixed, right)).unwrap_or_else(|error| panic!("{error:?}"));
    assert_eq!(
        on_base,
        tapped(base, (slot, fixed, None)).unwrap_or_else(|error| panic!("{error:?}"))
    );
    assert_eq!(on_base.2, tap(542, 320));
}

/// Fix round 1, items 11 and 13: a page flip the scan declares follows its layout's anchor. The
/// second list kept to `bottom_left` (the end down, by -97) on 2400x1080 by 1734: a list reading
/// whose advance flips by a tap in (200, 50, 20, 20) would tap at y -47, above the scale frame, so
/// its scan fails before it sends anything, `display_map_unresolved` (`outside_frame`) at
/// `display_input_map`, its detail naming `advance.rect`; a flip in (200, 300, 20, 20) is placed.
/// The same layout without the member checks no flip, as before.
#[test]
fn s4e_fix1_a_scans_page_flip_follows_its_layouts_anchor() {
    let (map, _, _) = factor_scenes();
    let evaluator = placement_evaluator(true);
    let list = evaluator
        .candidate_layout("layout/list")
        .expect("the second list");
    let mut unanchored = list.clone();
    unanchored.display_anchor = None;
    let flipping = |rect: Value| {
        let mut declared = list_scan();
        declared["track"]["area"] = json!({"x": 100, "y": 200, "width": 300, "height": 200});
        declared["advance"] = json!({
            "kind": "rect", "rect": rect,
            "back_rect": {"x": 200, "y": 300, "width": 20, "height": 20},
            "min_content_step_px": 96, "max_content_step_px": 400
        });
        ScanDeclaration::for_test(declared)
    };
    let placed = |scan: &ScanDeclaration, layout: &CandidateLayout| {
        ScanSession::for_list(
            scan,
            layout,
            Vec::new(),
            (1384, 623),
            Duration::from_secs(60),
        )
        .expect("a list reading's session")
        .place_on(&map)
    };
    let high = flipping(json!({"x": 200, "y": 50, "width": 20, "height": 20}));
    let refused = placed(&high, list).expect_err("the flip above the frame");
    assert_eq!(
        refusal_of(&refused),
        (
            "display_map_unresolved".to_owned(),
            Some(json!("outside_frame")),
            Some(json!("display_input_map"))
        )
    );
    assert_eq!(
        refused.detail(),
        Some("layout=layout/list scan advance.rect=outside_scale_frame")
    );
    placed(&high, &unanchored).unwrap_or_else(|error| panic!("without: {error}"));
    let low = flipping(json!({"x": 200, "y": 300, "width": 20, "height": 20}));
    placed(&low, list).unwrap_or_else(|error| panic!("inside: {error}"));
}
