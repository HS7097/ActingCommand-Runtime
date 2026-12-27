// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #522 C1 (0.12.183; the coordinator's rulings of 12-20 on the first-run calibration,
// items 2, 3, 10, 11, 12 and 16; `contracts/display-adapter.md` section 14, "The sweep"): the
// kernel's sweep of a display's factor, on scores a function gives and on a frame drawn here. No
// device, no package and no clock: the sweep's deadline is a count of its questions, and the one
// search clock below is the comparison's own limit of 5 s, which no search here nears.
//
// - `c1_a_jittery_bell_stops_after_two_low_steps_in_a_row_not_one` (1): a bell 0.90 high at 1300
//   with a jitter of a hundredth; 1400 dips more than 0.05 below it and 1500 jumps back within
//   0.05, which starts the count again; 1600 and 1700 lie far below, two in a row: the first step
//   scores 1000 to 1700 and never 1800 to 2000. Without the jump, 1400 and 1500 stop it at 1500.
// - `c1_three_steps_land_in_a_narrow_band_broken_by_one_step` (2): over a frame's range of 1300 to
//   1650, a bell at 1462 whose candidates qualify at 1460, 1461, 1463 and 1464 alone: 0.1 from
//   1300, 0.01 around 1500 (stopped two steps past 1550), 0.001 around 1460 score 39 candidates,
//   all in the range, and place 1463, where the marks are where the map puts them; the best score
//   is 1462's.
// - `c1_the_wide_range_is_swept_only_when_the_frame_range_has_no_qualified_peak` (3): with that
//   band nothing outside the frame's range is scored; with a peak at 2600 and nothing qualified in
//   the frame's range, the rest of 1000 to 8000 is swept by 0.1 (1000 to 1200, 1700 up), stopped
//   two steps past 2600, 2601 placed, and no factor scored twice.
// - `c1_the_factor_nearest_its_place_is_placed_not_the_peak` (4): scores peak at 2214, the marks
//   lie where the map puts them at 2228, more than a step of 0.01 away: the finest step follows
//   the place past its window's end and places 2228 (1); 2228 does not qualify, 2227 and 2229 lie
//   a pixel off and the higher score, 2227, is placed (2); three pixels off at best, the nearest is
//   misplaced (3); a plan that does not follow the place (the probe's) never scores 2228 and its
//   nearest qualifying candidate, 2218, ten pixels off, is misplaced (4).
// - `c1_once_its_time_is_up_the_sweep_stops_and_places_nothing` (5): the time up at the third
//   question leaves 1300, 1400 and 1500, not complete, placed nothing, the best 1500; up at the
//   first, 1300 alone.
// - `c1_a_scale_frame_that_cannot_hold_a_template_scores_0` (6): through the real frame gate and
//   comparison, by 6000 the 47x19 scale frame cannot hold a 24x24 template: the candidate scores 0,
//   does not qualify and is no error; judged by it, drawn nowhere, the sweep goes on over a wide
//   range of 4000 to 8000, every candidate from 4800 up scoring 0, and places nothing.
// - `c1_a_drawn_frame_gives_back_its_factor_through_the_gate_and_the_comparison` (7): a 128x72
//   base; a 280x112 frame showing the 160x64 scale frame of 1750 (7/4), each 4x4 block a 7x7 one,
//   with two generated 12x12 marks moved by their zones (rooms 32 across and -8 down), one at the
//   start, one declaring bottom_right at the end. The calibration's plan (1555 to 2188, three
//   steps) places 1750 within a thousandth, its marks where the map puts them, and its best score
//   is 1750's too: the eleven factors 1745 to 1755 give the same scale frame and score alike.

use crate::{
    CALIBRATION_STEPS_MILLI, CALIBRATION_TOLERANCE_PX, CalibrationFrame, CalibrationMark,
    CalibrationMatching, CalibrationPlacement, CalibrationPlan, CalibrationPoint, CalibrationSweep,
    sweep_calibration,
};
use actingcommand_contract::{DisplayAnchor, StandardPackDisplayLayout, TemplateAllowance};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_recognition::{MatchMetric, Scene, SearchClock};
use serde_json::json;
use std::convert::Infallible;

/// A candidate of `factor` scoring `score`.
fn point(factor: u32, score: f64, qualified: bool, misplaced_px: Option<u32>) -> CalibrationPoint {
    CalibrationPoint {
        factor_milli: factor,
        score: score as f32,
        qualified,
        misplaced_px,
        misplaced_mark: misplaced_px.map(|_| 0),
    }
}

/// The sweep of `plan` on the candidates `scores` gives, its time up at the question after the
/// first `questions`: what it did, and the factors it scored, in order.
fn swept(
    plan: &CalibrationPlan,
    scores: impl Fn(u32) -> CalibrationPoint,
    questions: u32,
) -> (CalibrationSweep, Vec<u32>) {
    let mut asked = Vec::new();
    let mut posed = 0_u32;
    let sweep = sweep_calibration(
        plan,
        |factor| -> Result<CalibrationPoint, Infallible> {
            asked.push(factor);
            Ok(scores(factor))
        },
        || {
            posed += 1;
            Ok(posed > questions)
        },
    )
    .unwrap_or_else(|never| match never {});
    (sweep, asked)
}

/// A bell 0.97 high at `peak`, falling by the square of the distance over `width`.
fn bell(factor: u32, peak: f64, width: f64) -> f64 {
    let off = (f64::from(factor) - peak) / width;
    0.97 - off * off
}

/// The three steps over `range`, falling back on 1000 to 8000, following the place: a
/// calibration's plan.
fn calibration_plan(range: (u32, u32)) -> CalibrationPlan {
    CalibrationPlan::new(range, Some((1000, 8000)), CALIBRATION_STEPS_MILLI.to_vec())
        .expect("a plan")
        .follow_place()
}

/// The factor `placement` places, or a panic naming what it says.
fn placed(placement: CalibrationPlacement) -> CalibrationPoint {
    match placement {
        CalibrationPlacement::Placed(point) => point,
        other => panic!("nothing placed: {other:?}"),
    }
}

/// A bell 0.90 high at 1300 over the factor, with a jitter of a hundredth either way and the jumps
/// `jumps` names (factor, by how much).
fn jittery_bell(factor: u32, jumps: &[(u32, f64)]) -> f64 {
    let off = (f64::from(factor) - 1300.0) / 1000.0;
    let jitter = f64::from((factor / 10) % 3) * 0.01 - 0.01;
    let jump = jumps
        .iter()
        .find(|(at, _)| *at == factor)
        .map_or(0.0, |(_, by)| *by);
    0.9 - 3.0 * off * off + jitter + jump
}

#[test]
fn c1_a_jittery_bell_stops_after_two_low_steps_in_a_row_not_one() {
    let plan =
        CalibrationPlan::new((1000, 2000), None, CALIBRATION_STEPS_MILLI.to_vec()).expect("a plan");
    // 0.90 at 1300; 1400 at 0.82, more than 0.05 below; 1500 back at 0.87, within 0.05; 1600 at
    // 0.63 and 1700 at 0.43, two in a row.
    let jumps = [(1400, -0.06), (1500, 0.10)];
    let (sweep, asked) = swept(
        &plan,
        |factor| point(factor, jittery_bell(factor, &jumps), false, None),
        u32::MAX,
    );
    assert!(sweep.stopped_early && sweep.complete, "{sweep:?}");
    assert_eq!(asked[..8], [1000, 1100, 1200, 1300, 1400, 1500, 1600, 1700]);
    for never in [1800, 1900, 2000] {
        assert!(!asked.contains(&never), "{never}: {asked:?}");
    }
    // The finer steps around 1300, each factor once.
    assert!(
        asked[8..]
            .iter()
            .all(|factor| (1200..=1400).contains(factor)),
        "{asked:?}"
    );
    assert_eq!(asked.len(), sweep.curve.len(), "{asked:?}");

    // Without the jump back 1500 lies at 0.77: 1400 and 1500 in a row stop the first step there.
    let (sweep, asked) = swept(
        &plan,
        |factor| point(factor, jittery_bell(factor, &[(1400, -0.06)]), false, None),
        u32::MAX,
    );
    assert!(sweep.stopped_early, "{sweep:?}");
    assert_eq!(asked[..6], [1000, 1100, 1200, 1300, 1400, 1500]);
    for never in [1600, 1700, 1800, 1900, 2000] {
        assert!(!asked.contains(&never), "{never}: {asked:?}");
    }
}

/// The frame's range of the tests on a narrow band.
const FRAME_RANGE: (u32, u32) = (1300, 1650);

/// A candidate of a bell 0.97 high at 1462 that qualifies at 1460, 1461, 1463 and 1464 alone (a
/// band 5 thousandths wide, broken at the peak), its marks where the map puts them at 1463, a
/// pixel further off for each thousandth away.
fn banded(factor: u32) -> CalibrationPoint {
    point(
        factor,
        bell(factor, 1462.0, 400.0),
        [1460, 1461, 1463, 1464].contains(&factor),
        Some(factor.abs_diff(1463)),
    )
}

#[test]
fn c1_three_steps_land_in_a_narrow_band_broken_by_one_step() {
    let plan = calibration_plan(FRAME_RANGE);
    let (sweep, asked) = swept(&plan, banded, u32::MAX);
    assert!(sweep.complete && !sweep.widened, "{sweep:?}");
    // 5 by 0.1 (1300 to 1650); 16 more by 0.01 from 1400, stopped at 1570, the second step in a
    // row more than 0.05 below 1460's; 18 more by 0.001 from 1450 to 1470.
    assert_eq!(asked.len(), 39, "{asked:?}");
    assert!(
        asked
            .iter()
            .all(|factor| (FRAME_RANGE.0..=FRAME_RANGE.1).contains(factor)),
        "{asked:?}"
    );
    for factor in [1300, 1400, 1500, 1600, 1650, 1410, 1570, 1450, 1462, 1470] {
        assert!(asked.contains(&factor), "{factor}: {asked:?}");
    }
    assert!(!asked.contains(&1580), "{asked:?}");
    let placement = placed(sweep.placement(CALIBRATION_TOLERANCE_PX));
    assert_eq!(placement.factor_milli, 1463, "{sweep:?}");
    assert_eq!(placement.misplaced_px, Some(0));
    assert_eq!(sweep.best().map(|best| best.factor_milli), Some(1462));
}

#[test]
fn c1_the_wide_range_is_swept_only_when_the_frame_range_has_no_qualified_peak() {
    let plan = calibration_plan(FRAME_RANGE);
    // A qualified peak in the frame's range: nothing outside it is scored.
    let (sweep, asked) = swept(&plan, banded, u32::MAX);
    assert!(!sweep.widened, "{sweep:?}");
    assert!(
        asked
            .iter()
            .all(|factor| (FRAME_RANGE.0..=FRAME_RANGE.1).contains(factor)),
        "{asked:?}"
    );
    assert_eq!(
        placed(sweep.placement(CALIBRATION_TOLERANCE_PX)).factor_milli,
        1463
    );

    // A peak at 2600, nothing qualified in the frame's range.
    let gauss = |factor: u32| {
        let off = (f64::from(factor) - 2600.0) / 400.0;
        0.97 * (-off * off).exp()
    };
    let (sweep, asked) = swept(
        &plan,
        |factor| {
            point(
                factor,
                gauss(factor),
                (2595..=2605).contains(&factor),
                Some(factor.abs_diff(2601)),
            )
        },
        u32::MAX,
    );
    assert!(
        sweep.widened && sweep.complete && sweep.stopped_early,
        "{sweep:?}"
    );
    for factor in [1000, 1100, 1200, 1700, 2500, 2600, 2700, 2800, 2590, 2610] {
        assert!(asked.contains(&factor), "{factor}: {asked:?}");
    }
    // 2700 more than 0.05 below 2600, 2800 too: no 0.1 step past it.
    for factor in [2900, 3000, 5000, 8000] {
        assert!(!asked.contains(&factor), "{factor}: {asked:?}");
    }
    let mut once = asked.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), asked.len(), "{asked:?}");
    let placement = placed(sweep.placement(CALIBRATION_TOLERANCE_PX));
    assert_eq!(placement.factor_milli, 2601, "{sweep:?}");
    assert!(
        sweep
            .finest
            .iter()
            .all(|point| point.factor_milli > FRAME_RANGE.1)
    );
}

#[test]
fn c1_the_factor_nearest_its_place_is_placed_not_the_peak() {
    let plan =
        CalibrationPlan::new((2000, 2400), None, CALIBRATION_STEPS_MILLI.to_vec()).expect("a plan");
    let scores = |factor: u32| bell(factor, 2214.0, 300.0);
    let peak = |factor: u32| (2212..=2218).contains(&factor);

    // (1) The marks lie where the map puts them at 2228: the finest step, around 2210, follows the
    // place past 2220 and places 2228; the best score is 2214's.
    let (sweep, asked) = swept(
        &plan.clone().follow_place(),
        |factor| {
            point(
                factor,
                scores(factor),
                peak(factor) || factor == 2228,
                Some(factor.abs_diff(2228)),
            )
        },
        u32::MAX,
    );
    // Past 2220, the window's end nearest the place, as far as another 0.01: 2221 to 2230.
    assert!(
        asked.contains(&2221) && asked.contains(&2228) && !asked.contains(&2231),
        "{asked:?}"
    );
    let placement = placed(sweep.placement(CALIBRATION_TOLERANCE_PX));
    assert_eq!(placement.factor_milli, 2228, "{sweep:?}");
    assert_eq!(placement.misplaced_px, Some(0));
    assert_eq!(sweep.best().map(|best| best.factor_milli), Some(2214));

    // (2) 2228 does not qualify; 2227 and 2229 lie a pixel off and 2227 scores higher.
    let (sweep, _) = swept(
        &plan.clone().follow_place(),
        |factor| {
            point(
                factor,
                scores(factor),
                peak(factor) || factor == 2227 || factor == 2229,
                Some(factor.abs_diff(2228)),
            )
        },
        u32::MAX,
    );
    let placement = placed(sweep.placement(CALIBRATION_TOLERANCE_PX));
    assert_eq!(placement.factor_milli, 2227, "{sweep:?}");
    assert_eq!(placement.misplaced_px, Some(1));

    // (3) Three pixels off at best: the nearest is misplaced.
    let (sweep, _) = swept(
        &plan.clone().follow_place(),
        |factor| {
            point(
                factor,
                scores(factor),
                peak(factor) || factor == 2228,
                Some(factor.abs_diff(2228) + 3),
            )
        },
        u32::MAX,
    );
    match sweep.placement(CALIBRATION_TOLERANCE_PX) {
        CalibrationPlacement::Misplaced(nearest) => {
            assert_eq!(
                (nearest.factor_milli, nearest.misplaced_px),
                (2228, Some(3))
            );
        }
        other => panic!("misplaced: {other:?}"),
    }

    // (4) The probe's plan does not follow the place: 2228 is never scored, and the nearest
    // qualifying candidate, 2218, lies ten pixels off.
    let (sweep, asked) = swept(
        &plan,
        |factor| {
            point(
                factor,
                scores(factor),
                peak(factor) || factor == 2228,
                Some(factor.abs_diff(2228)),
            )
        },
        u32::MAX,
    );
    assert!(!asked.contains(&2228), "{asked:?}");
    match sweep.placement(CALIBRATION_TOLERANCE_PX) {
        CalibrationPlacement::Misplaced(nearest) => {
            assert_eq!(
                (nearest.factor_milli, nearest.misplaced_px),
                (2218, Some(10))
            );
        }
        other => panic!("misplaced: {other:?}"),
    }
}

#[test]
fn c1_once_its_time_is_up_the_sweep_stops_and_places_nothing() {
    let plan = calibration_plan(FRAME_RANGE);
    // Asked before the second, the third and the fourth candidate: up at the third question.
    let (sweep, asked) = swept(&plan, banded, 2);
    assert!(!sweep.complete && !sweep.widened, "{sweep:?}");
    assert_eq!(asked, [1300, 1400, 1500]);
    assert_eq!(
        sweep.placement(CALIBRATION_TOLERANCE_PX),
        CalibrationPlacement::Unfinished
    );
    assert_eq!(sweep.best().map(|best| best.factor_milli), Some(1500));

    // Up at the first question: the first candidate is scored all the same, and nothing more.
    let (sweep, asked) = swept(&plan, banded, 0);
    assert!(!sweep.complete, "{sweep:?}");
    assert_eq!(asked, [1300]);
    assert_eq!(
        sweep.placement(CALIBRATION_TOLERANCE_PX),
        CalibrationPlacement::Unfinished
    );
}

/// The drawn frame's base, the scale frame of 1750 it shows and its own size: each 4x4 block of the
/// scale frame a 7x7 block of the frame, which the gate's one area average gives back exactly.
const BASE: (u32, u32) = (128, 72);
const SCALE_FRAME: (u32, u32) = (160, 64);
const FRAME: (u32, u32) = (280, 112);
/// The gray of every pixel no mark covers.
const BACKGROUND: u8 = 128;
/// A drawn mark's side: 3x3 cells of 4x4 pixels.
const SIDE: u32 = 12;
/// Every mark's threshold.
const THRESHOLD: f32 = 0.95;

/// A generated mark: its cells (`#` white, `.` black), its base place and where the scale frame of
/// 1750 shows it.
struct Drawn {
    cells: [&'static str; 3],
    base: (u32, u32),
    shown: (u32, u32),
}

/// At the start both ways: shown at its base place.
const AT_START: Drawn = Drawn {
    cells: ["#.#", ".##", "#.."],
    base: (8, 8),
    shown: (8, 8),
};
/// At the end both ways (it declares bottom_right): moved by the rooms, 32 across and -8 down.
const AT_END: Drawn = Drawn {
    cells: ["##.", "..#", ".#."],
    base: (108, 52),
    shown: (140, 44),
};

impl Drawn {
    /// The gray of its picture at (x, y).
    fn gray(&self, x: u32, y: u32) -> u8 {
        let row = self.cells[(y / 4) as usize].as_bytes();
        if row[(x / 4) as usize] == b'#' {
            255
        } else {
            0
        }
    }

    /// The gray it shows at (x, y) of the scale frame, when it covers it.
    fn shows(&self, x: u32, y: u32) -> Option<u8> {
        let (left, top) = self.shown;
        ((left..left + SIDE).contains(&x) && (top..top + SIDE).contains(&y))
            .then(|| self.gray(x - left, y - top))
    }
}

/// The gray of a picture's pixels as an RGB PNG.
fn png(width: u32, height: u32, gray: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let gray = &gray;
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| gray(x, y)))
        .flat_map(|value| [value; 3])
        .collect::<Vec<_>>();
    Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a picture")
    .encode_png_fast()
    .expect("its PNG")
}

/// The frame: the scale frame of 1750, the two marks on the background, at 7/4 its size by nearest
/// neighbour.
fn drawn_frame() -> Scene {
    let scale_frame = |x: u32, y: u32| {
        AT_START
            .shows(x, y)
            .or_else(|| AT_END.shows(x, y))
            .unwrap_or(BACKGROUND)
    };
    let pixels = (0..FRAME.1)
        .flat_map(|y| {
            (0..FRAME.0)
                .map(move |x| scale_frame(x * SCALE_FRAME.0 / FRAME.0, y * SCALE_FRAME.1 / FRAME.1))
        })
        .flat_map(|value| [value; 3])
        .collect::<Vec<_>>();
    Scene::from_rgb8(FRAME.0, FRAME.1, &pixels).expect("the frame")
}

/// A mark of `side` with its base place, searched as declared, at the threshold.
fn mark<'a>(
    id: &'a str,
    template_png: &'a [u8],
    side: u32,
    base: (u32, u32),
    anchor: Option<DisplayAnchor>,
) -> CalibrationMark<'a> {
    CalibrationMark {
        id,
        template_png,
        template: (side, side),
        mask: None,
        factors_milli: vec![1000],
        threshold: THRESHOLD,
        base_place: (Some(i64::from(base.0)), Some(i64::from(base.1))),
        anchor,
    }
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

/// The calibration's plan of the drawn frame: 1555 to 2188, falling back on 1000 to 8000.
fn drawn_plan() -> CalibrationPlan {
    let plan = CalibrationPlan::calibration(FRAME, BASE, (1000, 8000)).expect("a plan");
    assert_eq!(plan.range(), (1555, 2188));
    assert!(plan.follows_place());
    plan
}

#[test]
fn c1_a_scale_frame_that_cannot_hold_a_template_scores_0() {
    let (scene, layout, clock) = (drawn_frame(), rule(), SearchClock::system());
    let start_png = png(SIDE, SIDE, |x, y| AT_START.gray(x, y));
    // A 24x24 texture drawn nowhere.
    let wide_png = png(24, 24, |x, y| {
        u8::try_from(40 + (x * 53 + y * 97 + (x * y % 7) * 29) % 176).unwrap_or(0)
    });
    let marks = [
        mark("start", &start_png, SIDE, AT_START.base, None),
        mark("wide", &wide_png, 24, (40, 30), None),
    ];
    let frame = CalibrationFrame {
        base: BASE,
        scene: &scene,
        layout: &layout,
        safe_insets: None,
        matching: CalibrationMatching {
            marks: &marks,
            metric: MatchMetric::CorrelationCoefficientNormalized,
            allowance: TemplateAllowance::NONE,
            clock: &clock,
        },
    };
    // By 6000 the scale frame is 47x19: a 0, not qualified, and no error.
    let point = frame.score(6000).expect("scored");
    assert_eq!(point.score.to_bits(), 0.0_f32.to_bits(), "{point:?}");
    assert!(
        !point.qualified && point.misplaced_px.is_none(),
        "{point:?}"
    );

    // The sweep goes on through such candidates: nothing qualifies in the frame's range, the wide
    // range (here 4000 to 8000, to keep the test short) is swept to 8000, and from 4800 up (a scale
    // frame 23 high or lower) every candidate is 0.
    let range = drawn_plan().range();
    let plan = CalibrationPlan::new(range, Some((4000, 8000)), CALIBRATION_STEPS_MILLI.to_vec())
        .expect("a plan")
        .follow_place();
    let sweep = sweep_calibration(&plan, |factor| frame.score(factor), || Ok(false))
        .expect("the sweep goes on");
    assert!(sweep.widened && sweep.complete, "{sweep:?}");
    assert_eq!(
        sweep.placement(CALIBRATION_TOLERANCE_PX),
        CalibrationPlacement::Unmatched
    );
    let unheld = sweep
        .curve
        .iter()
        .filter(|point| point.factor_milli >= 4800)
        .collect::<Vec<_>>();
    assert!(
        unheld.iter().any(|point| point.factor_milli == 8000),
        "{sweep:?}"
    );
    assert!(
        unheld
            .iter()
            .all(|point| point.score.to_bits() == 0.0_f32.to_bits() && !point.qualified),
        "{unheld:?}"
    );
}

#[test]
fn c1_a_drawn_frame_gives_back_its_factor_through_the_gate_and_the_comparison() {
    let (scene, layout, clock) = (drawn_frame(), rule(), SearchClock::system());
    let start_png = png(SIDE, SIDE, |x, y| AT_START.gray(x, y));
    let end_png = png(SIDE, SIDE, |x, y| AT_END.gray(x, y));
    let marks = [
        mark("start", &start_png, SIDE, AT_START.base, None),
        mark(
            "end",
            &end_png,
            SIDE,
            AT_END.base,
            Some(DisplayAnchor::BottomRight),
        ),
    ];
    let frame = CalibrationFrame {
        base: BASE,
        scene: &scene,
        layout: &layout,
        safe_insets: None,
        matching: CalibrationMatching {
            marks: &marks,
            metric: MatchMetric::CorrelationCoefficientNormalized,
            allowance: TemplateAllowance::NONE,
            clock: &clock,
        },
    };
    let sweep = sweep_calibration(&drawn_plan(), |factor| frame.score(factor), || Ok(false))
        .expect("the sweep");
    assert!(sweep.complete && !sweep.widened, "{sweep:?}");
    let placement = placed(sweep.placement(CALIBRATION_TOLERANCE_PX));
    assert!(
        placement.factor_milli.abs_diff(1750) <= 1,
        "{placement:?}: {sweep:?}"
    );
    assert!(
        placement.qualified && placement.score > 0.999,
        "{placement:?}"
    );
    assert_eq!(placement.misplaced_px, Some(0), "{placement:?}");
    let best = sweep.best().expect("a best");
    assert!(best.factor_milli.abs_diff(1750) <= 1, "{best:?}");
    // The eleven factors of the 160x64 scale frame score alike.
    for factor in 1745..=1755 {
        let alike = sweep
            .curve
            .iter()
            .find(|point| point.factor_milli == factor)
            .unwrap_or_else(|| panic!("{factor} scored: {sweep:?}"));
        assert_eq!(
            alike.score.to_bits(),
            placement.score.to_bits(),
            "{alike:?}"
        );
    }
}
