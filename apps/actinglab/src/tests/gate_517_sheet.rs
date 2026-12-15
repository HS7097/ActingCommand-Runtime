// SPDX-License-Identifier: AGPL-3.0-only

// #517 SHEET (contracts/lab-two-entries.md §9.3, "A sheet of frames"; the row `look` of
// contracts/lab-operations.json, its parameters `frames` and `every_ms`): `look` with `--frames` or
// `--every-ms` takes its frames at a fixed pace and answers them laid out in one JPEG, each cell
// with its time.
// - `sheet_517_each_frame_starts_every_ms_after_the_last_or_at_once`: through made-up captures and
//   a clock that moves only by its waits and by the captures, `--frames 4 --every-ms 500`: no wait
//   before the first capture, then one start every 500 ms (0, 500, 1000, 1500), each frame's
//   `at_ms` its start since the first's, `change_milli` null for the first, 0 for a frame like the
//   one before it and more for another; when a capture takes 700 ms the next starts at once on
//   its end (0, 500, 1200, 1700), the waits only what was left (400, 400).
// - `sheet_517_its_values_are_checked_before_anything`: `--frames` defaults to 6, `--every-ms` to
//   500 and the long edge to 1280; 9 frames 1250 ms apart, 6 frames 2000 ms apart and 2 frames 100
//   ms apart are taken; without either flag no sheet is asked for; `--frames` 1, 10 and `abc`,
//   `--every-ms` 99, 2001, `1.5` and 1251 beside 9 frames (its `max` 1250, `frames` 9 in the
//   details), `--look-edge` 1281 are `validation_failed` (`range`, `wrong_type`); `--still-ms`,
//   `--interval-ms` and `--still-max-ms` beside them are `conflicting`; `--after-ms` stays a flag
//   `look` does not read (`unknown`); a dry run is `dry_run_unsupported`; each before any Runtime
//   connection.
// - `sheet_517_landscape_takes_three_columns_and_portrait_two`: the layout of 2 to 9 frames of
//   1920x1080 (three columns) and of 1080x1920 (two columns) at edge 1280: rows, cell and image
//   size; a sheet under the edge keeps its frames' size; a square frame is laid out as a landscape
//   one; a time's font cell is the cell's height over 100, rounded up, at least one, so that its
//   digits are at least a twentieth of the cell high and no larger than that needs.
// - `sheet_517_each_cell_carries_its_time_and_an_empty_cell_is_black`: five landscape frames of
//   one colour, read pixel by pixel: the first cell's top-left corner holds 0 and the second's 500
//   in the font, light on a dark ground; every other pixel of a frame's cell is the frame's, every
//   pixel of the sixth cell black; three portrait frames: two columns, the fourth cell black, the
//   font two pixels a cell at a cell 160 high.
// - `sheet_517_an_image_over_its_bound_is_composed_once_more_at_half_its_edge`: three 640x360
//   frames of noise make a 1280x240 sheet of 426x240 cells; over a bound one byte under its size it
//   is composed once more at half its long edge (640x120, cells 213x120, `halved`, within the
//   bound); at its bound it is not.
// - `sheet_517_its_answer_and_a_look_without_its_parameters`: a sheet's block holds a look's
//   members but the timings of the screen taken until still, with `sheet {columns, rows, cell,
//   frames}`; its one JPEG is the only file written; a look without `--frames` and `--every-ms`
//   asks for no sheet and its block holds the same members in the same order as before.
// - `sheet_517_a_frame_that_failed`: a first capture that failed after its commit fails the call,
//   `details.look` saying its pin was released; one the Runtime refused (another member holding the
//   device) fails as it is, asked once and never again; no image of either. A third capture that
//   failed ends the sheet: the two frames taken, `unfinished`, `stopped_by`, three captures and
//   three pins released; a pin kept is said (`pins_kept`, `look_frame_pin_kept`).
// No Runtime, no device: made-up captures and clock, temporary folders.

use super::env_lock;
use super::gate_434_lab5b4::{Isolated, printed};
use crate::look::{
    LOOK_READS, LookRequest, LookShot, LookSource, SheetLayout, SheetRequest, TIME_GROUND,
    TIME_INK, compose_sheet, look_once, look_sheet, sheet_image, sheet_layout, time_scale,
};
use crate::{CliError, FlagArgs};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::{AttachFrameRequest, CapturedFrame};
use actingcommand_recognition::Scene;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// The made-up frames: 160x90, of one colour; two that differ by the frame-change measure.
const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
const FIRST: [u8; 3] = [200, 40, 40];
const SETTLED: [u8; 3] = [40, 200, 40];
/// What a sheet's block holds, in order, and what a look's held before the sheet.
const SHEET_MEMBERS: [&str; 13] = [
    "path",
    "bytes",
    "width",
    "height",
    "device_width",
    "device_height",
    "scale",
    "halved",
    "waited_ms",
    "captures",
    "sheet",
    "warnings",
    "frames_released",
];
const LOOK_MEMBERS: [&str; 16] = [
    "path",
    "bytes",
    "width",
    "height",
    "device_width",
    "device_height",
    "scale",
    "halved",
    "still",
    "waited_ms",
    "captures",
    "interval_ms",
    "still_ms",
    "still_max_ms",
    "warnings",
    "frames_released",
];

/// What actinglab prints for `line`: its line.
fn answered(line: &[&str]) -> Value {
    printed(line)
        .line
        .unwrap_or_else(|text| panic!("{line:?} printed no line: {text}"))
}

/// A `width` x `height` scene of one colour.
fn plain(width: u32, height: u32, colour: [u8; 3]) -> Scene {
    let pixels = (0..width * height).flat_map(|_| colour).collect::<Vec<_>>();
    Scene::from_rgb8(width, height, &pixels).expect("a scene")
}

/// A `width` x `height` scene of noise, which JPEG does not shrink much; `seed` picks the noise.
fn noisy(width: u32, height: u32, seed: u32) -> Scene {
    let mut state = 0x2545_f491_u32 ^ seed.wrapping_mul(0x9e37_79b9);
    let pixels = (0..width * height * 3)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()[0]
        })
        .collect::<Vec<_>>();
    Scene::from_rgb8(width, height, &pixels).expect("a scene")
}

/// A capture of a 160x90 screen of `colour`, its frame's Lab pin released.
fn shot(colour: [u8; 3]) -> LookShot {
    let pixels = (0..WIDTH * HEIGHT).flat_map(|_| colour).collect::<Vec<_>>();
    let png = Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a frame")
    .encode_png_fast()
    .expect("its PNG");
    LookShot {
        taken: Ok(CapturedFrame {
            frame: AttachFrameRequest {
                png,
                source: "lab_capture".to_owned(),
                runtime_artifact: None,
                capture_backend: None,
                freshness: None,
            },
            input_frame: None,
        }),
        pin: Some(Ok(())),
    }
}

/// A capture that failed with `why`, `pin` what became of the pin of the frame it committed
/// (`None`: it committed none).
fn failed(why: &str, pin: Option<Result<(), String>>) -> LookShot {
    LookShot {
        taken: Err(CliError::device(why)),
        pin,
    }
}

/// A sheet's made-up captures and the caller's clock: each shot its capture answers, in order,
/// with how many milliseconds it takes; the clock moves only by the waits it is asked for and by
/// the captures. The waits and the start of each capture are kept in milliseconds.
struct Paced {
    shots: VecDeque<(LookShot, u64)>,
    now: Duration,
    waits: Vec<u128>,
    starts: Vec<u128>,
}

impl Paced {
    fn of(shots: Vec<(LookShot, u64)>) -> Self {
        Self {
            shots: shots.into(),
            now: Duration::ZERO,
            waits: Vec::new(),
            starts: Vec::new(),
        }
    }
}

impl LookSource for Paced {
    fn shot(&mut self) -> LookShot {
        let (shot, takes_ms) = self
            .shots
            .pop_front()
            .expect("a capture the test did not script");
        self.starts.push(self.now.as_millis());
        self.now += Duration::from_millis(takes_ms);
        shot
    }

    fn wait(&mut self, duration: Duration) {
        self.now += duration;
        self.waits.push(duration.as_millis());
    }

    fn elapsed(&mut self) -> Duration {
        self.now
    }
}

/// `look`'s command line `flags`, read as `look` reads it.
fn parsed(flags: &[&str]) -> FlagArgs {
    let words = flags
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    FlagArgs::parse_reading(&words, &LOOK_READS).expect("look's flags")
}

/// The sheet `look`'s command line `flags` asks for, if any.
fn sheet_of(flags: &[&str]) -> Option<SheetRequest> {
    SheetRequest::of_look(&parsed(flags)).expect("the sheet's values")
}

/// The sheet `look`'s command line `flags` asks for.
fn sheet(flags: &[&str]) -> SheetRequest {
    sheet_of(flags).unwrap_or_else(|| panic!("{flags:?} asks for a sheet"))
}

/// Each frame's `at_ms` in a sheet's block.
fn at_ms(look: &Value) -> Vec<u64> {
    look["sheet"]["frames"]
        .as_array()
        .expect("the sheet's frames")
        .iter()
        .map(|frame| frame["at_ms"].as_u64().expect("its at_ms"))
        .collect()
}

/// The names of a block's members, in order.
fn members(look: &Value) -> Vec<String> {
    look.as_object().expect("a block").keys().cloned().collect()
}

#[test]
fn sheet_517_each_frame_starts_every_ms_after_the_last_or_at_once() {
    let _guard = env_lock();
    let folder = tempfile::tempdir().expect("tempdir");
    let directory = folder.path().join("look");
    let request = sheet(&["--frames", "4", "--every-ms", "500"]);

    // Captures that take no time: one start every 500 ms, nothing waited before the first.
    let mut paced = Paced::of(vec![
        (shot(FIRST), 0),
        (shot(FIRST), 0),
        (shot(SETTLED), 0),
        (shot(SETTLED), 0),
    ]);
    let look = look_sheet(&mut paced, &request, || Ok(directory.clone())).expect("the sheet");
    assert!(paced.shots.is_empty(), "every scripted capture was taken");
    assert_eq!(paced.waits, [500, 500, 500]);
    assert_eq!(paced.starts, [0, 500, 1000, 1500]);
    assert_eq!(at_ms(&look), [0, 500, 1000, 1500], "{look}");
    assert_eq!(look["waited_ms"], 1500, "{look}");
    assert_eq!(look["captures"], 4, "{look}");
    assert_eq!(look["frames_released"], 4, "every capture's pin: {look}");
    let frames = &look["sheet"]["frames"];
    assert!(frames[0]["change_milli"].is_null(), "{look}");
    assert_eq!(frames[1]["change_milli"], 0, "the same screen: {look}");
    assert!(
        frames[2]["change_milli"]
            .as_u64()
            .is_some_and(|milli| milli > 0),
        "another screen: {look}"
    );
    assert_eq!(frames[3]["change_milli"], 0, "the same screen: {look}");

    // The second capture takes 700 ms: the third starts at once on its end, 1200; the others keep
    // their pace from the start before them.
    let mut paced = Paced::of(vec![
        (shot(FIRST), 100),
        (shot(FIRST), 700),
        (shot(FIRST), 100),
        (shot(FIRST), 100),
    ]);
    let look = look_sheet(&mut paced, &request, || Ok(directory.clone())).expect("the sheet");
    assert!(paced.shots.is_empty(), "every scripted capture was taken");
    assert_eq!(paced.waits, [400, 400]);
    assert_eq!(paced.starts, [0, 500, 1200, 1700]);
    assert_eq!(at_ms(&look), [0, 500, 1200, 1700], "{look}");
    assert_eq!(look["waited_ms"], 1700, "{look}");
}

#[test]
fn sheet_517_its_values_are_checked_before_anything() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let request = sheet(&["--frames", "4"]);
    assert_eq!(
        (request.frames, request.every_ms, request.edge),
        (4, 500, 1280)
    );
    let request = sheet(&["--every-ms", "200"]);
    assert_eq!(
        (request.frames, request.every_ms, request.edge),
        (6, 200, 1280)
    );
    let request = sheet(&["--frames", "2", "--every-ms", "100", "--look-edge", "640"]);
    assert_eq!(
        (request.frames, request.every_ms, request.edge),
        (2, 100, 640)
    );
    // At the bound of the span: 8 x 1250 and 5 x 2000 are 10000 ms.
    let request = sheet(&["--frames", "9", "--every-ms", "1250"]);
    assert_eq!((request.frames, request.every_ms), (9, 1250));
    let request = sheet(&["--frames", "6", "--every-ms", "2000"]);
    assert_eq!((request.frames, request.every_ms), (6, 2000));
    // Without either flag no sheet is asked for.
    for flags in [
        &[][..],
        &["--still-ms", "300"][..],
        &[
            "--look-edge",
            "640",
            "--still-ms",
            "300",
            "--interval-ms",
            "100",
        ][..],
    ] {
        assert_eq!(sheet_of(flags), None, "{flags:?}");
    }

    for (flags, argument, reason) in [
        (&["--frames", "1"][..], "frames", "range"),
        (&["--frames", "10"][..], "frames", "range"),
        (&["--frames", "abc"][..], "frames", "wrong_type"),
        (&["--every-ms", "99"][..], "every_ms", "range"),
        (&["--every-ms", "2001"][..], "every_ms", "range"),
        (&["--every-ms", "1.5"][..], "every_ms", "wrong_type"),
        (
            &["--frames", "9", "--every-ms", "1251"][..],
            "every_ms",
            "range",
        ),
        (
            &["--frames", "3", "--look-edge", "1281"][..],
            "look_edge",
            "range",
        ),
        (
            &["--frames", "3", "--still-ms", "300"][..],
            "still_ms",
            "conflicting",
        ),
        (
            &["--every-ms", "500", "--interval-ms", "200"][..],
            "interval_ms",
            "conflicting",
        ),
        (
            &["--frames", "3", "--still-max-ms", "1000"][..],
            "still_max_ms",
            "conflicting",
        ),
    ] {
        let mut line = vec!["--json", "look", "--instance", "neutral.a"];
        line.extend_from_slice(flags);
        let shown = answered(&line);
        assert_eq!(
            shown["outcome"]["code"], "validation_failed",
            "{line:?}: {shown}"
        );
        assert_eq!(shown["details"]["argument"], argument, "{line:?}: {shown}");
        assert_eq!(shown["details"]["reason"], reason, "{line:?}: {shown}");
    }
    // The span's bound: at 9 frames at most 1250 ms apart.
    let line = [
        "--json",
        "look",
        "--instance",
        "neutral.a",
        "--frames",
        "9",
        "--every-ms",
        "1251",
    ];
    let shown = answered(&line);
    assert_eq!(shown["details"]["max"], 1250, "{line:?}: {shown}");
    assert_eq!(shown["details"]["frames"], 9, "{line:?}: {shown}");
    // `--after-ms` stays a flag `look` does not read.
    let line = ["--json", "look", "--frames", "3", "--after-ms", "100"];
    let shown = answered(&line);
    assert_eq!(
        shown["outcome"]["code"], "validation_failed",
        "{line:?}: {shown}"
    );
    assert_eq!(
        shown["details"],
        json!({"argument": "--after-ms", "argument_problem": "unknown"}),
        "{line:?}: {shown}"
    );
    // A dry run: refused once the values are read, before anything is read or sent.
    let line = [
        "--json",
        "--dry-run",
        "look",
        "--instance",
        "neutral.a",
        "--frames",
        "3",
    ];
    let shown = answered(&line);
    assert_eq!(
        shown["outcome"]["code"], "dry_run_unsupported",
        "{line:?}: {shown}"
    );
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );
}

#[test]
fn sheet_517_landscape_takes_three_columns_and_portrait_two() {
    for (count, rows, cell, size) in [
        (2, 1, (426, 240), (1280, 240)),
        (3, 1, (426, 240), (1280, 240)),
        (5, 2, (426, 240), (1280, 480)),
        (6, 2, (426, 240), (1280, 480)),
        (9, 3, (426, 240), (1280, 720)),
    ] {
        assert_eq!(
            sheet_layout(1920, 1080, count, 1280),
            SheetLayout {
                columns: 3,
                rows,
                cell,
                size
            },
            "{count} landscape frames"
        );
    }
    for (count, rows, cell, size) in [
        (2, 1, (640, 1138), (1280, 1138)),
        (4, 2, (360, 640), (720, 1280)),
        (6, 3, (240, 426), (480, 1280)),
        (9, 5, (144, 256), (288, 1280)),
    ] {
        assert_eq!(
            sheet_layout(1080, 1920, count, 1280),
            SheetLayout {
                columns: 2,
                rows,
                cell,
                size
            },
            "{count} portrait frames"
        );
    }
    // A sheet under the edge keeps its frames' size.
    assert_eq!(
        sheet_layout(WIDTH, HEIGHT, 5, 1280),
        SheetLayout {
            columns: 3,
            rows: 2,
            cell: (WIDTH, HEIGHT),
            size: (480, 180)
        }
    );
    assert_eq!(
        sheet_layout(HEIGHT, WIDTH, 3, 1280),
        SheetLayout {
            columns: 2,
            rows: 2,
            cell: (HEIGHT, WIDTH),
            size: (180, 320)
        }
    );
    assert_eq!(sheet_layout(100, 100, 4, 1280).columns, 3, "a square frame");

    // A time's font cell: the cell's height over 100, rounded up, at least one.
    for (height, scale) in [(1, 1), (90, 1), (100, 1), (101, 2), (240, 3), (1138, 12)] {
        assert_eq!(time_scale(height), scale, "a cell {height} high");
    }
    for height in 1..=1280_u32 {
        let scale = time_scale(height);
        assert!(
            5 * scale * 20 >= height,
            "a cell {height} high: digits {} high",
            5 * scale
        );
        assert!(
            scale == 1 || 5 * (scale - 1) * 20 < height,
            "a cell {height} high: no larger than it needs"
        );
    }
}

#[test]
fn sheet_517_each_cell_carries_its_time_and_an_empty_cell_is_black() {
    // Five landscape frames: three columns, two rows, the sixth cell empty.
    let scenes = (0..5)
        .map(|_| plain(WIDTH, HEIGHT, FIRST))
        .collect::<Vec<_>>();
    let at: [u64; 5] = [0, 500, 1000, 1500, 2000];
    let layout = sheet_layout(WIDTH, HEIGHT, 5, 1280);
    let sheet = compose_sheet(&scenes, &at, &layout).expect("the sheet");
    assert_eq!(sheet.dimensions(), (480, 180));
    assert_eq!(time_scale(HEIGHT), 1, "one pixel a font cell");
    let pixel = |x: u32, y: u32| sheet.get_pixel(x, y).0;
    // The first cell's time, 0: the font's 0, one font cell in from the ground's edge.
    assert_eq!(pixel(0, 0), TIME_GROUND, "the ground's margin");
    assert_eq!(pixel(1, 1), TIME_INK, "0's top row");
    assert_eq!(pixel(2, 2), TIME_GROUND, "0's hole");
    assert_eq!(pixel(3, 5), TIME_INK, "0's bottom row");
    assert_eq!(pixel(5, 0), FIRST, "the ground ends after one digit");
    assert_eq!(pixel(0, 7), FIRST, "and seven font cells down");
    // The second cell's time, 500: its 5, then a 0 one font cell after it.
    let (x, y) = (WIDTH, 0);
    assert_eq!(pixel(x + 1, y + 2), TIME_INK, "5's second row starts lit");
    assert_eq!(pixel(x + 3, y + 2), TIME_GROUND, "and ends dark");
    assert_eq!(pixel(x + 3, y + 4), TIME_INK, "5's fourth row ends lit");
    assert_eq!(pixel(x + 1, y + 4), TIME_GROUND, "and starts dark");
    assert_eq!(
        pixel(x + 4, y + 1),
        TIME_GROUND,
        "the gap between two digits"
    );
    assert_eq!(pixel(x + 5, y + 1), TIME_INK, "the next digit's top row");
    // Every pixel of a frame's cell but its time is the frame's; the sixth cell is black.
    for (x, y, colour) in sheet.enumerate_pixels() {
        let index = usize::try_from((y / HEIGHT) * 3 + x / WIDTH).expect("an index");
        let Some(time) = at.get(index) else {
            assert_eq!(colour.0, [0, 0, 0], "the empty cell at {x},{y}");
            continue;
        };
        let digits = u32::try_from(time.to_string().len()).expect("a count");
        let (inner_x, inner_y) = (x % WIDTH, y % HEIGHT);
        if inner_x >= digits * 4 + 1 || inner_y >= 7 {
            assert_eq!(colour.0, FIRST, "the frame at {x},{y}");
        } else {
            assert!(
                colour.0 == TIME_INK || colour.0 == TIME_GROUND,
                "the time at {x},{y}: {:?}",
                colour.0
            );
        }
    }

    // Three portrait frames: two columns, two rows, the fourth cell empty; a cell 160 high takes
    // font cells of two pixels.
    let scenes = (0..3)
        .map(|_| plain(HEIGHT, WIDTH, SETTLED))
        .collect::<Vec<_>>();
    let layout = sheet_layout(HEIGHT, WIDTH, 3, 1280);
    let at: [u64; 3] = [0, 300, 600];
    let sheet = compose_sheet(&scenes, &at, &layout).expect("the sheet");
    assert_eq!(sheet.dimensions(), (180, 320));
    assert_eq!(time_scale(WIDTH), 2);
    let pixel = |x: u32, y: u32| sheet.get_pixel(x, y).0;
    assert_eq!(pixel(1, 1), TIME_GROUND, "the ground's margin, two pixels");
    assert_eq!(pixel(2, 2), TIME_INK, "0's top row");
    assert_eq!(pixel(3, 3), TIME_INK, "0's top row, two pixels a font cell");
    assert_eq!(pixel(4, 4), TIME_GROUND, "0's hole");
    assert_eq!(pixel(10, 0), SETTLED, "the ground ends after one digit");
    for y in WIDTH..2 * WIDTH {
        for x in HEIGHT..2 * HEIGHT {
            assert_eq!(pixel(x, y), [0, 0, 0], "the empty cell at {x},{y}");
        }
    }
}

#[test]
fn sheet_517_an_image_over_its_bound_is_composed_once_more_at_half_its_edge() {
    let scenes = (0..3).map(|seed| noisy(640, 360, seed)).collect::<Vec<_>>();
    let at: [u64; 3] = [0, 500, 1000];
    let whole = sheet_image(&scenes, &at, 1280, None).expect("the sheet");
    assert_eq!(
        (whole.image.width, whole.image.height, whole.image.halved),
        (1280, 240, false)
    );
    assert_eq!(
        whole.layout,
        SheetLayout {
            columns: 3,
            rows: 1,
            cell: (426, 240),
            size: (1280, 240)
        }
    );
    assert!(whole.image.jpeg.starts_with(&[0xff, 0xd8]), "a JPEG");

    let bound = u64::try_from(whole.image.jpeg.len()).expect("a size") - 1;
    let halved = sheet_image(&scenes, &at, 1280, Some(bound)).expect("the sheet halved");
    assert_eq!(
        (halved.image.width, halved.image.height, halved.image.halved),
        (640, 120, true)
    );
    assert_eq!(
        halved.layout,
        SheetLayout {
            columns: 3,
            rows: 1,
            cell: (213, 120),
            size: (640, 120)
        }
    );
    assert!(
        u64::try_from(halved.image.jpeg.len()).expect("a size") <= bound,
        "half the edge fits: {} of {bound}",
        halved.image.jpeg.len()
    );

    let fitting = sheet_image(&scenes, &at, 1280, Some(bound + 1)).expect("the sheet");
    assert!(
        !fitting.image.halved,
        "at its bound it is not composed again"
    );
}

#[test]
fn sheet_517_its_answer_and_a_look_without_its_parameters() {
    let _guard = env_lock();
    let folder = tempfile::tempdir().expect("tempdir");
    let directory = folder.path().join("look");
    let request = sheet(&["--frames", "5", "--every-ms", "300"]);
    let mut paced = Paced::of((0..5).map(|_| (shot(FIRST), 0)).collect());
    let look = look_sheet(&mut paced, &request, || Ok(directory.clone())).expect("the sheet");
    assert_eq!(members(&look), SHEET_MEMBERS, "{look}");
    assert_eq!(
        look["sheet"],
        json!({
            "columns": 3,
            "rows": 2,
            "cell": [WIDTH, HEIGHT],
            "frames": [
                {"at_ms": 0, "change_milli": null},
                {"at_ms": 300, "change_milli": 0},
                {"at_ms": 600, "change_milli": 0},
                {"at_ms": 900, "change_milli": 0},
                {"at_ms": 1200, "change_milli": 0}
            ]
        }),
        "{look}"
    );
    assert_eq!(look["width"], 480, "{look}");
    assert_eq!(look["height"], 180, "{look}");
    assert_eq!(look["device_width"], WIDTH, "{look}");
    assert_eq!(look["device_height"], HEIGHT, "{look}");
    assert_eq!(look["scale"], 1.0, "{look}");
    assert_eq!(look["halved"], false, "{look}");
    assert_eq!(look["waited_ms"], 1200, "{look}");
    assert_eq!(look["captures"], 5, "{look}");
    assert_eq!(look["frames_released"], 5, "{look}");
    assert_eq!(look["warnings"], json!([]), "{look}");
    // The sheet's JPEG is the one file written: no frame of it is.
    let files = fs::read_dir(&directory)
        .expect("the look folder")
        .map(|entry| entry.expect("an entry").path())
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 1, "{files:?}");
    let path = PathBuf::from(look["path"].as_str().expect("the image's path"));
    assert_eq!(files[0], path, "{look}");
    let image = fs::read(&path).expect("the image");
    assert!(image.starts_with(&[0xff, 0xd8]), "a JPEG");
    assert_eq!(look["bytes"], image.len(), "{look}");

    // Without `--frames` and `--every-ms`: no sheet, and the look's block as before.
    for flags in [
        &[][..],
        &["--look-edge", "640"][..],
        &[
            "--still-ms",
            "300",
            "--interval-ms",
            "100",
            "--still-max-ms",
            "1000",
        ][..],
    ] {
        assert_eq!(sheet_of(flags), None, "{flags:?}");
    }
    let once = LookRequest::of_look(&parsed(&[])).expect("look's values");
    let mut paced = Paced::of(vec![(shot(FIRST), 0)]);
    let look = look_once(&mut paced, &once, || Ok(directory.clone())).expect("the look");
    assert_eq!(paced.waits, [0], "no wait but the zero one, as before");
    assert_eq!(members(&look), LOOK_MEMBERS, "{look}");
    assert!(look.get("sheet").is_none(), "{look}");
}

#[test]
fn sheet_517_a_frame_that_failed() {
    let _guard = env_lock();
    let folder = tempfile::tempdir().expect("tempdir");
    let directory = folder.path().join("look");
    let request = sheet(&["--frames", "5", "--every-ms", "200"]);

    // The first capture failed after the Runtime committed its frame, whose pin was released.
    let mut paced = Paced::of(vec![(
        failed(
            "the made-up Runtime's frame could not be read back",
            Some(Ok(())),
        ),
        0,
    )]);
    let error = look_sheet(&mut paced, &request, || Ok(directory.clone()))
        .expect_err("the capture's failure");
    assert_eq!(error.code, "device_error", "{}", error.message);
    let details = error.details.expect("its details");
    assert_eq!(
        details["look"],
        json!({"frames_released": 1, "warnings": []}),
        "{details}"
    );
    assert_eq!(paced.starts, [0], "one capture");

    // The Runtime refused the first capture (another member holds the device): as it is, once.
    let refusal = "the made-up Runtime refused the read: another member holds the device";
    let mut paced = Paced::of(vec![(failed(refusal, None), 0)]);
    let error =
        look_sheet(&mut paced, &request, || Ok(directory.clone())).expect_err("the refusal");
    assert_eq!(error.code, "device_error", "{}", error.message);
    assert_eq!(error.message, refusal);
    assert!(error.details.is_none(), "{:?}", error.details);
    assert_eq!(paced.starts, [0], "asked once, never again");
    assert!(!directory.exists(), "no image of a sheet that failed");

    // The third capture failed after its commit: the sheet of the two taken, every pin said.
    let mut paced = Paced::of(vec![
        (shot(FIRST), 0),
        (shot(SETTLED), 0),
        (
            failed(
                "the made-up Runtime's frame could not be read back",
                Some(Ok(())),
            ),
            0,
        ),
    ]);
    let look = look_sheet(&mut paced, &request, || Ok(directory.clone())).expect("the sheet");
    assert!(
        paced.shots.is_empty(),
        "no capture after the one that failed"
    );
    assert_eq!(paced.starts, [0, 200, 400]);
    assert_eq!(look["captures"], 2, "{look}");
    assert_eq!(at_ms(&look), [0, 200], "{look}");
    assert_eq!(look["sheet"]["rows"], 1, "{look}");
    assert_eq!(look["unfinished"], true, "{look}");
    assert_eq!(look["stopped_by"]["code"], "device_error", "{look}");
    assert_eq!(
        look["frames_released"], 3,
        "three captures, three pins: {look}"
    );
    assert!(look.get("pins_kept").is_none(), "{look}");

    // Its pin kept: said, and warned.
    let why = "the observation was committed but its records could not be read again";
    let mut paced = Paced::of(vec![
        (shot(FIRST), 0),
        (shot(FIRST), 0),
        (
            failed(
                "the made-up Runtime's frame could not be read back",
                Some(Err(why.to_owned())),
            ),
            0,
        ),
    ]);
    let look = look_sheet(&mut paced, &request, || Ok(directory.clone())).expect("the sheet");
    assert_eq!(look["unfinished"], true, "{look}");
    assert_eq!(look["frames_released"], 2, "{look}");
    assert_eq!(look["pins_kept"], json!([why]), "{look}");
    assert_eq!(look["warnings"], json!(["look_frame_pin_kept"]), "{look}");
}
