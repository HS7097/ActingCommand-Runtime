// SPDX-License-Identifier: AGPL-3.0-only

// The suppression of a layout's instance rectangles (since 0.12.206; `package` revision 60;
// contracts/candidate-projection.md, "Generation"; contracts/selection-graph.md, "Pack schema
// `0.7`"): a `repeated_anchor` layout that declares `instance_suppress_iou_milli` leaves out an
// anchor match whose instance rectangle overlaps, by more than that many thousandths of their
// union, the instance rectangle of a match already taken by score; before `max_instances` is
// counted and the instances are numbered. Without the member every match is an instance, as before.
//
// Every expected value comes from those rules and the fixtures below, never from the code. The
// anchor is narrow, 4 x 20: each of its rows has two bright pixels and two dark ones, the bright
// pair left or right as `ROWS` says, so a copy with `k` of its rows mirrored has the same mean and
// contrast and correlates with it at exactly 1 - k / 10. The frame between the marks is the anchor's
// mean, where a window has no contrast and scores 0. An instance is 90 x 30 around its mark: two
// marks 10 px apart do not touch (their boxes are 4 px wide), and their instances share 80 of 100
// columns, 800 thousandths; two 80 px apart share 10 of 170, 58. No clock is read.

use super::*;
use actingcommand_contract::ResourceDeclarationReason;

const WIDTH: u32 = 200;
const HEIGHT: u32 = 50;
/// The gray between the marks: the mean of `BRIGHT` and `DARK`.
const MEAN: u8 = 130;
const BRIGHT: u8 = 220;
const DARK: u8 = 40;
/// The side of each row's bright pair: `A` left, `B` right.
const ROWS: &[u8; 20] = b"AABABBBAABAAABBABBAB";
const ANCHOR: &str = "ui/mark";
/// The pointer of the member in the pack's one layout.
const MEMBER_POINTER: &str = "/candidate_layouts/0/instance_suppress_iou_milli";

/// One instance as projected: its ID, the left edge of its mark and its score in tenths.
type Instance = (String, i32, i64);

/// The anchor with its first `mirrored` rows mirrored: it scores 1 - `mirrored` / 10.
fn mark(mirrored: usize) -> Gray {
    Gray::from_fn(4, 20, |x, y| {
        let row = y as usize;
        let bright_left = (ROWS[row] == b'A') != (row < mirrored);
        if (x < 2) == bright_left { BRIGHT } else { DARK }
    })
}

/// The frame of one row of marks at y 10, each `(x, mirrored)`.
fn marks(row: &[(u32, usize)]) -> Scene {
    let mut frame = Frame::new(WIDTH, HEIGHT, MEAN);
    for &(x, mirrored) in row {
        frame.draw(x, 10, &mark(mirrored), |value| value);
    }
    frame.scene()
}

/// The marks' layout, each instance with its mark's score, declaring the member when given.
fn marks_layout(instance_suppress: Option<Value>) -> Value {
    let mut declared = layout(
        ANCHOR,
        rect(-2, -5, 90, 30),
        rect(0, 0, 10, 10),
        json!([{"name": "match", "value": "anchor_milli"}]),
    );
    if let Some(milli) = instance_suppress {
        declared["instance_suppress_iou_milli"] = milli;
    }
    declared
}

/// The pack of the marks' layout `layout`: the anchor searched over the whole frame, at 0.6.
fn marks_pack(layout: Value) -> Value {
    pack(
        WIDTH,
        HEIGHT,
        vec![icon_target(ANCHOR, json!("full_frame"), 0.6)],
        layout,
    )
}

/// The instances `layout` projects on `scene`, and how many matches its member left out.
fn instances(layout: Value, scene: &Scene) -> (Vec<Instance>, Option<usize>) {
    let evaluator = evaluator(marks_pack(layout), &mark(0));
    let (projection, _, judged) = evaluator
        .scene_context(scene)
        .project_candidates_judged(LAYOUT)
        .unwrap_or_else(|failure| panic!("the marks project: {failure}"));
    let projected = projection
        .candidates()
        .iter()
        .map(|candidate| {
            let Some(CandidateFeature::Integer { value, .. }) = candidate.features.get("match")
            else {
                panic!("{candidate:?}: every mark's instance lies in the frame");
            };
            (
                candidate.id.clone(),
                candidate.rect.x + 2,
                (value + 50) / 100,
            )
        })
        .collect();
    (projected, judged.suppressed_instances())
}

/// The instance `index` of the layout: its mark at `x`, its score in tenths.
fn instance(index: usize, x: i32, tenths: i64) -> Instance {
    (format!("{LAYOUT}#{index:02}"), x, tenths)
}

// The case it is for: two marks 10 px apart, whose own boxes do not touch and whose instances share
// 800 thousandths. With the member at 500 only the one of the higher score is an instance, whichever
// of the two lies first in the frame, and one match was left out. Without the member both are
// instances, as before, and no count is given.
#[test]
fn instance_suppress_of_two_marks_ten_pixels_apart_the_higher_score_is_the_instance() {
    for (row, kept) in [([(10, 1), (20, 3)], 10), ([(10, 3), (20, 1)], 20)] {
        let scene = marks(&row);
        assert_eq!(
            instances(marks_layout(Some(json!(500))), &scene),
            (vec![instance(0, kept, 9)], Some(1)),
            "{row:?}"
        );
        let (both, left_out) = instances(marks_layout(None), &scene);
        assert_eq!(
            both.iter().map(|(_, x, _)| *x).collect::<Vec<_>>(),
            [10, 20],
            "{row:?}"
        );
        assert_eq!(left_out, None, "{row:?}");
    }
}

// The comparison is strict: instances that share 800 thousandths are both kept at 800 and one is
// left out at 799.
#[test]
fn instance_suppress_an_overlap_of_exactly_the_value_keeps_both() {
    let scene = marks(&[(10, 1), (20, 3)]);
    assert_eq!(
        instances(marks_layout(Some(json!(799))), &scene),
        (vec![instance(0, 10, 9)], Some(1))
    );
    assert_eq!(
        instances(marks_layout(Some(json!(800))), &scene),
        (vec![instance(0, 10, 9), instance(1, 20, 7)], Some(0))
    );
}

// Neighbours 80 px apart share 58 thousandths, below the value: both stay, and a repeated match
// before the first or between the two is left out before the instances are numbered, so the numbers
// run on without it. The value 0 leaves out every instance that overlaps one already taken: of the
// two neighbours of one score the first by `y`, then `x`, stays.
#[test]
fn instance_suppress_neighbours_stay_and_are_numbered_without_the_repeated_match() {
    for (row, first) in [
        ([(10, 1), (20, 3), (90, 1)], 10),
        ([(10, 3), (20, 1), (90, 1)], 20),
    ] {
        assert_eq!(
            instances(marks_layout(Some(json!(500))), &marks(&row)),
            (vec![instance(0, first, 9), instance(1, 90, 9)], Some(1)),
            "{row:?}"
        );
    }
    let scene = marks(&[(10, 1), (20, 3), (90, 1)]);
    assert_eq!(
        instances(marks_layout(Some(json!(0))), &scene),
        (vec![instance(0, 10, 9)], Some(2))
    );
}

// A match already left out suppresses nothing: marks at 10, 30 and 60 with the scores 0.9, 0.8 and
// 0.7. The instances at 10 and 30 share 70 of 110 columns (636), those at 30 and 60 60 of 120 (500),
// those at 10 and 60 40 of 140 (285). At 400 the second is left out by the first, and the third,
// which only the second would leave out, stays.
#[test]
fn instance_suppress_a_match_left_out_leaves_no_other_out() {
    let scene = marks(&[(10, 1), (30, 2), (60, 3)]);
    assert_eq!(
        instances(marks_layout(Some(json!(400))), &scene),
        (vec![instance(0, 10, 9), instance(1, 60, 7)], Some(1))
    );
}

// The budget counts what is left: three matches of two objects exceed a `max_instances` of 2 without
// the member, in the words it always had, and project with it. Above the budget with the member, the
// failure also says how many matches had been left out before the count.
#[test]
fn instance_suppress_comes_before_the_budget_of_instances() {
    let scene = marks(&[(10, 1), (20, 3), (90, 1)]);
    let bounded = |instance_suppress: Option<Value>, max_instances: u32| {
        let mut layout = marks_layout(instance_suppress);
        layout["max_instances"] = json!(max_instances);
        layout
    };
    assert_eq!(
        instances(bounded(Some(json!(500)), 2), &scene),
        (vec![instance(0, 10, 9), instance(1, 90, 9)], Some(1))
    );
    for (layout, detail) in [
        (
            bounded(None, 2),
            "layout_id=layout/marks count=3 limit_count=2",
        ),
        (
            bounded(Some(json!(500)), 1),
            "layout_id=layout/marks count=2 limit_count=1 suppressed_instances=1",
        ),
    ] {
        let over = evaluator(marks_pack(layout), &mark(0))
            .scene_context(&scene)
            .project_candidates(LAYOUT)
            .expect_err("more instances than the layout's budget");
        assert_eq!(over.code().as_str(), "candidate_projection_budget_exceeded");
        assert_eq!(over.item(), "candidates");
        assert_eq!(over.detail(), detail);
    }
}

// An anchor searched at two factors: the instance rectangles compared are the scaled ones. A pair 10
// px apart at the anchor's own size shares 800 thousandths, and a pair 10 px apart at twice the size,
// whose instances are 180 px wide, 170 of 190 columns, 894. At 850 only the larger pair loses one (of
// two matches of one score the first by `x` stays); at 900 neither does.
#[test]
fn instance_suppress_compares_the_rectangles_scaled_by_the_matched_factor() {
    let own = mark(0);
    let twice = own.scaled(2000);
    let mut frame = Frame::new(240, 130, MEAN);
    for x in [10, 20] {
        frame.draw(x, 10, &own, |value| value);
        frame.draw(x, 60, &twice, |value| value);
    }
    let scene = frame.scene();
    let projected = |milli: u16| {
        let mut target = icon_target(ANCHOR, json!("full_frame"), 0.9);
        target["scales"] = json!({"factors_milli": [1000, 2000]});
        let evaluator = evaluator(
            pack(240, 130, vec![target], marks_layout(Some(json!(milli)))),
            &own,
        );
        let (projection, _, judged) = evaluator
            .scene_context(&scene)
            .project_candidates_judged(LAYOUT)
            .unwrap_or_else(|failure| panic!("the marks project: {failure}"));
        (boxes(&projection), judged.suppressed_instances())
    };
    let small = [
        (rect(8, 5, 90, 30), rect(10, 10, 10, 10)),
        (rect(18, 5, 90, 30), rect(20, 10, 10, 10)),
    ];
    let large = [
        (rect(6, 50, 180, 60), rect(10, 60, 20, 20)),
        (rect(16, 50, 180, 60), rect(20, 60, 20, 20)),
    ];
    assert_eq!(
        projected(850),
        (vec![small[0], small[1], large[0]], Some(1))
    );
    assert_eq!(
        projected(900),
        (vec![small[0], small[1], large[0], large[1]], Some(0))
    );
}

// The pack's reader takes 0 to 999: 1000 is refused by the pack's rules at the member, in the words
// of `suppress_iou_milli`; a value that is no unsigned integer, `null` too, on the wire, at the
// member; the member on a `fixed_slots` layout as a field of the other kind. A member no reader
// knows is refused with the same reason, which is what a reader before this revision says of this
// one.
#[test]
fn instance_suppress_the_pack_reader_takes_0_to_999_on_a_repeated_anchor_layout_only() {
    let read = |layout: Value| {
        RecognitionEvaluator::with_asset_resolver(
            load_pack_from_json_str(&marks_pack(layout).to_string())?,
            Arc::new(Assets(mark(0).png())),
        )
    };
    for milli in [0, 999] {
        if let Err(error) = read(marks_layout(Some(json!(milli)))) {
            panic!("{milli}: {}", error.message());
        }
    }
    let over = read(marks_layout(Some(json!(1000)))).expect_err("above 999");
    assert!(
        over.message()
            .contains(&format!("{MEMBER_POINTER} must be 0..=999")),
        "{}",
        over.message()
    );

    let refused = |layout: Value, pointer: &str, reason: ResourceDeclarationReason| {
        let error = read(layout).expect_err(pointer);
        let issue = error
            .declaration_issue()
            .unwrap_or_else(|| panic!("{pointer}: no declaration issue: {}", error.message()));
        assert_eq!(issue.field_path, pointer, "{}", error.message());
        assert_eq!(issue.reason, reason, "{}", error.message());
    };
    for written in [json!("500"), json!(0.5), json!(-1), Value::Null] {
        refused(
            marks_layout(Some(written)),
            MEMBER_POINTER,
            ResourceDeclarationReason::InvalidType,
        );
    }
    refused(
        json!({
            "id": LAYOUT, "page_id": "room", "kind": "fixed_slots",
            "features": [{"name": "open", "value": "passed"}],
            "slots": [{"rect": {"x": 0, "y": 0, "width": 8, "height": 8},
                       "click": {"x": 0, "y": 0, "width": 8, "height": 8},
                       "targets": {"open": ANCHOR}}],
            "instance_suppress_iou_milli": 500
        }),
        MEMBER_POINTER,
        ResourceDeclarationReason::UnknownField,
    );
    let mut unknown = marks_layout(None);
    unknown["instance_overlap_milli"] = json!(500);
    refused(
        unknown,
        "/candidate_layouts/0/instance_overlap_milli",
        ResourceDeclarationReason::UnknownField,
    );
}
