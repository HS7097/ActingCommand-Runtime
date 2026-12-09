// SPDX-License-Identifier: AGPL-3.0-only

// OCR-BAND (contracts/selection-graph.md, "The lines of a name box", "A band of one line";
// contracts/component-interfaces.md, the `package` row 42): the plan of one served block under
// `lines` that declare `band_height`. A block that is not below the floor, under the cut factor
// (one line) and taller than the band is read by its middle `band_height` rows alone, its full
// width, from row `floor((height - band_height) / 2)` of the block: a cut of one strip, the band,
// one recognition. Every other block is planned as without the member: below the floor not read,
// no taller than the band read whole, cut as before with its strips not narrowed, of more lines
// than `max` (or of 1.25 lines or more under `max` 1) read whole and not narrowed. The request
// holds the member to 8..=line_height.
//
// Pure: the frame is flat gray, so no row holds more ink than another and a cut goes to its equal
// position; no engine, no clock. Every expected rectangle is written out from those rules and the
// numbers below.

use crate::{
    OcrBlockMode, OcrInferenceRequestView, OcrLineMerge, OcrNameLinePlan, OcrNameLines,
    VisionFfiErrorCode, VisionFrame, VisionPixelFormat, VisionRect, ocr_name_line_plan,
};

const WIDTH: u32 = 200;
const HEIGHT: u32 = 120;

/// Lines of 23 px, a block of one line as the detector boxes it, with a band of 17 px.
const BANDED: OcrNameLines = OcrNameLines {
    max: 2,
    line_height: 23,
    band_height: Some(17),
};

fn rect(x: i32, y: i32, width: i32, height: i32) -> VisionRect {
    VisionRect {
        x,
        y,
        width,
        height,
    }
}

/// A flat gray frame of `WIDTH` x `HEIGHT`.
fn flat() -> VisionFrame {
    VisionFrame::new(
        WIDTH,
        HEIGHT,
        VisionPixelFormat::Rgb8,
        vec![200; (WIDTH * HEIGHT * 3) as usize],
    )
    .expect("a flat frame")
}

/// The plan of a block of `height` px at (20, `top`), 120 px wide, on the flat frame.
fn plan(top: i32, height: i32, lines: OcrNameLines) -> OcrNameLinePlan {
    let frame = flat();
    ocr_name_line_plan(&frame.view(), rect(20, top, 120, height), lines)
}

fn without_band(lines: OcrNameLines) -> OcrNameLines {
    OcrNameLines {
        band_height: None,
        ..lines
    }
}

// A block of one line taller than the band is read by its middle 17 rows: the block of 23 px at
// row 17 (6 rows to spare, even) from its row 3, frame rows 20..37; the block of 22 px at row 40 (5
// to spare, odd) from its row 2, frame rows 42..59; the block of 18 px at row 70 (1 to spare) from
// its first row. Each is one recognition; without the member each is read whole.
#[test]
fn band_t1_a_block_of_one_line_is_narrowed_to_its_middle_band() {
    for (top, height, band) in [
        (17, 23, rect(20, 20, 120, 17)),
        (40, 22, rect(20, 42, 120, 17)),
        (70, 18, rect(20, 70, 120, 17)),
    ] {
        let narrowed = plan(top, height, BANDED);
        assert_eq!(narrowed, OcrNameLinePlan::Cut(vec![band]), "{height} px");
        assert_eq!(narrowed.recognitions(), 1, "{height} px");
        assert_eq!(
            plan(top, height, without_band(BANDED)),
            OcrNameLinePlan::Whole,
            "{height} px without the member"
        );
    }
}

// A block no taller than the band, exactly the band (17 px) or lower and above the floor (12 px:
// 12 000 >= 23 x 500), is read whole.
#[test]
fn band_t2_a_block_no_taller_than_the_band_is_read_whole() {
    for height in [17, 12] {
        assert_eq!(
            plan(20, height, BANDED),
            OcrNameLinePlan::Whole,
            "{height} px"
        );
    }
}

// The floor is judged first and is the floor of before: a block of 11 px (11 000 < 23 x 500) is
// below it with the band and without, and one of 12 px is not.
#[test]
fn band_t3_a_block_below_the_floor_stays_below_it() {
    assert_eq!(plan(20, 11, BANDED), OcrNameLinePlan::BelowFloor);
    assert_eq!(
        plan(20, 11, without_band(BANDED)),
        OcrNameLinePlan::BelowFloor
    );
    assert_ne!(plan(20, 12, BANDED), OcrNameLinePlan::BelowFloor);
}

// Under `max` 1 a block at the cut factor, 29 px (29 000 >= 23 x 1250), is not cut and is read
// whole, not narrowed; a pixel lower, 28 px, is one line and is narrowed to rows 25..42 (11 rows to
// spare, from row 5).
#[test]
fn band_t4_a_block_at_the_cut_factor_under_max_one_is_read_whole_not_narrowed() {
    let one = OcrNameLines { max: 1, ..BANDED };
    assert_eq!(plan(20, 29, one), OcrNameLinePlan::Whole);
    assert_eq!(
        plan(20, 28, one),
        OcrNameLinePlan::Cut(vec![rect(20, 25, 120, 17)])
    );
}

// Under `max` 2 a block of 46 px, round(46 / 23) = 2 lines, is cut as before at its equal row 23
// into two strips of 23 px, each taller than the band and not narrowed: the plan with the member
// is the plan without it.
#[test]
fn band_t5_a_cut_block_keeps_its_strips_whole() {
    let strips = OcrNameLinePlan::Cut(vec![rect(20, 20, 120, 23), rect(20, 43, 120, 23)]);
    assert_eq!(plan(20, 46, BANDED), strips);
    assert_eq!(plan(20, 46, without_band(BANDED)), strips);
}

// A block of 69 px holds round(69 / 23) = 3 lines, more than `max` 2: it is read whole, as without
// lines, and not narrowed.
#[test]
fn band_t6_a_block_of_more_lines_than_max_is_read_whole_not_narrowed() {
    assert_eq!(plan(20, 69, BANDED), OcrNameLinePlan::Whole);
}

// Without the member every block is planned as before. Lines {max 2, line_height 20}, blocks of 1
// to 60 px at (20, 10), 120 px wide: lower than 10 px below the floor; 10 to 24 px read whole; 25 to
// 49 px cut in two at the equal row round(h / 2), half up, (h + 1) / 2, on the flat frame; 50 px
// and more, three lines or more, read whole. Under `max` 1 nothing is cut: lower than 10 px below
// the floor, every other block read whole. A block 0 px wide, under `max` 1 or 2: lower than 10 px
// below the floor (the floor is judged first), every other block read whole.
#[test]
fn band_t7_without_the_member_every_plan_is_the_plan_of_before() {
    let frame = flat();
    for (max, width) in [(2, 120), (1, 120), (2, 0), (1, 0)] {
        let lines = OcrNameLines {
            max,
            line_height: 20,
            band_height: None,
        };
        for height in 1..=60 {
            let expected = match (max, width, height) {
                (_, _, 1..=9) => OcrNameLinePlan::BelowFloor,
                (2, 120, 25..=49) => {
                    let cut = (height + 1) / 2;
                    OcrNameLinePlan::Cut(vec![
                        rect(20, 10, 120, cut),
                        rect(20, 10 + cut, 120, height - cut),
                    ])
                }
                _ => OcrNameLinePlan::Whole,
            };
            assert_eq!(
                ocr_name_line_plan(&frame.view(), rect(20, 10, width, height), lines),
                expected,
                "max {max}, {width} px wide, {height} px"
            );
        }
    }
}

// The request holds a declared band to 8..=line_height: 7 and 22 over lines of 21 are refused
// InvalidRequest, 8 and 21 are valid, and so are lines without the member; a request that names
// such lines is refused before it is read.
#[test]
fn band_t8_the_request_holds_the_band_to_its_bounds() {
    let lines = |band_height| OcrNameLines {
        max: 2,
        line_height: 21,
        band_height,
    };
    for band in [7, 22] {
        let error = lines(Some(band)).validate().expect_err("out of bounds");
        assert_eq!(error.code(), VisionFfiErrorCode::InvalidRequest, "{band}");
    }
    for band in [Some(8), Some(21), None] {
        lines(band).validate().expect("within bounds");
    }

    let frame = flat();
    let languages = vec!["en".to_owned()];
    let served = [rect(10, 10, 180, 100)];
    let validated = |band_height| {
        OcrInferenceRequestView {
            frame: frame.view(),
            region: rect(0, 0, WIDTH as i32, HEIGHT as i32),
            languages: &languages,
            timeout_ms: 1_000,
            blocks: OcrBlockMode::Detect {
                line_merge: OcrLineMerge::GapFactor(0),
            },
            served: &served,
            lines: Some(lines(band_height)),
        }
        .validate()
    };
    let error = validated(Some(7)).expect_err("a band of 7 px");
    assert_eq!(error.code(), VisionFfiErrorCode::InvalidRequest);
    validated(Some(17)).expect("a band within its bounds");
}
