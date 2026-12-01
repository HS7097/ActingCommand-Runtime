// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 SC (`contracts/selection-graph.md`, "The window of a step"): the one window of a
// scan's step, from its declaration alone; synthetic numbers, no package and no frame.
// - `sc_the_window_of_a_step_over_one_column_and_over_several_along_either_axis`: `overlap_window`
//   reads the extents along the declared axis only, takes as many whole rows as an alignment's
//   pairs need (`min_overlap_instances` over the columns, rounded up) and the tolerance off.
// - `sc_a_declared_step_on_the_window_is_inside_and_one_pixel_more_is_beyond`: a scan's declared
//   largest step at its window is inside it and one pixel more is beyond it by 1, along either axis,
//   over one column and over several, for a drag and for a page flip paged by overlap; a page flip
//   by page-order evidence is not judged.
// Admission is not changed by the window: `package check`'s gate (actinglab's `gate_482_sc`) admits
// a package whose step is beyond it.

use super::{ScanDeclaration, ScanOverlapGeometry, ScanOverlapWindow, overlap_window};
use actingcommand_contract::{CandidateRect, ScanAxis};
use serde_json::{Value, json};

const fn rect(x: i32, y: i32, width: i32, height: i32) -> CandidateRect {
    CandidateRect {
        x,
        y,
        width,
        height,
    }
}

const fn window(rows: u32, overlap_px: i64, max_step_px: i64) -> ScanOverlapWindow {
    ScanOverlapWindow {
        rows,
        overlap_px,
        max_step_px,
    }
}

/// One column down the vertical axis: the area 56 px high, a card 8, rows at most 12 apart, one
/// pair, the tolerance 1. The widths (64 and 16) are not read.
const DOWN: ScanOverlapGeometry = ScanOverlapGeometry {
    axis: ScanAxis::Vertical,
    area: rect(0, 4, 64, 56),
    instance: rect(0, 0, 16, 8),
    max_axis_gap_px: 12,
    columns: 1,
    min_overlap_instances: 1,
    position_tolerance_px: 1,
};

/// Three cards a row along the horizontal axis: the area 200 px wide, a card 30, rows at most 40
/// apart, four pairs, the tolerance 3. The heights (60 and 20) are not read.
const ACROSS: ScanOverlapGeometry = ScanOverlapGeometry {
    axis: ScanAxis::Horizontal,
    area: rect(10, 0, 200, 60),
    instance: rect(0, 0, 30, 20),
    max_axis_gap_px: 40,
    columns: 3,
    min_overlap_instances: 4,
    position_tolerance_px: 3,
};

#[test]
fn sc_the_window_of_a_step_over_one_column_and_over_several_along_either_axis() {
    // 56 - 8 - 12 = 36, less the tolerance 35.
    assert_eq!(overlap_window(DOWN), window(1, 36, 35));
    // Three cards a row and three pairs: one whole row still gives them.
    assert_eq!(
        overlap_window(ScanOverlapGeometry {
            columns: 3,
            min_overlap_instances: 3,
            ..DOWN
        }),
        window(1, 36, 35)
    );
    // Two pairs over one column, and four over three cards a row: two whole rows, 56 - 8 - 24.
    for (columns, min_overlap_instances) in [(1, 2), (3, 4)] {
        assert_eq!(
            overlap_window(ScanOverlapGeometry {
                columns,
                min_overlap_instances,
                ..DOWN
            }),
            window(2, 24, 23),
            "{columns} columns, {min_overlap_instances} pairs"
        );
    }
    // Along the horizontal axis, the widths: four pairs over three cards a row are two rows,
    // 200 - 30 - 80 = 90, less the tolerance 87; one pair over one column, 200 - 30 - 40 = 130.
    assert_eq!(overlap_window(ACROSS), window(2, 90, 87));
    assert_eq!(
        overlap_window(ScanOverlapGeometry {
            columns: 1,
            min_overlap_instances: 1,
            ..ACROSS
        }),
        window(1, 130, 127)
    );
    // A list too short for one more row than a card: no step at all.
    assert_eq!(
        overlap_window(ScanOverlapGeometry {
            area: rect(0, 4, 64, 20),
            ..DOWN
        }),
        window(1, 0, -1)
    );
}

/// A rectangle of the declaration.
fn boxed(x: i32, y: i32, width: i32, height: i32) -> Value {
    json!({"x": x, "y": y, "width": width, "height": height})
}

/// A drag whose largest step is `max`.
fn drag(max: u32) -> Value {
    json!({"kind": "drag", "from": boxed(20, 40, 20, 1), "to": boxed(20, 20, 20, 1),
           "duration_ms": 300, "min_content_step_px": 12, "max_content_step_px": max})
}

/// A scan along `geometry`'s axis over its area, with its spacing, pairs and tolerance, advanced by
/// `advance`.
fn declared(geometry: ScanOverlapGeometry, advance: Value) -> ScanDeclaration {
    let area = geometry.area;
    let axis = match geometry.axis {
        ScanAxis::Vertical => "vertical",
        ScanAxis::Horizontal => "horizontal",
    };
    serde_json::from_value(json!({
        "identity_feature": "member",
        "axis": axis,
        "advance": advance,
        "reposition": {"kind": "drag", "from": boxed(20, 50, 20, 1), "to": boxed(20, 8, 20, 1),
                       "duration_ms": 300, "max_content_step_px": 56},
        "settle": {"interval_ms": 1, "timeout_ms": 1000},
        "track": {"area": boxed(area.x, area.y, area.width, area.height),
                  "edge_margin_px": 4,
                  "signature": {"rect": boxed(8, 0, 4, 4), "columns": 1, "rows": 1},
                  "signature_max_distance_milli": 500,
                  "position_tolerance_px": geometry.position_tolerance_px,
                  "min_overlap_instances": geometry.min_overlap_instances,
                  "spacing": {"max_axis_gap_px": geometry.max_axis_gap_px,
                              "columns": geometry.columns,
                              "max_trailing_gap_px": 100, "max_cross_lead_px": 10,
                              "max_cross_gap_px": 10}},
        "start": {"check": "check/list_start", "rewind": false},
        "end": {"check": "check/list_end"},
        "bounds": {"max_viewports": 8, "max_reposition_viewports": 4, "max_ms": 120_000}
    }))
    .expect("a scan declaration")
}

#[test]
fn sc_a_declared_step_on_the_window_is_inside_and_one_pixel_more_is_beyond() {
    for (label, geometry, at) in [
        ("one column down", DOWN, 35),
        ("three cards a row across", ACROSS, 87),
    ] {
        let card = geometry.instance;
        assert_eq!(
            declared(geometry, drag(at)).step_beyond_overlap(card),
            None,
            "{label}: on the window"
        );
        assert_eq!(
            declared(geometry, drag(at + 1)).step_beyond_overlap(card),
            Some(1),
            "{label}: one pixel past it"
        );
    }
    // One column down, the largest step admission allows (the band 56 less the card 8): 13 past.
    assert_eq!(
        declared(DOWN, drag(48)).step_beyond_overlap(DOWN.instance),
        Some(13)
    );
    // A page flip whose pages align by their overlap is judged as a drag is.
    let paged = |max: u32| {
        json!({"kind": "rect", "rect": boxed(50, 50, 10, 6), "back_rect": boxed(50, 4, 10, 6),
               "min_content_step_px": 12, "max_content_step_px": max})
    };
    assert_eq!(
        declared(DOWN, paged(35)).step_beyond_overlap(DOWN.instance),
        None
    );
    assert_eq!(
        declared(DOWN, paged(36)).step_beyond_overlap(DOWN.instance),
        Some(1)
    );
    // One paged by page-order evidence needs no overlap, whatever its page step.
    let ordered = json!({"kind": "rect", "rect": boxed(50, 50, 10, 6),
                         "back_rect": boxed(50, 4, 10, 6),
                         "page_order": {"checks": ["check/page_0", "check/page_1"],
                                        "page_step_px": 500}});
    assert_eq!(
        declared(DOWN, ordered).step_beyond_overlap(DOWN.instance),
        None
    );
}
