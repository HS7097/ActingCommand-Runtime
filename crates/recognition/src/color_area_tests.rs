// SPDX-License-Identifier: AGPL-3.0-only

// The colors of an area (`contracts/actinglab-capabilities.md`, "Colors of an area"): the share is
// `keep_colors`' own, on its golden region and at every tolerance; the comparison of two areas does
// not move under one constant added to both and shrinks where one is cut off at 255; what an area's
// size still holds a pixel off, by the rule and measured on a frame; an area outside the frame is
// refused, never clipped; the main colors are those of the pixels, in whatever order they lie; the
// one rule of a declared share refuses what one pixel would lose and passes from its least share on.
// Frames are synthetic.

use super::*;
use crate::preprocess::PreprocessErrorReason;

/// The colored region of `keep_colors`' golden bytes, 4x2, row-major.
const COLORED: [[u8; 3]; 8] = [
    [255, 255, 255],
    [240, 240, 232],
    [250, 30, 20],
    [20, 200, 40],
    [30, 60, 220],
    [128, 128, 128],
    [100, 200, 50],
    [0, 0, 0],
];
/// The colors it is kept by.
const KEPT: [[u8; 3]; 2] = [[255, 255, 255], [120, 128, 136]];
const BACKGROUND: [u8; 3] = [10, 20, 30];
const YELLOW: [u8; 3] = [250, 210, 60];

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// A frame of `width` x `height`, each pixel by its place.
fn frame(width: u32, height: u32, pixel: impl Fn(i32, i32) -> [u8; 3]) -> Scene {
    let side = |length: u32| 0..i32::try_from(length).expect("a frame's side");
    let pixels = side(height)
        .flat_map(|y| side(width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect::<Vec<_>>();
    Scene::from_rgb8(width, height, &pixels).expect("a frame")
}

fn holds(area: Rect, x: i32, y: i32) -> bool {
    (area.x..area.x + area.width).contains(&x) && (area.y..area.y + area.height).contains(&y)
}

/// A 20x20 frame of the background with `areas`, each of one color.
fn painted(areas: &[(Rect, [u8; 3])]) -> Scene {
    frame(20, 20, |x, y| {
        areas
            .iter()
            .find(|(area, _)| holds(*area, x, y))
            .map_or(BACKGROUND, |(_, color)| *color)
    })
}

/// A 10-wide frame of the colors of `runs`, `(color, count)`, in that order.
fn runs(runs: &[([u8; 3], usize)]) -> Scene {
    let pixels = runs
        .iter()
        .flat_map(|(color, count)| std::iter::repeat_n(*color, *count))
        .collect::<Vec<_>>();
    assert_eq!(pixels.len() % 10, 0, "whole rows");
    let height = u32::try_from(pixels.len() / 10).expect("a frame's height");
    Scene::from_rgb8(10, height, &pixels.concat()).expect("a frame")
}

fn near(colors: &[[u8; 3]], tolerance: u8) -> NearColors {
    NearColors::new(colors.to_vec(), tolerance).expect("legal colors")
}

fn shown(color: [u8; 3], pixels: u64, share_milli: u32) -> MainColor {
    MainColor {
        color,
        pixels,
        share_milli,
    }
}

#[test]
fn the_share_is_what_keep_colors_keeps() {
    let scene = Scene::from_rgb8(4, 2, &COLORED.concat()).expect("the golden region");
    let whole = rect(0, 0, 4, 2);
    for (tolerance, near_pixels, share_milli) in [(23, 3, 375), (22, 2, 250)] {
        let share = near(&KEPT, tolerance).share(&scene, whole).expect("shared");
        assert_eq!((share.pixels, share.near_pixels), (8, near_pixels));
        assert_eq!(share.share_milli(), share_milli);
    }
    for tolerance in 0..=MAX_NEAR_TOLERANCE {
        let kept = scene
            .preprocess_region(
                whole,
                &Preprocess::new(vec![PreprocessStep::KeepColors {
                    colors: KEPT.to_vec(),
                    tolerance,
                }])
                .expect("a legal chain"),
            )
            .expect("applied");
        let share = near(&KEPT, tolerance).share(&scene, whole).expect("shared");
        assert_eq!(share.share_milli(), kept.evidence.kept_milli, "{tolerance}");
    }
}

#[test]
fn colors_and_tolerances_keep_colors_would_refuse_are_refused() {
    let reason = |colors: Vec<[u8; 3]>| match NearColors::new(colors, 16) {
        Err(ColorAreaError::Colors(error)) => error.reason(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        reason(Vec::new()),
        PreprocessErrorReason::ColorCount { count: 0 }
    );
    assert_eq!(
        reason((0..9).map(|level| [level; 3]).collect()),
        PreprocessErrorReason::ColorCount { count: 9 }
    );
    assert_eq!(
        reason(vec![YELLOW, BACKGROUND, YELLOW]),
        PreprocessErrorReason::ColorRepeated { index: 2 }
    );
    let above = ColorAreaError::ToleranceOutOfRange { tolerance: 33 };
    assert_eq!(NearColors::new(vec![YELLOW], 33), Err(above.clone()));
    let scene = painted(&[]);
    assert_eq!(main_colors(&scene, rect(0, 0, 4, 4), 33), Err(above));
}

#[test]
fn one_constant_on_both_areas_leaves_their_difference_and_a_cut_at_255_shrinks_it() {
    let (region, against) = (rect(2, 2, 4, 4), rect(10, 2, 4, 4));
    let compared = |shift: u8| {
        let colored = |color: [u8; 3]| color.map(|value| value.saturating_add(shift));
        let scene = painted(&[
            (region, colored([200, 180, 100])),
            (against, colored([120, 110, 90])),
        ]);
        let comparison = compare(&scene, region, against).expect("compared");
        (comparison.luma_delta(), comparison.rgb_delta())
    };
    assert_eq!(compared(0), (68, [80, 70, 10]));
    assert_eq!(compared(39), (68, [80, 70, 10]));
    // 200 + 90 and 180 + 90 are cut off at 255.
    assert_eq!(compared(90), (50, [45, 55, 10]));
}

#[test]
fn a_median_does_not_move_while_less_than_half_of_an_area_is_covered() {
    let area = rect(0, 0, 10, 2);
    let covered = |pixels: usize| runs(&[([255; 3], pixels), (YELLOW, 20 - pixels)]);
    assert_eq!(median(&covered(0), area), Ok(YELLOW));
    assert_eq!(median(&covered(9), area), Ok(YELLOW));
    assert_eq!(median(&covered(11), area), Ok([255; 3]));
    let mean = covered(9).compare_color(area, YELLOW).expect("a mean").mean;
    assert_ne!(mean, YELLOW, "the mean moves");
}

#[test]
fn what_an_areas_size_holds_a_pixel_off_is_what_a_frame_measures() {
    for (width, height, share_milli) in [
        (3, 12, 611),
        (12, 12, 840),
        (24, 24, 918),
        (40, 20, 926),
        (60, 40, 958),
        (1, 40, 0),
        (0, 3, 0),
    ] {
        assert_eq!(
            one_pixel_share_milli(width, height),
            share_milli,
            "{width}x{height}"
        );
    }
    assert!(!share_holds_a_pixel(3, 12, 700));
    assert!(!share_holds_a_pixel(6, 6, 700));
    assert!(share_holds_a_pixel(7, 7, 700));
    assert!(!median_holds_a_pixel(3, 3));
    assert!(!median_holds_a_pixel(2, 100));
    assert!(median_holds_a_pixel(3, 12));
    assert!(median_holds_a_pixel(4, 4));

    // A block that fills its area, measured a pixel off each way.
    let area = rect(5, 4, 3, 12);
    let scene = painted(&[(area, YELLOW)]);
    let yellow = near(&[YELLOW], 16);
    let share = |area| {
        yellow
            .share(&scene, area)
            .expect("an area of the frame")
            .share_milli()
    };
    assert_eq!(share(area), 1000);
    let moved = moved_a_pixel(&scene, [area]);
    assert_eq!(moved.len(), 8);
    assert_eq!(moved.iter().map(|[area]| share(*area)).min(), Some(611));
}

#[test]
fn areas_moved_out_of_the_frame_are_left_out_together() {
    let scene = painted(&[]);
    let inside = rect(8, 8, 2, 2);
    assert_eq!(moved_a_pixel(&scene, [rect(0, 8, 2, 2)]).len(), 5);
    assert_eq!(moved_a_pixel(&scene, [rect(18, 18, 2, 2)]).len(), 3);
    assert_eq!(moved_a_pixel(&scene, [rect(0, 0, 20, 20)]).len(), 0);
    // Both areas move alike: a way one of them cannot take is taken by neither.
    let moved = moved_a_pixel(&scene, [inside, rect(0, 8, 2, 2)]);
    assert_eq!(moved.len(), 5);
    for [first, second] in moved {
        assert_eq!((first.x - 8, first.y - 8), (second.x, second.y - 8));
    }
}

#[test]
fn an_area_outside_the_frame_is_refused_never_clipped() {
    let scene = painted(&[]);
    let inside = rect(0, 0, 2, 2);
    for area in [
        rect(18, 0, 3, 1),
        rect(0, 19, 1, 2),
        rect(-1, 0, 2, 2),
        rect(4, 4, 0, 2),
        rect(20, 20, 1, 1),
    ] {
        let refused = |error: Option<ColorAreaError>| match error {
            Some(ColorAreaError::Area { area: named, .. }) => assert_eq!(named, area),
            other => panic!("{area:?}: {other:?}"),
        };
        refused(near(&[YELLOW], 16).share(&scene, area).err());
        refused(median(&scene, area).err());
        refused(compare(&scene, area, rect(8, 8, 2, 2)).err());
        refused(compare(&scene, rect(8, 8, 2, 2), area).err());
        refused(main_colors(&scene, area, 16).err());
    }
    // Two areas that share a pixel are not compared; two side by side are.
    let across = rect(1, 1, 4, 4);
    assert_eq!(
        compare(&scene, inside, across),
        Err(ColorAreaError::AreasOverlap {
            region: inside,
            against: across
        })
    );
    assert!(compare(&scene, inside, rect(2, 0, 2, 2)).is_ok());
}

#[test]
fn the_main_colors_are_those_of_the_pixels_in_any_order() {
    // Yellow drifts by 2 levels, 50 pixels in all; the fourth color is not among the three.
    let (dark, red, green) = ([40; 3], [200, 0, 0], [0, 200, 0]);
    let one = runs(&[
        (YELLOW, 30),
        ([252, 212, 62], 10),
        ([248, 208, 58], 10),
        (dark, 30),
        (red, 15),
        (green, 5),
    ]);
    let other = runs(&[
        (green, 5),
        ([248, 208, 58], 10),
        (red, 7),
        (dark, 30),
        (YELLOW, 30),
        (red, 8),
        ([252, 212, 62], 10),
    ]);
    let area = rect(0, 0, 10, 10);
    let expected = vec![
        shown(YELLOW, 50, 500),
        shown(dark, 30, 300),
        shown(red, 15, 150),
    ];
    for scene in [&one, &one, &other] {
        assert_eq!(main_colors(scene, area, 16), Ok(expected.clone()));
    }
    // Without a tolerance each exact color stands alone; of two as many the lower comes first.
    assert_eq!(
        main_colors(&one, area, 0),
        Ok(vec![
            shown(dark, 30, 300),
            shown(YELLOW, 30, 300),
            shown(red, 15, 150)
        ])
    );
}

#[test]
fn a_color_that_lies_across_two_cubes_is_one_main_color() {
    // With a tolerance of 16 the cubes are 17 levels a side: 236 is in one, 239 in the next.
    let scene = runs(&[([236; 3], 20), ([100; 3], 30), ([239; 3], 20)]);
    assert_eq!(
        main_colors(&scene, rect(0, 0, 10, 7), 16),
        Ok(vec![shown([236; 3], 40, 571), shown([100; 3], 30, 428)])
    );
}

#[test]
fn a_declared_share_is_refused_when_one_pixel_loses_it_and_passes_from_its_least_on() {
    let rule =
        |tolerance, min_milli, size| ShareRule::new(vec![YELLOW], tolerance, min_milli, size);
    // The colors and the tolerance are refused as [`NearColors`] refuses them.
    assert_eq!(
        rule(33, 700, (40, 20)),
        Err(ShareRuleError::Near(ColorAreaError::ToleranceOutOfRange {
            tolerance: 33
        }))
    );
    assert!(matches!(
        ShareRule::new(Vec::new(), 16, 700, (40, 20)),
        Err(ShareRuleError::Near(ColorAreaError::Colors(_)))
    ));
    for min_milli in [0, 1000] {
        assert_eq!(
            rule(16, min_milli, (40, 20)),
            Err(ShareRuleError::MinMilliOutOfRange { min_milli })
        );
    }
    // Too small an area for the share, or too high a share for the area.
    for (size, min_milli, limit_milli) in [
        ((3, 12), 700, 611),
        ((6, 6), 700, 694),
        ((40, 20), 927, 926),
    ] {
        assert_eq!(
            rule(16, min_milli, size),
            Err(ShareRuleError::LostByAPixel {
                min_milli,
                limit_milli
            }),
            "{size:?}"
        );
    }
    assert!(rule(16, 700, (7, 7)).is_ok());
    assert!(rule(16, 611, (3, 12)).is_ok());

    // 280 of 400 pixels are yellow: 700 passes, 701 does not; the median is the yellow.
    let square = frame(20, 20, |_, y| if y < 14 { YELLOW } else { [255; 3] });
    let whole = rect(0, 0, 20, 20);
    for (min_milli, passed) in [(700, true), (701, false)] {
        let measured = rule(16, min_milli, (20, 20))
            .expect("a share twenty by twenty holds")
            .measure(&square, whole)
            .expect("measured");
        assert_eq!(
            measured,
            MeasuredShare {
                share: AreaShare {
                    pixels: 400,
                    near_pixels: 280
                },
                median: YELLOW,
                passed
            }
        );
    }
}
