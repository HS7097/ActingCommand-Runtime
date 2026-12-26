// SPDX-License-Identifier: AGPL-3.0-only

//! `color probe` (`contracts/actinglab-capabilities.md`, "Colors of an area"): what it answers of
//! saved frames.
//!
//! - `cp_a_thin_strip_is_answered_as_it_measures`: a strip of 3x12 that fills its rectangle: its share
//!   in its place and a pixel off, at the other tolerances and drawn in, its main color and median; a
//!   second call answers the same, and nothing is written.
//! - `cp_a_device_frame_is_measured_on_the_base_by_the_frame_gate`: a frame of 1334x750 on the base
//!   1280x720: the inside of a flat block keeps its color to the level; without the base the same
//!   rectangle lies elsewhere on it. A frame the gate does not take is refused.
//! - `cp_two_groups_are_told_apart_halfway_or_not_at_all`: each frame at its worst place, the
//!   threshold halfway with its margins, whether the rectangle's size holds it a pixel off; groups that
//!   overlap get no threshold.
//! - `cp_two_rectangles_are_compared_over_the_groups`: the same by the difference in luma and on each
//!   channel, which one constant on both rectangles leaves as it is.
//! - `cp_the_range_spans_the_frames_of_scene`: the least and the greatest over them.
//! - `cp_what_cannot_be_measured_is_refused_by_its_argument`: before a frame is read, and what only the
//!   frames tell after it.
//!
//! Synthetic frames in temporary files; no package, no Runtime, no clock.

use crate::{
    COLOR_PROBE_DEFAULT_TOLERANCE, ColorProbeRequest, ColorProbeResponse, ColorSpan, probe_colors,
};
use actingcommand_contract::LabError;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_recognition::Rect;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

type Colour = [u8; 3];

const BACKGROUND: Colour = [10, 20, 30];
const YELLOW: Colour = [250, 210, 60];
const LIT: Colour = [200, 180, 100];
const PANEL: Colour = [120, 110, 90];

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Saves a frame of `width` x `height`, each pixel by its place, as `name`.
fn saved(
    temp: &TempDir,
    name: &str,
    (width, height): (u32, u32),
    pixel: impl Fn(u32, u32) -> Colour,
) -> PathBuf {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| pixel(x, y))
        .collect();
    let png = Frame::from_pixels(
        width,
        height,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a fixture frame")
    .encode_png_fast()
    .expect("its PNG");
    let path = temp.path().join(name);
    fs::write(&path, png).expect("the saved frame");
    path
}

/// A 20x20 frame, yellow above the row `rows`.
fn yellow_above(temp: &TempDir, rows: u32) -> PathBuf {
    saved(temp, &format!("rows-{rows}.png"), (20, 20), |_, y| {
        if y < rows { YELLOW } else { BACKGROUND }
    })
}

/// A 20x20 frame of two halves, `left` and `right`.
fn halves(temp: &TempDir, name: &str, left: Colour, right: Colour) -> PathBuf {
    saved(
        temp,
        name,
        (20, 20),
        |x, _| if x < 10 { left } else { right },
    )
}

/// A request of no frame for `rect`, at the tolerance used without one.
fn request(rect: Rect) -> ColorProbeRequest {
    ColorProbeRequest {
        scene: Vec::new(),
        pos: Vec::new(),
        neg: Vec::new(),
        rect,
        against: None,
        colors: Vec::new(),
        tolerance: COLOR_PROBE_DEFAULT_TOLERANCE,
        base: None,
    }
}

fn probed(request: &ColorProbeRequest) -> ColorProbeResponse {
    probe_colors(request).unwrap_or_else(|error| panic!("{}: {}", error.code, error.message))
}

fn answered(response: &ColorProbeResponse) -> Value {
    serde_json::to_value(response).expect("the answer")
}

#[test]
fn cp_a_thin_strip_is_answered_as_it_measures() {
    let temp = TempDir::new().expect("a directory");
    let scene = saved(&temp, "strip.png", (20, 20), |x, y| {
        if (5..8).contains(&x) && (4..16).contains(&y) {
            YELLOW
        } else {
            BACKGROUND
        }
    });
    let request = ColorProbeRequest {
        scene: vec![scene],
        colors: vec![[255, 205, 70]],
        ..request(rect(5, 4, 3, 12))
    };
    let response = probed(&request);
    let answer = answered(&response);
    assert_eq!(
        answer,
        json!({
            "rect": {"x": 5, "y": 4, "width": 3, "height": 12},
            "colors": [[255, 205, 70]],
            "tolerance": 16,
            "one_pixel": {"share_limit_milli": 611},
            "scene": [{
                "frame": {"width": 20, "height": 20},
                "median": YELLOW,
                "mean": YELLOW,
                "main_colors": [{"color": YELLOW, "pixels": 36, "share_milli": 1000}],
                "share": {
                    "pixels": 36,
                    "near_pixels": 36,
                    "share_milli": 1000,
                    "moved": {"ways": 8, "share_milli": {"min": 611, "max": 1000}},
                    // The blue of the color asked is 10 away.
                    "by_tolerance": [
                        {"tolerance": 8, "share_milli": 0},
                        {"tolerance": 16, "share_milli": 1000},
                        {"tolerance": 24, "share_milli": 1000},
                        {"tolerance": 32, "share_milli": 1000}
                    ],
                    "inset": [
                        {"inset_px": 1, "share_milli": 1000},
                        {"inset_px": 2, "share_milli": null}
                    ]
                }
            }],
            "range": {
                "median": {"min": YELLOW, "max": YELLOW},
                "share_milli": {"min": 1000, "max": 1000},
                "moved_share_milli": {"min": 611, "max": 1000}
            }
        })
    );
    assert_eq!(probed(&request), response, "the same again");
    let names = fs::read_dir(temp.path())
        .expect("the directory")
        .map(|entry| entry.expect("an entry").file_name())
        .collect::<Vec<_>>();
    assert_eq!(names, ["strip.png"], "nothing is written");
}

#[test]
fn cp_a_device_frame_is_measured_on_the_base_by_the_frame_gate() {
    let temp = TempDir::new().expect("a directory");
    // (604, 96, 40, 20) of the base is (629.5, 100) to (671.2, 120.9) of the device.
    let device = saved(&temp, "device.png", (1334, 750), |x, y| {
        if (625..676).contains(&x) && (96..125).contains(&y) {
            YELLOW
        } else {
            BACKGROUND
        }
    });
    let own = ColorProbeRequest {
        scene: vec![device],
        colors: vec![YELLOW],
        tolerance: 0,
        ..request(rect(604, 96, 40, 20))
    };
    let on_base = ColorProbeRequest {
        base: Some((1280, 720)),
        ..own.clone()
    };
    let answer = answered(&probed(&on_base));
    assert_eq!(answer["base"], json!({"width": 1280, "height": 720}));
    let frame = &answer["scene"][0];
    assert_eq!(frame["frame"], json!({"width": 1334, "height": 750}));
    assert_eq!(frame["median"], json!(YELLOW));
    assert_eq!(frame["share"]["share_milli"], 1000);
    assert_eq!(
        frame["share"]["moved"],
        json!({"ways": 8, "share_milli": {"min": 1000, "max": 1000}})
    );
    // In the frame's own pixels 19 of the 40 columns are yellow.
    let answer = answered(&probed(&own));
    assert_eq!(answer.get("base"), None);
    assert_eq!(answer["scene"][0]["share"]["share_milli"], 475);

    let smaller = ColorProbeRequest {
        scene: vec![yellow_above(&temp, 4)],
        ..on_base
    };
    let refusal = probe_colors(&smaller).expect_err("a frame below the base");
    assert_eq!(
        refusal.code, "lab_scene_size_unsupported",
        "{}",
        refusal.message
    );
}

#[test]
fn cp_two_groups_are_told_apart_halfway_or_not_at_all() {
    let temp = TempDir::new().expect("a directory");
    // Of the rows 4 to 14 of the rectangle: all, 8 (7 a pixel down), none and 2 (3 a pixel up).
    let (all, most) = (yellow_above(&temp, 20), yellow_above(&temp, 12));
    let (none, few) = (yellow_above(&temp, 0), yellow_above(&temp, 6));
    let apart = ColorProbeRequest {
        pos: vec![all.clone(), most.clone()],
        neg: vec![none, few],
        colors: vec![YELLOW],
        ..request(rect(4, 4, 10, 10))
    };
    let answer = answered(&probed(&apart));
    let share = &answer["groups"]["share_milli"];
    assert_eq!(share["pos"], json!({"min": 700, "max": 1000}));
    assert_eq!(share["neg"], json!({"min": 0, "max": 300}));
    assert_eq!(share["separable"], true);
    assert_eq!(
        share["suggested"],
        json!({"min_milli": 500, "margin_pos": 200, "margin_neg": 200, "holds_a_pixel": true})
    );
    assert_eq!(answer["pos"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer["neg"][1]["share"]["share_milli"], 200);
    assert_eq!(
        (answer.get("scene"), answer.get("range")),
        (None, None),
        "no frame of scene"
    );
    assert_eq!(answer["groups"].get("luma_delta"), None);

    // The groups exchanged, and one frame in both, which is better a pixel up than a pixel down.
    let exchanged = ColorProbeRequest {
        pos: apart.neg.clone(),
        neg: apart.pos.clone(),
        ..apart.clone()
    };
    let same = ColorProbeRequest {
        pos: vec![most.clone()],
        neg: vec![most],
        ..apart.clone()
    };
    for overlapping in [exchanged, same] {
        let answer = answered(&probed(&overlapping));
        let share = &answer["groups"]["share_milli"];
        assert_eq!(share["separable"], false);
        assert_eq!(share["suggested"], Value::Null);
        let reading = share["reading"].as_str().expect("a sentence");
        assert!(reading.contains("overlap"), "{reading}");
    }

    // On a strip of 3x12, 8 of whose rows (9 a pixel up) the other group fills, the threshold is
    // halfway all the same, and said to be lost by a pixel.
    let strip = ColorProbeRequest {
        pos: vec![all],
        neg: vec![yellow_above(&temp, 12)],
        rect: rect(4, 4, 3, 12),
        ..apart
    };
    let answer = answered(&probed(&strip));
    assert_eq!(answer["one_pixel"]["share_limit_milli"], 611);
    assert_eq!(
        answer["groups"]["share_milli"]["suggested"],
        json!({"min_milli": 875, "margin_pos": 125, "margin_neg": 125, "holds_a_pixel": false})
    );
}

#[test]
fn cp_two_rectangles_are_compared_over_the_groups() {
    let temp = TempDir::new().expect("a directory");
    let shifted = |colour: Colour| colour.map(|value| value + 39);
    let lit = halves(&temp, "lit.png", LIT, PANEL);
    let lit_shifted = halves(&temp, "lit-shifted.png", shifted(LIT), shifted(PANEL));
    let unlit = halves(&temp, "unlit.png", PANEL, PANEL);
    let faint = halves(&temp, "faint.png", [150, 140, 95], PANEL);
    let dark = halves(&temp, "dark.png", PANEL, LIT);
    let apart = ColorProbeRequest {
        pos: vec![lit.clone(), lit_shifted],
        neg: vec![unlit.clone(), faint],
        against: Some(rect(12, 2, 6, 6)),
        ..request(rect(2, 2, 6, 6))
    };
    let answer = answered(&probed(&apart));
    assert_eq!(
        answer["one_pixel"],
        json!({"share_limit_milli": 694, "medians_hold": true})
    );
    assert_eq!(
        answer["against"],
        json!({"x": 12, "y": 2, "width": 6, "height": 6})
    );
    let same = json!({"min": 68, "max": 68});
    for frame in answer["pos"].as_array().expect("the frames") {
        assert_eq!(frame["compare"]["luma_delta"], 68);
        assert_eq!(frame["compare"]["rgb_delta"], json!([80, 70, 10]));
        assert_eq!(frame["compare"]["moved"]["ways"], 8);
        assert_eq!(frame["compare"]["moved"]["luma_delta"], same);
        assert_eq!(frame.get("share"), None, "no color given");
    }
    assert_eq!(
        answer["pos"][1]["compare"]["against_median"],
        json!(shifted(PANEL))
    );
    let luma = &answer["groups"]["luma_delta"];
    assert_eq!(luma["pos"], same);
    assert_eq!(luma["neg"], json!({"min": 0, "max": 28}));
    assert_eq!(
        luma["suggested"],
        json!({"min_delta": 48, "margin_pos": 20, "margin_neg": 20})
    );
    let rgb = &answer["groups"]["rgb_delta"];
    assert_eq!(rgb["neg"], json!({"min": [0, 0, 0], "max": [30, 30, 5]}));
    assert_eq!(rgb["separable"], true);
    // The nearest of neg is 50 away on its furthest channel.
    assert_eq!(
        rgb["suggested"],
        json!({"delta": [80, 70, 10], "tolerance": 25, "margin_pos": 25, "margin_neg": 25})
    );

    // Differences of pos 80 apart: told from neg by luma, and by no tolerance of 32 on each channel.
    let wide = ColorProbeRequest {
        pos: vec![lit, unlit],
        neg: vec![dark],
        ..apart
    };
    let answer = answered(&probed(&wide));
    assert_eq!(
        answer["groups"]["luma_delta"]["suggested"],
        json!({"min_delta": -34, "margin_pos": 34, "margin_neg": 34})
    );
    let rgb = &answer["groups"]["rgb_delta"];
    assert_eq!(rgb["separable"], false);
    assert_eq!(rgb["suggested"], Value::Null);
    let reading = rgb["reading"].as_str().expect("a sentence");
    assert!(reading.contains("tolerance"), "{reading}");
}

#[test]
fn cp_the_range_spans_the_frames_of_scene() {
    let temp = TempDir::new().expect("a directory");
    let response = probed(&ColorProbeRequest {
        scene: vec![yellow_above(&temp, 12), yellow_above(&temp, 6)],
        colors: vec![YELLOW],
        ..request(rect(4, 4, 10, 10))
    });
    let shares = response
        .scene
        .iter()
        .filter_map(|frame| frame.share.as_ref())
        .map(|share| share.share_milli)
        .collect::<Vec<_>>();
    assert_eq!(shares, [800, 200], "in the order given");
    let range = response.range.expect("a range");
    assert_eq!(range.share_milli, Some(ColorSpan { min: 200, max: 800 }));
    assert_eq!(
        range.moved_share_milli,
        Some(ColorSpan { min: 100, max: 900 })
    );
    assert_eq!(
        range.median,
        ColorSpan {
            min: BACKGROUND,
            max: YELLOW
        }
    );
    assert_eq!(range.luma_delta, None);
    assert_eq!(response.groups, None);
}

#[test]
fn cp_what_cannot_be_measured_is_refused_by_its_argument() {
    let temp = TempDir::new().expect("a directory");
    let refused = |request: &ColorProbeRequest, argument: &str, problem: &str| {
        let LabError {
            code,
            message,
            details,
            ..
        } = probe_colors(request).expect_err("a refusal");
        assert_eq!(code, "validation_failed", "{message}");
        let details = details.expect("the argument");
        assert_eq!(
            (&details["argument"], &details["argument_problem"]),
            (&json!(argument), &json!(problem)),
            "{message}"
        );
    };
    // The files named do not exist: each is refused before one is read.
    let absent = || vec![temp.path().join("absent.png")];
    let none = request(rect(0, 0, 4, 4));
    let one = ColorProbeRequest {
        scene: absent(),
        ..none.clone()
    };
    refused(&none, "--scene", "required");
    for (pos, neg, argument) in [
        (absent(), Vec::new(), "--neg"),
        (Vec::new(), absent(), "--pos"),
        (absent(), absent(), "--color"),
    ] {
        let groups = ColorProbeRequest {
            pos,
            neg,
            ..none.clone()
        };
        refused(&groups, argument, "required");
    }
    for (area, base) in [
        (rect(-1, 0, 4, 4), None),
        (rect(0, 0, 0, 4), None),
        (rect(1278, 0, 4, 4), Some((1280, 720))),
    ] {
        let outside = ColorProbeRequest {
            rect: area,
            base,
            ..one.clone()
        };
        refused(&outside, "--rect", "out_of_range");
    }
    for (against, problem) in [
        (rect(3, 3, 4, 4), "conflicting"),
        (rect(8, 0, 4, 0), "out_of_range"),
    ] {
        let compared = ColorProbeRequest {
            against: Some(against),
            ..one.clone()
        };
        refused(&compared, "--against", problem);
    }
    for (colors, problem) in [
        (vec![YELLOW, YELLOW], "repeated"),
        ((0..9).map(|level| [level; 3]).collect(), "out_of_range"),
    ] {
        let colored = ColorProbeRequest {
            colors,
            ..one.clone()
        };
        refused(&colored, "--color", problem);
    }
    let tolerant = ColorProbeRequest {
        tolerance: 33,
        ..one.clone()
    };
    refused(&tolerant, "--tolerance", "out_of_range");

    // What a frame tells: a rectangle that reaches out of it, and two sizes without a base.
    let frame = yellow_above(&temp, 6);
    let outside = ColorProbeRequest {
        scene: vec![frame.clone()],
        rect: rect(18, 0, 4, 4),
        ..none.clone()
    };
    refused(&outside, "--rect", "out_of_range");
    let larger = saved(&temp, "larger.png", (40, 40), |_, _| YELLOW);
    let sizes = ColorProbeRequest {
        scene: vec![frame.clone(), larger],
        ..none.clone()
    };
    refused(&sizes, "--base-width-px", "required");
    let missing = probe_colors(&ColorProbeRequest {
        scene: vec![frame, temp.path().join("absent.png")],
        ..none
    })
    .expect_err("one frame is missing");
    assert_ne!(missing.code, "validation_failed", "{}", missing.message);
}
