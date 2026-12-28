// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522, since 0.12.198 (the coordinator's rulings of 12-28 on the factor the marks'
// places give; `contracts/display-adapter.md` section 15, "The factor the marks' places give"):
// `CalibrationMatching::calibrate` on frames drawn here, through the real frame gate and
// comparison. No device, no package and no clock but the comparison's own limit of 5 s.
//
// The base is 800x40, the frame 1350x60. A mark is a generated 24x24 picture of 3x3 cells, shown
// 3/2 times as large with its first corner on a whole multiple of 3 device pixels, so that at 1500
// (a 900x40 scale frame) the gate gives the template back exactly and the score peaks at 1.0: the
// picture's size says 1500, whatever factor its place says. Each sweep is a calibration's three
// steps over 1490 to 1510, falling back on 1000 to 8000. `far` lies 540 base pixels from the left
// anchor and `near` 150 from the right one.
//
// - `refine_a_peak_a_little_off_is_mended_by_where_the_marks_lie` (1): `far`'s middle is drawn 807
//   device pixels from the left edge, a factor of 1.4944, 0.37 % below the peak; `near` lies two
//   scale-frame pixels low under every factor, so 1500 is no farther out of place than any other
//   and its score places it. The marks give a factor within a thousandth of 1.4944, measured no
//   farther out of place. A base point 740 from the left anchor lands within a scale-frame pixel
//   of its place under that factor, and more than two off under 1500.
// - `refine_a_misplaced_candidate_is_mended_and_no_time_left_ends_it` (2): laid out by 1.455, the
//   best place of the sweep is 13 off, misplaced; the marks give about 1455, which no step had
//   scored, a pixel off at most. The time up at that one measure more is the whole's error.
// - `refine_a_factor_that_lies_farther_off_does_not_stand` (3): two marks laid out by 1.500 and one
//   by 1.488: the sweep places the factor between them, 2 off; the least squares lean to the two,
//   and the third is 3 off: refused, `calibration_misplaced`, and the placement as before.
// - `refine_marks_near_their_anchors_give_none` (4): at offsets of 145 and 145 a pixel would move
//   the factor by 0.0052: none is given, though the places say 1497 where 1496 was placed; at 155
//   and 155 (0.0048) one is.
// - `refine_a_factor_too_far_or_a_pure_scale_gives_none` (5): marks laid out by 1.350 around a peak
//   at 1493, 0.140 from the candidate placed: none. On a 1200x60 frame, the base at 3/2, a mark
//   drawn 4 pixels out of its place would give 1.490: none, since nothing there is moved by an
//   anchor. In (4) and (5) the sweep and the placement are the plain sweep's.
// - `refine_a_tie_between_unequal_insets_goes_to_the_factor_of_the_places` (6): on a 1440x60 frame
//   with insets of 60 left and 30 right and the anchors on the safe area, a mark anchored at the
//   middle, 380 base pixels left of it and laid out by 1.4947, and `near`. Every factor from 1490
//   to 1500 lies one pixel out of place, and the score picks 1500 of them; the marks give a factor
//   within a thousandth of 1.4947, one pixel out of place too and of a lower score, which stands.
//
// Since 0.12.199 a mark is found under the marks' factor by its place. The scores were worked out
// off the repository by a copy of the calibration's arithmetic:
//
// - `refine_a_mark_a_little_below_its_bar_is_found_by_its_place_whatever_else_looks_like_it` (7):
//   (1), whose `near` scores 1.0 under 1500 and 0.9677 under the marks' factor, with a bar of
//   0.9875: the sweep's own measure of that factor does not qualify, and it stands. So it does with
//   a copy of `near` at the frame's left edge, half of one cell gray, which under that factor scores
//   higher than `near` itself, 0.9730: the sweep's measure takes the mark for lying there.
// - `refine_a_mark_of_no_known_place_keeps_its_bar` (8): (1) with a third mark whose base place is
//   known on no axis and which scores 0.9655 under the marks' factor: with a bar of 0.85 the factor
//   stands, with one of 0.9875 it is refused, `calibration_unmatched`.
// - `refine_a_mark_placed_on_one_axis_is_found_where_one_place_of_its_strip_scores_so` (9): the
//   third mark of (8), its bar 0.9875 and its base place known down alone, so that its strip is the
//   frame's whole width. It is found; not with a copy in the strip that scores 0.9726, which is
//   more than 0.9375 too; again with one so gray that it does not.
// - `refine_a_mark_gone_from_its_place_lies_elsewhere_only_where_its_own_bar_is_reached` (10): (1)
//   with a finer picture for `near`, which falls from 1.0 under 1500 to 0.9083 under 1495, the
//   marks' factor, more than 0.05 below its bar of 0.97. `calibration_unmatched` and its own score;
//   so too beside a gray copy elsewhere, 0.9421, less than 0.05 below the bar. Beside a true copy
//   at 299, 0.9612 under 1500 and 0.9994 under 1495, the mark lies there, 541 off:
//   `calibration_misplaced`. `far` has a bar of 0.998, which it reaches under few factors, so that
//   none of the sweep's candidates takes the copy for the mark and gives a place of it.

use crate::{
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationMark, CalibrationMatching,
    CalibrationMeasurement, CalibrationPlacement, CalibrationPlan, CalibrationPoint, LabBaseScene,
    calibration_layout, lab_display_map_under, lab_scene_under, sweep_calibration,
};
use actingcommand_contract::{
    CaptureInsets, DisplayAnchor, DisplayArea, StandardPackDisplayLayout, TemplateAllowance,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_display_adapter::{Anchor, DisplayProblem, Point};
use actingcommand_recognition::{MatchMetric, Scene, SearchClock};
use serde_json::json;
use std::convert::Infallible;

const BASE: (u32, u32) = (800, 40);
const FRAME: (u32, u32) = (1350, 60);
/// A mark's side in the base; its cells are 8x8, those of the finer picture 4x4.
const SIDE: u32 = 24;
/// The gray of every pixel no mark covers.
const BACKGROUND: u8 = 128;
const PICTURES: [&[&str]; 4] = [
    &["#.#", ".##", "#.."],
    &["##.", "..#", ".#."],
    &[".#.", "#..", "#.#"],
    &["#.#..#", ".#.##.", "##.#.#", "..#.#.", "#.##.#", ".#..#."],
];
/// The finer picture.
const FINE: usize = 3;

/// The bar of every mark that names no other.
const BAR: f32 = 0.85;

/// A copy of a mark: the device pixel its first corner is drawn at, and how many of the first rows
/// of its template's first eight columns are gray.
type Alike = ((u32, u32), u32);

/// A mark: which picture, its base place and whether that is known across and down, its anchor, its
/// bar, the device pixel its first corner is drawn at, and the copies of it drawn elsewhere.
#[derive(Clone, Copy)]
struct Mark {
    picture: usize,
    base: (u32, u32),
    known: (bool, bool),
    anchor: DisplayAnchor,
    bar: f32,
    drawn: (u32, u32),
    alike: &'static [Alike],
}

/// The middle 540 from the left edge.
const fn far(x: u32, y: u32) -> Mark {
    left(0, 540, (x, y))
}

/// The middle 150 from the right edge.
const fn near(x: u32, y: u32) -> Mark {
    right(1, 150, (x, y))
}

const fn left(picture: usize, offset: u32, drawn: (u32, u32)) -> Mark {
    Mark {
        picture,
        base: (offset - SIDE / 2, 8),
        known: (true, true),
        anchor: DisplayAnchor::Left,
        bar: BAR,
        drawn,
        alike: &[],
    }
}

const fn right(picture: usize, offset: u32, drawn: (u32, u32)) -> Mark {
    Mark {
        picture,
        base: (BASE.0 - offset - SIDE / 2, 8),
        known: (true, true),
        anchor: DisplayAnchor::Right,
        bar: BAR,
        drawn,
        alike: &[],
    }
}

/// The gray of the picture `picture` at (x, y) of its template.
fn gray(picture: usize, x: u32, y: u32) -> u8 {
    let rows = PICTURES[picture];
    let cell = SIDE as usize / rows.len();
    if rows[y as usize / cell].as_bytes()[x as usize / cell] == b'#' {
        255
    } else {
        0
    }
}

fn template(picture: usize) -> Vec<u8> {
    let pixels = (0..SIDE)
        .flat_map(|y| (0..SIDE).map(move |x| gray(picture, x, y)))
        .flat_map(|value| [value; 3])
        .collect::<Vec<_>>();
    Frame::from_pixels(
        SIDE,
        SIDE,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a picture")
    .encode_png_fast()
    .expect("its PNG")
}

/// The template's pixel the middle of the device pixel `at` lies in, for a mark drawn from `from`
/// at 3/2.
fn template_pixel(from: u32, at: u32) -> Option<u32> {
    at.checked_sub(from)
        .map(|off| (2 * off + 1) / 3)
        .filter(|pixel| *pixel < SIDE)
}

fn drawn(size: (u32, u32), marks: &[Mark]) -> Scene {
    let shown = |x: u32, y: u32| {
        marks
            .iter()
            .flat_map(|mark| {
                let copies = mark.alike.iter().copied();
                std::iter::once((mark.drawn, 0))
                    .chain(copies)
                    .map(move |(from, grayed)| (mark.picture, from, grayed))
            })
            .find_map(|(picture, from, grayed)| {
                let across = template_pixel(from.0, x)?;
                let down = template_pixel(from.1, y)?;
                Some(if across < 8 && down < grayed {
                    BACKGROUND
                } else {
                    gray(picture, across, down)
                })
            })
            .unwrap_or(BACKGROUND)
    };
    let mut pixels = Vec::with_capacity((size.0 * size.1 * 3) as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            pixels.extend([shown(x, y); 3]);
        }
    }
    Scene::from_rgb8(size.0, size.1, &pixels).expect("the frame")
}

/// An instance's rule on the screen; each candidate gives it its factor.
fn rule() -> StandardPackDisplayLayout {
    serde_json::from_value(json!({
        "schema_version": "actingcommand.display-layout.v1",
        "game": "neutral",
        "scale": {"by": "height", "area": "screen"},
        "anchor_area": "screen",
        "correction": {"radius_px": 0}
    }))
    .expect("a display rule")
}

fn plan(range: (u32, u32)) -> CalibrationPlan {
    CalibrationPlan::new(range, Some((1000, 8000)), CALIBRATION_STEPS_MILLI.to_vec())
        .expect("a plan")
        .follow_place()
}

/// What `take` makes of the comparison of `marks` and of the way the frame of `size` that shows
/// them is brought under a factor.
fn on_frame<T>(
    size: (u32, u32),
    marks: &[Mark],
    take: impl FnOnce(&CalibrationMatching<'_>, &dyn Fn(u32) -> LabBaseScene) -> T,
) -> T {
    on_display(size, None, marks, take)
}

/// [`on_frame`] with the anchors on the safe area `insets` leave, where they are given.
fn on_display<T>(
    size: (u32, u32),
    insets: Option<CaptureInsets>,
    marks: &[Mark],
    take: impl FnOnce(&CalibrationMatching<'_>, &dyn Fn(u32) -> LabBaseScene) -> T,
) -> T {
    let (scene, mut rule, clock) = (drawn(size, marks), rule(), SearchClock::system());
    if insets.is_some() {
        rule.anchor_area = DisplayArea::SafeArea;
    }
    let templates = marks
        .iter()
        .map(|mark| template(mark.picture))
        .collect::<Vec<_>>();
    let declared = marks
        .iter()
        .zip(&templates)
        .map(|(mark, png)| CalibrationMark {
            id: "mark",
            template_png: png,
            template: (SIDE, SIDE),
            mask: None,
            factors_milli: vec![1000],
            threshold: mark.bar,
            base_place: (
                mark.known.0.then_some(i64::from(mark.base.0)),
                mark.known.1.then_some(i64::from(mark.base.1)),
            ),
            anchor: Some(mark.anchor),
        })
        .collect::<Vec<_>>();
    let matching = CalibrationMatching {
        marks: &declared,
        metric: MatchMetric::CorrelationCoefficientNormalized,
        allowance: TemplateAllowance::NONE,
        clock: &clock,
    };
    take(&matching, &|factor| {
        let layout = calibration_layout(&rule, factor);
        lab_scene_under(BASE, &scene, Some(&layout), insets)
            .expect("the gate takes the frame")
            .expect("its scale frame")
    })
}

/// The calibration by `plan` of the frame of `size` that shows `marks`.
fn measured(size: (u32, u32), plan: &CalibrationPlan, marks: &[Mark]) -> CalibrationMeasurement {
    measured_on(size, None, plan, marks)
}

/// [`measured`] with the anchors on the safe area `insets` leave, where they are given.
fn measured_on(
    size: (u32, u32),
    insets: Option<CaptureInsets>,
    plan: &CalibrationPlan,
    marks: &[Mark],
) -> CalibrationMeasurement {
    on_display(size, insets, marks, |matching, scale| {
        matching
            .calibrate(
                plan,
                |factor| -> Result<LabBaseScene, Infallible> { Ok(scale(factor)) },
                |error| panic!("every candidate is searched: {error:?}"),
            )
            .unwrap_or_else(|never| match never {})
    })
}

/// That `measured`, of the frame of `size` that shows `marks`, holds no refinement, and its sweep
/// and placement are those of the plain sweep.
#[track_caller]
fn assert_as_without_places(
    measured: &CalibrationMeasurement,
    size: (u32, u32),
    plan: &CalibrationPlan,
    marks: &[Mark],
) {
    assert_eq!(measured.refinement, None);
    let plain = on_frame(size, marks, |matching, scale| {
        sweep_calibration(
            plan,
            |factor| -> Result<CalibrationPoint, Infallible> {
                let frame = scale(factor);
                Ok(matching
                    .score(factor, &frame.map, &frame.scene)
                    .expect("scored"))
            },
            || Ok(false),
        )
        .unwrap_or_else(|never| match never {})
    });
    assert_eq!(measured.sweep, plain);
    assert_eq!(
        measured.placement,
        plain.placement(CALIBRATION_TOLERANCE_PX)
    );
}

/// The device pixel the base point 740 from the left anchor lands at under `factor`.
fn lands(factor: u32) -> i64 {
    let map = lab_display_map_under(
        BASE,
        FRAME,
        Some(&calibration_layout(&rule(), factor)),
        None,
    )
    .expect("a map");
    let at = map
        .map_point(Point::new(740, 20), Some(Anchor::Left))
        .expect("inside the scale frame");
    map.device_point(at).x
}

#[test]
fn refine_a_peak_a_little_off_is_mended_by_where_the_marks_lie() {
    let measured = measured(FRAME, &plan((1490, 1510)), &[far(789, 12), near(1107, 15)]);
    let refinement = measured.refinement.expect("the marks give a factor");
    let (scored, refined) = (refinement.scored, refinement.refined);
    assert_eq!(
        (scored.factor_milli, scored.misplaced_px),
        (1500, Some(2)),
        "{measured:?}"
    );
    assert!(scored.score > 0.999, "{scored:?}");
    assert_eq!(measured.placement, CalibrationPlacement::Placed(scored));

    // 807 / 540 = 1.49444.
    assert!(
        (1494..=1495).contains(&refined.factor_milli),
        "{refinement:?}"
    );
    assert_eq!(refinement.refused(), None, "{refinement:?}");
    assert_eq!(refined.misplaced_px, Some(2), "{refinement:?}");

    // The point's own place is 740 * 807 / 540 = 1105.89; in 540ths of a device pixel, a
    // scale-frame pixel is at least 540 * 1.494 = 806 of them, and 810 under 1500.
    let off = |factor: u32| (lands(factor) * 540 - 740 * 807).abs();
    assert!(off(refined.factor_milli) <= 806, "{refinement:?}");
    assert!(off(scored.factor_milli) > 2 * 810, "{refinement:?}");
}

#[test]
fn refine_a_tie_between_unequal_insets_goes_to_the_factor_of_the_places() {
    // The anchors lie on 60 to 1410 of the 1440 pixels: the middle at 735, the end at 1410.
    let insets = CaptureInsets {
        left: 60,
        top: 0,
        right: 30,
        bottom: 0,
    };
    // Its middle 380 left of the base's, drawn 568 left of the anchor: 568 / 380 = 1.49474. The
    // other's 225 / 150 = 1.5, within a device pixel of 1.49474, and a scale-frame pixel low.
    let middle = Mark {
        base: (BASE.0 / 2 - 380 - SIDE / 2, 8),
        anchor: DisplayAnchor::Center,
        ..far(149, 12)
    };
    let measured = measured_on(
        (1440, 60),
        Some(insets),
        &plan((1490, 1510)),
        &[middle, near(1167, 13)],
    );
    let refinement = measured.refinement.expect("the marks give a factor");
    let (scored, refined) = (refinement.scored, refinement.refined);
    assert_eq!(measured.placement, CalibrationPlacement::Placed(scored));
    assert_eq!(
        (scored.factor_milli, scored.misplaced_px),
        (1500, Some(1)),
        "{measured:?}"
    );
    assert!(
        (1494..=1495).contains(&refined.factor_milli),
        "{refinement:?}"
    );
    // As far out of place as the placed candidate and of the lower score: it is taken all the same.
    assert_eq!(refined.misplaced_px, Some(1), "{refinement:?}");
    assert!(refined.score < scored.score, "{refinement:?}");
    assert_eq!(refinement.refused(), None, "{refinement:?}");
}

/// The bar of a mark that scores 1.0 under 1500 and a little below it under the marks' factor.
const HIGH: f32 = 0.9875;

/// What the sweep of `measured` made of the refined factor itself, one of its finest step's.
#[track_caller]
fn swept(measured: &CalibrationMeasurement, refined: CalibrationPoint) -> CalibrationPoint {
    measured
        .sweep
        .finest
        .iter()
        .copied()
        .find(|point| point.factor_milli == refined.factor_milli)
        .expect("the sweep measured that factor")
}

#[test]
fn refine_a_mark_a_little_below_its_bar_is_found_by_its_place_whatever_else_looks_like_it() {
    let cases: [&'static [Alike]; 2] = [&[], &[((0, 12), 4)]];
    for alike in cases {
        let copied = !alike.is_empty();
        let marks = [
            far(789, 12),
            Mark {
                bar: HIGH,
                alike,
                ..near(1107, 15)
            },
        ];
        let measured = measured(FRAME, &plan((1490, 1510)), &marks);
        let refinement = measured.refinement.expect("the marks give a factor");
        let (scored, refined) = (refinement.scored, refinement.refined);
        assert_eq!(
            measured.placement,
            CalibrationPlacement::Placed(scored),
            "{alike:?}"
        );
        assert_eq!(scored.factor_milli, 1500, "{alike:?}: {refinement:?}");
        assert!(
            (1494..=1495).contains(&refined.factor_milli),
            "{alike:?}: {refinement:?}"
        );

        // As the sweep measures it a mark is short of its bar, and with the copy lies there.
        let swept = swept(&measured, refined);
        assert!(!swept.qualified, "{alike:?}: {swept:?}");
        assert_eq!(
            swept.misplaced_px.is_some_and(|off| off > 700),
            copied,
            "{alike:?}: {swept:?}"
        );
        assert_eq!(swept.score > refined.score, copied, "{swept:?}");

        // By its place it is found, and the score is its own.
        assert_eq!(refinement.refused(), None, "{alike:?}: {refinement:?}");
        assert_eq!(
            refined.misplaced_px,
            Some(CALIBRATION_TOLERANCE_PX),
            "{alike:?}: {refinement:?}"
        );
        let score = refinement.refined_score().expect("the marks were measured");
        assert!(
            score < HIGH - 0.015 && score > HIGH - 0.025,
            "{alike:?}: {refinement:?}"
        );
    }
}

#[test]
fn refine_a_mark_of_no_known_place_keeps_its_bar() {
    for (bar, refused) in [
        (BAR, None),
        (HIGH, Some(DisplayProblem::CalibrationUnmatched)),
    ] {
        let marks = [
            far(789, 12),
            near(1107, 15),
            Mark {
                known: (false, false),
                bar,
                ..left(2, 300, (225, 12))
            },
        ];
        let measured = measured(FRAME, &plan((1490, 1510)), &marks);
        let refinement = measured.refinement.expect("the marks give a factor");
        assert_eq!(
            refinement.scored.factor_milli, 1500,
            "{bar}: {refinement:?}"
        );
        assert_eq!(refinement.refused(), refused, "{bar}: {refinement:?}");
        assert!(
            refinement
                .refined_score()
                .is_some_and(|score| (0.96..0.97).contains(&score)),
            "{bar}: {refinement:?}"
        );
    }
}

#[test]
fn refine_a_mark_placed_on_one_axis_is_found_where_one_place_of_its_strip_scores_so() {
    let cases: [(&'static [Alike], Option<DisplayProblem>); 3] = [
        (&[], None),
        (&[((0, 12), 4)], Some(DisplayProblem::CalibrationUnmatched)),
        (&[((0, 12), 12)], None),
    ];
    for (alike, refused) in cases {
        let marks = [
            far(789, 12),
            near(1107, 15),
            Mark {
                known: (false, true),
                bar: HIGH,
                alike,
                ..left(2, 300, (225, 12))
            },
        ];
        let measured = measured(FRAME, &plan((1490, 1510)), &marks);
        let refinement = measured.refinement.expect("the marks give a factor");
        assert_eq!(
            (
                refinement.scored.factor_milli,
                refinement.refined.factor_milli
            ),
            (1500, 1495),
            "{alike:?}: {refinement:?}"
        );
        assert_eq!(refinement.refused(), refused, "{alike:?}: {refinement:?}");
    }
}

#[test]
fn refine_a_mark_gone_from_its_place_lies_elsewhere_only_where_its_own_bar_is_reached() {
    let cases: [(&'static [Alike], DisplayProblem); 3] = [
        (&[], DisplayProblem::CalibrationUnmatched),
        (&[((0, 12), 8)], DisplayProblem::CalibrationUnmatched),
        (&[((299, 12), 0)], DisplayProblem::CalibrationMisplaced),
    ];
    for (alike, refused) in cases {
        let marks = [
            Mark {
                bar: 0.998,
                ..far(789, 12)
            },
            Mark {
                picture: FINE,
                bar: 0.97,
                alike,
                ..near(1107, 15)
            },
        ];
        let measured = measured(FRAME, &plan((1490, 1510)), &marks);
        let refinement = measured.refinement.expect("the marks give a factor");
        let refined = refinement.refined;
        assert_eq!(
            (refinement.scored.factor_milli, refined.factor_milli),
            (1500, 1495),
            "{alike:?}: {refinement:?}"
        );
        assert_eq!(
            refinement.refused(),
            Some(refused),
            "{alike:?}: {refinement:?}"
        );
        // Not found, it is told by its own place and score; found elsewhere, by those there.
        let elsewhere = refused == DisplayProblem::CalibrationMisplaced;
        assert_eq!(
            refined.misplaced_px,
            Some(if elsewhere { 541 } else { 2 }),
            "{alike:?}: {refinement:?}"
        );
        assert_eq!(
            refinement
                .refined_score()
                .is_some_and(|score| (0.90..0.92).contains(&score)),
            !elsewhere,
            "{alike:?}: {refinement:?}"
        );
    }
}

#[test]
fn refine_a_misplaced_candidate_is_mended_and_no_time_left_ends_it() {
    // 786 / 540 = 1.4556 and (1350 - 1132) / 150 = 1.4533.
    let (plan, marks) = (plan((1490, 1510)), [far(768, 12), near(1114, 12)]);
    let measured = measured(FRAME, &plan, &marks);
    let refinement = measured.refinement.expect("the marks give a factor");
    assert_eq!(
        measured.placement,
        CalibrationPlacement::Misplaced(refinement.scored)
    );
    assert!(
        refinement
            .scored
            .misplaced_px
            .is_some_and(|off| off > 5 * CALIBRATION_TOLERANCE_PX),
        "{refinement:?}"
    );
    assert!(
        (1454..=1456).contains(&refinement.refined.factor_milli),
        "{refinement:?}"
    );
    assert_eq!(refinement.refused(), None, "{refinement:?}");
    assert!(
        refinement.refined.misplaced_px.is_some_and(|off| off <= 1),
        "{refinement:?}"
    );

    // Every candidate of the sweep is brought in time, and the one of the marks' factor is not.
    let swept = measured.sweep.curve.len();
    let mut brought = 0;
    let ended = on_frame(FRAME, &marks, |matching, scale| {
        matching.calibrate(
            &plan,
            |factor| {
                if brought == swept {
                    return Err("the time is up");
                }
                brought += 1;
                Ok(scale(factor))
            },
            |error| panic!("every candidate is searched: {error:?}"),
        )
    });
    assert_eq!(ended, Err("the time is up"));
    assert_eq!(brought, swept);
}

#[test]
fn refine_a_factor_that_lies_farther_off_does_not_stand() {
    // (792 + 18) / 540 = (1350 - 540) / 540 = 1.5 and (726 + 18) / 500 = 1.488.
    let marks = [
        far(792, 12),
        right(1, 540, (522, 12)),
        left(2, 500, (726, 12)),
    ];
    let measured = measured(FRAME, &plan((1490, 1510)), &marks);
    let refinement = measured.refinement.expect("the marks give a factor");
    let (scored, refined) = (refinement.scored, refinement.refined);
    assert_eq!(measured.placement, CalibrationPlacement::Placed(scored));
    assert_eq!(scored.misplaced_px, Some(2), "{refinement:?}");
    assert!(
        refined.factor_milli > scored.factor_milli && refined.qualified,
        "{refinement:?}"
    );
    assert_eq!(refined.misplaced_px, Some(3), "{refinement:?}");
    assert_eq!(
        refinement.refused(),
        Some(DisplayProblem::CalibrationMisplaced)
    );
}

#[test]
fn refine_marks_near_their_anchors_give_none() {
    let plan = plan((1490, 1510));
    let marks = [left(0, 145, (199, 12)), right(1, 145, (1115, 12))];
    let short = measured(FRAME, &plan, &marks);
    assert!(
        matches!(short.placement, CalibrationPlacement::Placed(_)),
        "{short:?}"
    );
    assert_as_without_places(&short, FRAME, &plan, &marks);

    let marks = [left(0, 155, (212, 12)), right(1, 155, (1102, 12))];
    let enough = measured(FRAME, &plan, &marks);
    assert!(enough.refinement.is_some(), "{enough:?}");
}

#[test]
fn refine_a_factor_too_far_or_a_pure_scale_gives_none() {
    // 729 / 540 = 1.35 and (1350 - 1147) / 150 = 1.3533.
    let (wide, marks) = (plan((1490, 1510)), [far(711, 12), near(1129, 12)]);
    let apart = measured(FRAME, &wide, &marks);
    assert!(
        matches!(apart.placement, CalibrationPlacement::Misplaced(_)),
        "{apart:?}"
    );
    assert_as_without_places(&apart, FRAME, &wide, &marks);

    // The base's own ratio at 3/2: one factor, and `far` at 524 where the base has it at 528.
    let (pure, frame) = (plan((1500, 1500)), (1200, 60));
    let marks = [far(786, 12), near(957, 12)];
    let moved = measured(frame, &pure, &marks);
    match moved.placement {
        CalibrationPlacement::Misplaced(point) => {
            assert_eq!((point.factor_milli, point.misplaced_px), (1500, Some(4)));
        }
        other => panic!("out of its place: {other:?}"),
    }
    assert_as_without_places(&moved, frame, &pure, &marks);
}
