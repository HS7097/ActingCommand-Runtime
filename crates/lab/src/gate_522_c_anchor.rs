// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C, the layout's anchor (0.12.184; the coordinator's rulings of 12-20 on the layout
// boxes row; `contracts/display-adapter.md` section 14, "The boxes of a page"): `layout boxes`
// places a candidate layout's boxes and the tracking area of a scan over a layout with the anchor
// the layout declares (`display_anchor`, Workflow #522 S4e), as a run places them, and names it
// (`anchor.by` `layout`, with the layout's word). The base, the frame and the rule of the C gates:
// 256x144 on 432x186 under the factor 1500 on the screen, a translation (its scale frame 288x124,
// its rooms 32 across and -20 down). The page's fixed slots layout declares `top_right` and its
// repeated anchor layout `left`; the same pack without the member is the other fixture. Every
// expected place is worked out here by the display adapter's own functions, for the class and the
// anchor a run takes each box with: the recognition pack's scene placement for a layout's slots,
// band and shared read (the shared read a positional box with the anchor, a search hint without
// it), the selecting tap's strict placement for a slot's click, the kernel's `scan_geometry_rect`
// for a tracking area (a positional box).
// - `ca_a_fixed_slots_layouts_boxes_take_its_anchor_on_a_translation` (1): its two slots'
//   rectangles and clicks, its band and its shared read each land where the adapter places them
//   with `top_right`, with the status and the device rectangle the run's functions give, `layout`
//   with that word; the second slot and its click, below the frame there, are `outside`; without
//   the member each lands where its centre's zones put it (the shared read grown by the rooms),
//   `derived`, as before, and every one of them elsewhere than with the member.
// - `ca_a_repeated_anchor_layouts_band_and_shared_read_take_its_anchor_on_a_translation` (2): its
//   band fits under `left`, but its shared read extends past the top and is `outside`, not cut.
//   Without the member the shared read grown by the rooms is `clipped`. Its anchor template's
//   search region is the template's own box and takes nothing of the layout's anchor.
// - `ca_a_scan_over_an_anchored_layout_tracks_where_its_layouts_anchor_puts_it` (3): a select
//   step's tracking area over the fixed slots and a list reading's over the repeated anchor land
//   where the adapter places them with their layout's anchor, as positional boxes, `layout`; the
//   list reading's, the rectangle of its layout's band, where that band lands; without the member
//   by their centres' zones, `derived`.
// - `ca_the_identity_and_a_pure_scale_leave_every_layout_box_at_its_base_place` (4): on 256x144
//   and on 512x288 without a rule, with the member or without, every one of these boxes lies at its
//   base place, inside, `inactive` with its layout's word or none, its device rectangle doubled on
//   the scale.
// No Runtime, no device, no file, no clock.

use crate::OfflineDisplayRule;
use crate::layout_boxes::{
    AnchorBy, BoxKind, BoxStatus, Declared, DerivedRule, OwnerKind, declared_boxes,
};
use crate::layout_probe::ProbeRect;
use actingcommand_contract::{
    CaptureInsets, DISPLAY_ANCHOR_MEMBER, DisplayAnchor, DisplayArea, DisplayMapKind,
};
use actingcommand_display_adapter::{Anchor, DisplayMap, PlacedBy, Rect, RegionClass};
use actingcommand_execution_kernel::{ExecutionKernelLocation, lab_display_map_under};
use actingcommand_page_detector::PageDefinition;
use actingcommand_recognition_pack::RecognitionPack;
use serde_json::{Value, json};

/// The package's base.
const BASE: (u32, u32) = (256, 144);
/// The frame the rule by the factor 1500 maps.
const FRAME: (u32, u32) = (432, 186);
/// The page the boxes are on.
const PAGE: &str = "neutral/shown";
/// The fixed slots layout, and the anchor it declares.
const SLOTS: &str = "slots";
const SLOTS_ANCHOR: DisplayAnchor = DisplayAnchor::TopRight;
/// The repeated anchor layout, and the anchor it declares.
const ROWS: &str = "rows";
const ROWS_ANCHOR: DisplayAnchor = DisplayAnchor::Left;
/// The template the repeated anchor layout finds its rows by.
const ROW_MARK: &str = "row_mark";
/// The select step whose scan runs over the fixed slots.
const PICK: &str = "pick";
/// The list reading whose scan runs over the repeated anchor.
const READ: &str = "read";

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

fn area(at: [i64; 4]) -> Value {
    json!({"x": at[0], "y": at[1], "width": at[2], "height": at[3]})
}

fn probe(at: Rect) -> ProbeRect {
    ProbeRect {
        x: at.x,
        y: at.y,
        width: at.width,
        height: at.height,
    }
}

/// A layout's shared read over `at`.
fn shared_read(at: [i64; 4]) -> Value {
    json!({"region": area(at), "languages": ["en"], "timeout_ms": 1000,
           "model_ref": "neutral-ocr-model", "model_sha256": "a".repeat(64), "blocks": "detect"})
}

/// The page's pack: a colour probe the page requires, the one the slots read, the template the
/// repeated anchor layout finds its rows by and the two layouts, each declaring its anchor where
/// `anchored`.
fn pack(anchored: bool) -> RecognitionPack {
    let declaring = |mut layout: Value, word: DisplayAnchor| {
        if anchored {
            layout[DISPLAY_ANCHOR_MEMBER] = json!(word.word());
        }
        layout
    };
    let colour = |id: &str, at: [i64; 4]| {
        json!({
            "type": "color", "id": id, "expected": [0, 0, 0], "region": area(at)
        })
    };
    let slot = |rect: [i64; 4], click: [i64; 4]| {
        json!({
            "rect": area(rect), "click": area(click), "targets": {"name": "slot_probe"}
        })
    };
    let slots = declaring(
        json!({
            "id": SLOTS, "page_id": PAGE, "kind": "fixed_slots", "features": [],
            "slots": [slot([20, 40, 60, 30], [30, 45, 40, 20]),
                      slot([200, 100, 50, 30], [210, 105, 30, 20])],
            "readable_band": area([10, 30, 236, 90]),
            "shared_ocr": shared_read([10, 30, 236, 90])
        }),
        SLOTS_ANCHOR,
    );
    let rows = declaring(
        json!({
            "id": ROWS, "page_id": PAGE, "kind": "repeated_anchor", "anchor": ROW_MARK,
            "max_instances": 4, "instance_rect": area([0, 0, 200, 20]),
            "click": area([0, 0, 40, 20]), "features": [],
            "readable_band": area([20, 10, 200, 100]),
            "shared_ocr": shared_read([20, 5, 200, 110])
        }),
        ROWS_ANCHOR,
    );
    serde_json::from_value(json!({
        "schema_version": "0.7",
        "coordinate_space": {"width": BASE.0, "height": BASE.1},
        "targets": [
            colour("probe", [100, 20, 20, 10]),
            colour("slot_probe", [24, 44, 10, 10]),
            {"type": "template", "id": ROW_MARK, "template_path": "row_mark.png",
             "region": area([20, 10, 200, 100])},
        ],
        "candidate_layouts": [slots, rows]
    }))
    .unwrap_or_else(|error| panic!("the pack: {error}"))
}

/// The operation document: a select step scanning the fixed slots and a list reading scanning the
/// repeated anchor, each with its tracking area.
fn document() -> Value {
    let scan = |layout: &str, at: [i64; 4]| {
        json!({
            "layout_id": layout, "scan": {"track": {"area": area(at)}}
        })
    };
    let mut reading = json!({"id": READ});
    reading[ExecutionKernelLocation::ReadList.as_str()] = scan(ROWS, [20, 10, 200, 100]);
    json!({
        "game": "neutral",
        "operations": [{"id": PICK, "select": scan(SLOTS, [12, 32, 232, 86])}, reading]
    })
}

/// The boxes `layout boxes` lists on the page of the pack whose layouts declare their anchors
/// (`anchored`) or not, those of the owner `owner` (a layout, an operation or a target), in order.
fn boxes_of(anchored: bool, owner: &str) -> Vec<Declared> {
    let page: PageDefinition = serde_json::from_value(json!({"id": PAGE, "required": ["probe"]}))
        .unwrap_or_else(|error| panic!("the page: {error}"));
    declared_boxes(&pack(anchored), &document(), &[&page])
        .unwrap_or_else(|error| panic!("the boxes: {}", error.message))
        .into_iter()
        .filter(|one| one.owner.id == owner)
        .collect()
}

/// How a run takes a box of a candidate layout or a scan's tracking area: as a region of its class,
/// or as an input box.
#[derive(Debug, Clone, Copy)]
enum Taken {
    Region(RegionClass),
    Input,
}

/// How a run takes a box of `kind` whose layout declares an anchor (`anchored`) or not (Workflow
/// #522 S4e): the recognition pack's scene placement reads a slot's rectangle and a readable band
/// as positional boxes, and a shared read as one with the anchor (strictly) and as a search hint
/// without it; a scan places its tracking area as a positional box (`scan_geometry_rect`); the
/// selecting tap leaves a slot's click as an input box (`own_box_fits`, then the host's exit).
fn taken_as(kind: BoxKind, anchored: bool) -> Taken {
    match kind {
        BoxKind::SlotClick => Taken::Input,
        BoxKind::SharedRead if !anchored => Taken::Region(RegionClass::SearchHint),
        BoxKind::Slot | BoxKind::Band | BoxKind::SharedRead | BoxKind::Track => {
            Taken::Region(RegionClass::Positional)
        }
        other => panic!("{other:?} is no box of a layout and no tracking area"),
    }
}

/// Where a run places a box and what it takes of it, by the display adapter's own functions.
struct RunPlace {
    /// Where it lands in the scale frame before the frame cuts it, and by which placement.
    landing: Rect,
    by: PlacedBy,
    /// What the run reads or presses of it: all of it, the frame's cut of it, or nothing.
    status: BoxStatus,
    /// Its device rectangle: outward for a region, inward for an input box.
    device: Option<Rect>,
}

/// `base`, taken as `taken` with `anchor`, as a run places it on `map`: the adapter's placement
/// (`place_region`), and what the run's own function takes of it (`map_region` for a region;
/// `map_input_box`, and `map_region` as a positional box for its cut, for an input box).
fn run_place(
    map: &DisplayMap,
    base: Rect,
    taken: Taken,
    anchor: Option<DisplayAnchor>,
) -> RunPlace {
    let anchor = anchor.map(Anchor::from);
    let class = match taken {
        Taken::Region(class) => class,
        Taken::Input => RegionClass::Positional,
    };
    let placed = map
        .place_region(base, anchor, class)
        .unwrap_or_else(|refused| panic!("{base:?} is placed: {refused:?}"));
    let (cut, device) = match taken {
        Taken::Region(class) => (
            map.map_region(base, anchor, class).ok(),
            Some(map.device_evidence_box(placed.landing)),
        ),
        Taken::Input => (
            map.map_input_box(base, anchor)
                .ok()
                .and(map.map_region(base, anchor, RegionClass::Positional).ok()),
            map.device_input_box(placed.landing).ok(),
        ),
    };
    let status = match cut {
        Some(cut) if cut == placed.landing => BoxStatus::Inside,
        Some(_) => BoxStatus::Clipped,
        None => BoxStatus::Outside,
    };
    RunPlace {
        landing: placed.landing,
        by: placed.by,
        status,
        device,
    }
}

/// Each box of `boxes`, which takes `anchor` (its layout's, or none), as the Lab places it on `map`
/// against the run's place for it: the same landing, status and device rectangle, and its anchor
/// `layout` with the layout's word, or without one `derived` by its centre's zones (a shared read
/// grown by the rooms, under this rule by a factor). The run's places, in order.
fn placed_as_a_run(
    map: &DisplayMap,
    boxes: Vec<Declared>,
    anchor: Option<DisplayAnchor>,
) -> Vec<RunPlace> {
    boxes
        .into_iter()
        .map(|one| {
            let shown = format!("{} {} {anchor:?}", one.owner.id, one.member);
            assert_eq!(
                one.anchor, anchor,
                "{shown}: the box takes its layout's anchor"
            );
            let kind = one.kind;
            let run = run_place(map, one.base, taken_as(kind, anchor.is_some()), anchor);
            let placed = one.place(map);
            assert_eq!(placed.scale_frame, Some(probe(run.landing)), "{shown}");
            assert_eq!(placed.status, run.status, "{shown}");
            assert_eq!(placed.device, run.device.map(probe), "{shown}");
            let expected = match (anchor, run.by) {
                (Some(word), _) => (AnchorBy::Layout, Some(word), None),
                (None, PlacedBy::Centre(zones)) if kind != BoxKind::SharedRead => (
                    AnchorBy::Derived,
                    Some(DisplayAnchor::from(zones)),
                    Some(DerivedRule::CentreZone),
                ),
                (None, PlacedBy::EveryZone) if kind == BoxKind::SharedRead => {
                    (AnchorBy::Derived, None, Some(DerivedRule::EveryZone))
                }
                (None, other) => panic!("{shown}: placed by {other:?}"),
            };
            assert_eq!(
                (placed.anchor.by, placed.anchor.word, placed.anchor.rule),
                expected,
                "{shown}"
            );
            run
        })
        .collect()
}

/// The statuses of `places`, in order.
fn statuses(places: &[RunPlace]) -> Vec<BoxStatus> {
    places.iter().map(|one| one.status).collect()
}

/// The kinds of `boxes`, in order.
fn kinds(boxes: &[Declared]) -> Vec<BoxKind> {
    boxes.iter().map(|one| one.kind).collect()
}

#[test]
fn ca_a_fixed_slots_layouts_boxes_take_its_anchor_on_a_translation() {
    let map = translation();
    assert_eq!(map.kind(), DisplayMapKind::Translate);
    let (with, without) = (boxes_of(true, SLOTS), boxes_of(false, SLOTS));
    let listed = [
        BoxKind::Slot,
        BoxKind::SlotClick,
        BoxKind::Slot,
        BoxKind::SlotClick,
        BoxKind::Band,
        BoxKind::SharedRead,
    ];
    assert_eq!(kinds(&with), listed);
    assert_eq!(kinds(&without), listed);
    let with = placed_as_a_run(&map, with, Some(SLOTS_ANCHOR));
    let without = placed_as_a_run(&map, without, None);
    // Under `top_right` the second slot and its click lie past the scale frame's bottom: a run
    // reads and taps nothing of them. Without the member every box fits.
    assert_eq!(
        statuses(&with),
        [
            BoxStatus::Inside,
            BoxStatus::Inside,
            BoxStatus::Outside,
            BoxStatus::Outside,
            BoxStatus::Inside,
            BoxStatus::Inside,
        ]
    );
    assert_eq!(statuses(&without), [BoxStatus::Inside; 6]);
    // The anchor moves every box elsewhere than its centre's zones or the rooms put it.
    for (index, (anchored, unanchored)) in with.iter().zip(&without).enumerate() {
        assert_ne!(anchored.landing, unanchored.landing, "box {index}");
    }
    // The answer names the layout's anchor `layout`, with its word.
    let first = boxes_of(true, SLOTS).remove(0).place(&map);
    assert_eq!(
        serde_json::to_value(first.anchor).unwrap_or_else(|error| panic!("the anchor: {error}")),
        json!({"by": "layout", "word": "top_right", "rule": null})
    );
}

#[test]
fn ca_a_repeated_anchor_layouts_band_and_shared_read_take_its_anchor_on_a_translation() {
    let map = translation();
    let (with, without) = (boxes_of(true, ROWS), boxes_of(false, ROWS));
    for boxes in [&with, &without] {
        assert_eq!(kinds(boxes), [BoxKind::Band, BoxKind::SharedRead]);
    }
    let with = placed_as_a_run(&map, with, Some(ROWS_ANCHOR));
    let without = placed_as_a_run(&map, without, None);
    // The shared read crosses the top in both cases. Only the unanchored search hint can be cut.
    assert_eq!(statuses(&with), [BoxStatus::Inside, BoxStatus::Outside]);
    assert_eq!(statuses(&without), [BoxStatus::Inside, BoxStatus::Clipped]);
    for (index, (anchored, unanchored)) in with.iter().zip(&without).enumerate() {
        assert_ne!(anchored.landing, unanchored.landing, "box {index}");
    }
    // The template its rows are found by is placed by its own declaration, which names no anchor:
    // the layout's does not reach it.
    for anchored in [true, false] {
        let mark = boxes_of(anchored, ROW_MARK);
        let listed = mark
            .iter()
            .map(|one| (one.owner.kind, one.kind, one.anchor))
            .collect::<Vec<_>>();
        assert_eq!(
            listed,
            [(OwnerKind::Target, BoxKind::SearchRegion, None)],
            "{anchored}"
        );
        for one in mark {
            assert_eq!(one.place(&map).anchor.by, AnchorBy::Derived, "{anchored}");
        }
    }
}

#[test]
fn ca_a_scan_over_an_anchored_layout_tracks_where_its_layouts_anchor_puts_it() {
    let map = translation();
    for (operation, word) in [(PICK, SLOTS_ANCHOR), (READ, ROWS_ANCHOR)] {
        let (with, without) = (boxes_of(true, operation), boxes_of(false, operation));
        for boxes in [&with, &without] {
            let listed = boxes
                .iter()
                .map(|one| (one.owner.kind, one.kind))
                .collect::<Vec<_>>();
            assert_eq!(
                listed,
                [(OwnerKind::Operation, BoxKind::Track)],
                "{operation}"
            );
        }
        let with = placed_as_a_run(&map, with, Some(word));
        let without = placed_as_a_run(&map, without, None);
        assert_eq!(statuses(&with), [BoxStatus::Inside], "{operation}");
        assert_eq!(statuses(&without), [BoxStatus::Inside], "{operation}");
        assert_ne!(with[0].landing, without[0].landing, "{operation}");
    }
    // The list reading's tracking area is the rectangle of its layout's band: the scan's ruler and
    // the projection's band move with the layout's anchor alike.
    let band = placed_as_a_run(&map, boxes_of(true, ROWS), Some(ROWS_ANCHOR)).remove(0);
    let track = placed_as_a_run(&map, boxes_of(true, READ), Some(ROWS_ANCHOR)).remove(0);
    assert_eq!(track.landing, band.landing);
}

#[test]
fn ca_the_identity_and_a_pure_scale_leave_every_layout_box_at_its_base_place() {
    for (frame, factor, kind) in [
        ((256, 144), 1, DisplayMapKind::Identity),
        ((512, 288), 2, DisplayMapKind::Scale),
    ] {
        let map = without_rule(frame);
        assert_eq!(map.kind(), kind, "{frame:?}");
        for anchored in [true, false] {
            for (owner, word) in [
                (SLOTS, SLOTS_ANCHOR),
                (ROWS, ROWS_ANCHOR),
                (PICK, SLOTS_ANCHOR),
                (READ, ROWS_ANCHOR),
            ] {
                let word = Some(word).filter(|_| anchored);
                let boxes = boxes_of(anchored, owner);
                assert!(!boxes.is_empty(), "{frame:?} {owner}");
                for one in boxes {
                    let shown = format!("{frame:?} {owner} {} {word:?}", one.member);
                    let base = one.base;
                    assert_eq!(one.anchor, word, "{shown}");
                    let placed = one.place(&map);
                    assert_eq!(placed.scale_frame, Some(probe(base)), "{shown}");
                    assert_eq!(placed.status, BoxStatus::Inside, "{shown}");
                    assert_eq!(
                        (placed.anchor.by, placed.anchor.word, placed.anchor.rule),
                        (AnchorBy::Inactive, word, None),
                        "{shown}"
                    );
                    let doubled = Rect::new(
                        base.x * factor,
                        base.y * factor,
                        base.width * factor,
                        base.height * factor,
                    );
                    assert_eq!(placed.device, Some(probe(doubled)), "{shown}");
                }
            }
        }
    }
}
