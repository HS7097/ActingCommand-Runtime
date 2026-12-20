// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C (the coordinator's rulings of 12-20 on the layout boxes row;
// `contracts/display-adapter.md` section 14, "The boxes of a page"): the layout boxes, placed by the
// display adapter's own functions. A base of 256x144 and a frame of 432x186 under a rule by the
// factor 1500 on the screen, the rule of the layout probe's gate (Workflow #522 S2): a
// translation, its scale frame 288x124, its anchor area the whole of it, its rooms 32 across and
// -20 down, so a zone moves a coordinate by 0, 16 or 32 across and by 0, -10 or -20 down.
// - `c_on_a_translation_each_box_lands_where_a_run_places_it` (1): a colour probe (100, 20, 20, 10)
//   under its declared top_right at (132, 20), and without the member by its centre's zones (top)
//   at (116, 20); a probe (100, 120, 20, 20) under top at (116, 120), outside (it reaches 140 of the
//   frame's 124); a search region (230, 10, 26, 10) without the member grown by the rooms to
//   (230, -10, 58, 30) and cut by the frame (clipped); a click (10, 100, 30, 20) under top_right at
//   (42, 100) and without it by its centre's zones (bottom_left) at (10, 80); a point (200, 30) by
//   its own zones (top_right) at (232, 30) and under bottom at (216, 10). Each place is the formula's
//   and the one the run's own function gives for the same box (`map_region`, `map_input_box`,
//   `map_point`), each device rectangle the one a run's evidence or press bound takes.
// - `c_a_pages_candidate_layouts_and_scans_are_listed` (2): a page's targets (those it names, those
//   its layout's slots read, a check's members), its candidate layout's slot, slot click, readable
//   band and shared read, a select step's and a list reading's tracking areas over that layout, and
//   the point of an operation whose `from` names the page without its game, each once and in
//   order; another page's target, layout and operation are not listed.
// - `c_the_identity_and_a_pure_scale_leave_every_box_at_its_base_place` (3): on a 256x144 frame
//   and a 512x288 frame without a rule every box of (1) lies at its base place, inside, its anchor
//   inactive with the word its package declares; on the pure scale its device rectangle doubles.
// No Runtime, no device, no file, no clock.

use crate::OfflineDisplayRule;
use crate::layout_boxes::{
    AnchorBy, BoxKind, BoxOwner, BoxStatus, Declared, DerivedRule, OwnerKind, Shape, declared_boxes,
};
use crate::layout_probe::ProbeRect;
use actingcommand_contract::{CaptureInsets, DisplayAnchor, DisplayArea, DisplayMapKind};
use actingcommand_display_adapter::{Anchor, DisplayMap, Point, Rect, RegionClass};
use actingcommand_execution_kernel::{ExecutionKernelLocation, lab_display_map_under};
use actingcommand_page_detector::PageDefinition;
use actingcommand_recognition_pack::RecognitionPack;
use serde_json::json;

/// The package's base.
const BASE: (u32, u32) = (256, 144);
/// The frame the rule by the factor 1500 maps.
const FRAME: (u32, u32) = (432, 186);
/// The page the boxes are on.
const PAGE: &str = "neutral/shown";

/// The map of a frame of [`FRAME`] under the rule by the factor 1500, the anchors on the screen.
fn translation() -> DisplayMap {
    let rule = OfflineDisplayRule {
        factor_milli: 1500,
        anchor_area: DisplayArea::Screen,
        insets: CaptureInsets {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
    };
    lab_display_map_under(BASE, FRAME, Some(&rule.layout()), rule.safe_insets())
        .unwrap_or_else(|error| panic!("the rule maps the frame: {}", error.code()))
}

/// The map of a frame of `frame` size without a rule.
fn without_rule(frame: (u32, u32)) -> DisplayMap {
    lab_display_map_under(BASE, frame, None, None)
        .unwrap_or_else(|error| panic!("{frame:?} maps without a rule: {}", error.code()))
}

fn rect(at: [i64; 4]) -> Rect {
    Rect::new(at[0], at[1], at[2], at[3])
}

fn probe(at: Rect) -> ProbeRect {
    ProbeRect {
        x: at.x,
        y: at.y,
        width: at.width,
        height: at.height,
    }
}

/// A box of the page on a target `id`.
fn declared(
    id: &str,
    kind: BoxKind,
    base: [i64; 4],
    shape: Shape,
    anchor: Option<DisplayAnchor>,
) -> Declared {
    Declared {
        page: PAGE.to_owned(),
        owner: BoxOwner {
            kind: OwnerKind::Target,
            id: id.to_owned(),
        },
        kind,
        member: "region".to_owned(),
        base: rect(base),
        shape,
        anchor,
    }
}

/// A row of test 1: the box, where it lands in the scale frame, its status, and its anchor's way,
/// word and rule.
type Row = (
    Declared,
    [i64; 4],
    BoxStatus,
    (AnchorBy, Option<DisplayAnchor>, Option<DerivedRule>),
);

/// The boxes of test 1, each as the formula places it on the translation.
fn rows() -> Vec<Row> {
    let positional = Shape::Region(RegionClass::Positional);
    vec![
        (
            declared(
                "declared",
                BoxKind::ColorProbe,
                [100, 20, 20, 10],
                positional,
                Some(DisplayAnchor::TopRight),
            ),
            [132, 20, 20, 10],
            BoxStatus::Inside,
            (AnchorBy::Declared, Some(DisplayAnchor::TopRight), None),
        ),
        (
            declared(
                "derived",
                BoxKind::ColorProbe,
                [100, 20, 20, 10],
                positional,
                None,
            ),
            [116, 20, 20, 10],
            BoxStatus::Inside,
            (
                AnchorBy::Derived,
                Some(DisplayAnchor::Top),
                Some(DerivedRule::CentreZone),
            ),
        ),
        (
            declared(
                "outside",
                BoxKind::ColorProbe,
                [100, 120, 20, 20],
                positional,
                Some(DisplayAnchor::Top),
            ),
            [116, 120, 20, 20],
            BoxStatus::Outside,
            (AnchorBy::Declared, Some(DisplayAnchor::Top), None),
        ),
        (
            declared(
                "mark",
                BoxKind::SearchRegion,
                [230, 10, 26, 10],
                Shape::Region(RegionClass::SearchHint),
                None,
            ),
            [230, -10, 58, 30],
            BoxStatus::Clipped,
            (AnchorBy::Derived, None, Some(DerivedRule::EveryZone)),
        ),
        (
            declared(
                "declared",
                BoxKind::Click,
                [10, 100, 30, 20],
                Shape::Input,
                Some(DisplayAnchor::TopRight),
            ),
            [42, 100, 30, 20],
            BoxStatus::Inside,
            (AnchorBy::Declared, Some(DisplayAnchor::TopRight), None),
        ),
        (
            declared("tap", BoxKind::Click, [10, 100, 30, 20], Shape::Input, None),
            [10, 80, 30, 20],
            BoxStatus::Inside,
            (
                AnchorBy::Derived,
                Some(DisplayAnchor::BottomLeft),
                Some(DerivedRule::CentreZone),
            ),
        ),
        (
            declared("point", BoxKind::Point, [200, 30, 1, 1], Shape::Point, None),
            [232, 30, 1, 1],
            BoxStatus::Inside,
            (
                AnchorBy::Derived,
                Some(DisplayAnchor::TopRight),
                Some(DerivedRule::OwnZone),
            ),
        ),
        (
            declared(
                "point",
                BoxKind::Point,
                [200, 30, 1, 1],
                Shape::Point,
                Some(DisplayAnchor::Bottom),
            ),
            [216, 10, 1, 1],
            BoxStatus::Inside,
            (AnchorBy::Declared, Some(DisplayAnchor::Bottom), None),
        ),
    ]
}

/// What a run's own function gives for `box_`: the rectangle it reads or presses in the scale frame
/// (a point's as the one-pixel box there), or `None` where it refuses it.
fn run_takes(map: &DisplayMap, box_: &Declared) -> Option<Rect> {
    let anchor = box_.anchor.map(Anchor::from);
    match (box_.shape, anchor) {
        (Shape::Region(class), _) => map.map_region(box_.base, anchor, class).ok(),
        (Shape::Input, _) | (Shape::Point, Some(_)) => {
            map.map_input_box(box_.base, anchor).ok().and(
                map.map_region(box_.base, anchor, RegionClass::Positional)
                    .ok(),
            )
        }
        (Shape::Point, None) => map
            .map_point(Point::new(box_.base.x, box_.base.y), None)
            .ok()
            .map(|point| Rect::new(point.x, point.y, 1, 1)),
    }
}

/// The device rectangle a run takes of a box of `shape` that lands at `landing`: outward for a
/// region, inward for an input box, the pixel of a point.
fn device_of(map: &DisplayMap, shape: Shape, landing: Rect) -> Option<Rect> {
    match shape {
        Shape::Region(_) => Some(map.device_evidence_box(landing)),
        Shape::Input => map.device_input_box(landing).ok(),
        Shape::Point => {
            let pixel = map.device_point(Point::new(landing.x, landing.y));
            Some(Rect::new(pixel.x, pixel.y, 1, 1))
        }
    }
}

#[test]
fn c_on_a_translation_each_box_lands_where_a_run_places_it() {
    let map = translation();
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    let frame = map.scale_frame_extent();
    assert_eq!((frame.width(), frame.height()), (288, 124));
    assert_eq!(map.anchor_area(), Rect::new(0, 0, 288, 124));
    for (box_, landing, status, (by, word, rule)) in rows() {
        let shown = format!("{} {:?} {:?}", box_.owner.id, box_.kind, box_.anchor);
        let landing = rect(landing);
        let taken = run_takes(&map, &box_);
        let declared_point = box_.shape == Shape::Point && box_.anchor.is_some();
        let device_shape = if declared_point {
            Shape::Input
        } else {
            box_.shape
        };
        let placed = box_.place(&map);
        assert_eq!(placed.scale_frame, Some(probe(landing)), "{shown}");
        assert_eq!(placed.status, status, "{shown}");
        assert_eq!(
            (placed.anchor.by, placed.anchor.word, placed.anchor.rule),
            (by, word, rule),
            "{shown}"
        );
        // The run's own function for the same box: it takes the landing whole, its cut, or nothing.
        match status {
            BoxStatus::Inside => assert_eq!(taken, Some(landing), "{shown}"),
            BoxStatus::Clipped => {
                assert!(
                    taken.is_some_and(|cut| cut != landing),
                    "{shown}: {taken:?}"
                );
            }
            BoxStatus::Outside => assert_eq!(taken, None, "{shown}"),
        }
        assert_eq!(
            placed.device,
            device_of(&map, device_shape, landing).map(probe),
            "{shown}"
        );
    }
    // The clipped search region is read where the frame cuts it, its top row the frame's first.
    let (mark, ..) = rows().swap_remove(3);
    assert_eq!(run_takes(&map, &mark), Some(Rect::new(230, 0, 58, 20)));
    // The device rectangles of three of them, by hand at 3/2: outward for a region, inward for an
    // input box, the nearest pixel for a point.
    let devices = rows()
        .into_iter()
        .map(|(box_, ..)| box_.place(&map).device)
        .collect::<Vec<_>>();
    assert_eq!(devices[0], Some(probe(Rect::new(198, 30, 30, 15))));
    assert_eq!(devices[4], Some(probe(Rect::new(63, 150, 45, 30))));
    assert_eq!(devices[6], Some(probe(Rect::new(348, 45, 1, 1))));
}

#[test]
fn c_a_pages_candidate_layouts_and_scans_are_listed() {
    let colour = |id: &str, at: [i64; 4]| {
        json!({"type": "color", "id": id, "expected": [0, 0, 0],
               "region": {"x": at[0], "y": at[1], "width": at[2], "height": at[3]}})
    };
    let area = |at: [i64; 4]| json!({"x": at[0], "y": at[1], "width": at[2], "height": at[3]});
    let layout = |id: &str, page: &str, slot_target: &str| {
        json!({
            "id": id, "page_id": page, "kind": "fixed_slots", "features": [],
            "slots": [{"rect": area([20, 40, 60, 30]), "click": area([30, 45, 40, 20]),
                       "targets": {"name": slot_target}}],
            "readable_band": area([10, 30, 236, 90]),
            "shared_ocr": {"region": area([10, 30, 236, 90]), "languages": ["en"],
                           "timeout_ms": 1000, "model_ref": "neutral-ocr-model",
                           "model_sha256": "a".repeat(64), "blocks": "detect"}
        })
    };
    let pack: RecognitionPack = serde_json::from_value(json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "targets": [
            colour("probe", [100, 20, 20, 10]),
            {"type": "composite", "id": "check", "mode": "all_of",
             "members": ["probe", "slot_probe"]},
            colour("slot_probe", [24, 44, 10, 10]),
            colour("elsewhere", [200, 100, 10, 10]),
        ],
        "candidate_layouts": [
            layout("list", PAGE, "slot_probe"),
            layout("other_list", "neutral/other", "elsewhere"),
        ]
    }))
    .unwrap_or_else(|error| panic!("the pack: {error}"));
    let page: PageDefinition =
        serde_json::from_value(json!({"id": PAGE, "required": ["probe", "check"]}))
            .unwrap_or_else(|error| panic!("the page: {error}"));
    let read_list = ExecutionKernelLocation::ReadList.as_str();
    let scan = |at: [i64; 4]| json!({"layout_id": "list", "scan": {"track": {"area": area(at)}}});
    let mut reading = json!({"id": "read"});
    reading[read_list] = scan([10, 30, 236, 90]);
    let document = json!({
        "game": "neutral",
        "operations": [
            {"id": "pick", "from": "shown", "click": {"kind": "point", "x": 200, "y": 30},
             "select": scan([12, 32, 232, 86])},
            reading,
            {"id": "elsewhere", "from": "neutral/other",
             "click": {"kind": "rect", "x": 5, "y": 5, "width": 10, "height": 10}},
        ]
    });
    let boxes = declared_boxes(&pack, &document, &[&page])
        .unwrap_or_else(|error| panic!("the boxes: {}", error.message));
    let listed = boxes
        .iter()
        .map(|one| {
            (
                one.page.as_str(),
                one.owner.kind,
                one.owner.id.as_str(),
                one.kind,
                one.member.clone(),
            )
        })
        .collect::<Vec<_>>();
    let expected = [
        (
            PAGE,
            OwnerKind::Target,
            "probe",
            BoxKind::ColorProbe,
            "region".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Target,
            "slot_probe",
            BoxKind::ColorProbe,
            "region".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Layout,
            "list",
            BoxKind::Slot,
            "slots/0/rect".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Layout,
            "list",
            BoxKind::SlotClick,
            "slots/0/click".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Layout,
            "list",
            BoxKind::Band,
            "readable_band".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Layout,
            "list",
            BoxKind::SharedRead,
            "shared_ocr/region".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Operation,
            "pick",
            BoxKind::Track,
            "select/scan/track/area".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Operation,
            "pick",
            BoxKind::Point,
            "click".to_owned(),
        ),
        (
            PAGE,
            OwnerKind::Operation,
            "read",
            BoxKind::Track,
            format!("{read_list}/scan/track/area"),
        ),
    ];
    assert_eq!(listed, expected);

    // On the translation: the slots, the band, the slot click and the tracking areas move whole
    // with their centres' zones, the shared read grows by the rooms (a rule by the factor), the
    // point moves with its own zones; each where the run's own function puts it.
    let map = translation();
    for one in boxes {
        let shown = format!("{} {}", one.owner.id, one.member);
        let rule = match one.kind {
            BoxKind::SharedRead => DerivedRule::EveryZone,
            BoxKind::Point => DerivedRule::OwnZone,
            _ => DerivedRule::CentreZone,
        };
        let taken = run_takes(&map, &one);
        let placed = one.place(&map);
        assert_eq!(placed.anchor.by, AnchorBy::Derived, "{shown}");
        assert_eq!(placed.anchor.rule, Some(rule), "{shown}");
        if placed.status == BoxStatus::Inside {
            assert_eq!(taken.map(probe), placed.scale_frame, "{shown}");
        } else {
            assert_eq!(placed.status, BoxStatus::Clipped, "{shown}");
            assert!(taken.is_some(), "{shown}");
        }
    }
}

#[test]
fn c_the_identity_and_a_pure_scale_leave_every_box_at_its_base_place() {
    for (frame, factor) in [((256, 144), 1), ((512, 288), 2)] {
        let map = without_rule(frame);
        let kind = if factor == 1 {
            DisplayMapKind::Identity
        } else {
            DisplayMapKind::Scale
        };
        assert_eq!(map.kind(), kind, "{frame:?}");
        for (box_, ..) in rows() {
            let shown = format!("{frame:?}: {} {:?}", box_.owner.id, box_.kind);
            let (base, word, shape) = (box_.base, box_.anchor, box_.shape);
            let placed = box_.place(&map);
            assert_eq!(placed.scale_frame, Some(probe(base)), "{shown}");
            assert_eq!(placed.status, BoxStatus::Inside, "{shown}");
            assert_eq!(
                (placed.anchor.by, placed.anchor.word, placed.anchor.rule),
                (AnchorBy::Inactive, word, None),
                "{shown}"
            );
            let doubled = |at: Rect| {
                probe(Rect::new(
                    at.x * factor,
                    at.y * factor,
                    at.width * factor,
                    at.height * factor,
                ))
            };
            let device = match shape {
                Shape::Point => probe(Rect::new(base.x * factor, base.y * factor, 1, 1)),
                Shape::Region(_) | Shape::Input => doubled(base),
            };
            assert_eq!(placed.device, Some(device), "{shown}");
        }
    }
}
