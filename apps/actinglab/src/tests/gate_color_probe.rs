// SPDX-License-Identifier: AGPL-3.0-only

// `actinglab color probe` (`contracts/actinglab-capabilities.md`, "Colors of an area"), its command
// line; what the Lab measures is `actingcommand_lab`'s own gate.
// - `cp_the_command_line_is_refused_by_its_argument`: a missing, repeated, half given, malformed or
//   out of range option is `validation_failed` naming it while the frame named does not exist; a
//   further word and a subcommand it has not are refused too.
// - `cp_frames_and_colors_repeat_and_are_answered_in_order`: two frames of 40x20 on a base of 20x10,
//   two colors, a second rectangle and the tolerance reach the Lab as written, and the frames are
//   answered in the order of the line; `--dry-run` answers the same, since nothing is written.
// Synthetic frames in temporary files; no package, no Runtime, no clock.

use super::*;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use std::path::PathBuf;

#[test]
fn cp_the_command_line_is_refused_by_its_argument() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    let temp = TempDir::new().unwrap();
    let absent = temp.path().join("absent").display().to_string();
    let scene = ["--scene", absent.as_str()];
    let rect = ["--rect", "0,0,4,4"];
    let whole = [scene, rect].concat();
    let and = |more: &[&'static str]| [whole.as_slice(), more].concat();
    for (line, argument, problem) in [
        (rect.to_vec(), "--scene", "required"),
        (scene.to_vec(), "--rect", "required"),
        (and(&["--rect", "0,0,4,4"]), "--rect", "repeated"),
        (and(&["--neg", "other"]), "--pos", "required"),
        (and(&["--against", "8,0,4"]), "--against", "wrong_type"),
        (and(&["--against", "a,0,4,4"]), "--against", "wrong_type"),
        (and(&["--against", "3,3,4,4"]), "--against", "conflicting"),
        (and(&["--color", "256,0,0"]), "--color", "wrong_type"),
        (
            and(&["--color", "--against", "8,0,4,4"]),
            "--color",
            "value_missing",
        ),
        (
            and(&["--color", "1,2,3", "--color", "1,2,3"]),
            "--color",
            "repeated",
        ),
        (and(&["--tolerance", "33"]), "--tolerance", "out_of_range"),
        (
            and(&["--base-width-px", "1280"]),
            "--base-height-px",
            "required",
        ),
        (
            and(&["--base-width-px", "2", "--base-height-px", "2"]),
            "--rect",
            "out_of_range",
        ),
        (and(&["further"]), "further", "unknown"),
    ] {
        let words = ["--json", "color", "probe"].into_iter();
        let result = run_cli(words.chain(line.iter().copied()), true);
        let shown = result.envelope_json();
        assert_eq!(result.exit_code(), 2, "{line:?}: {shown}");
        let error = result.envelope.error.as_ref().expect("a refusal");
        assert_eq!(error.code, "validation_failed", "{line:?}: {shown}");
        let details = error.details.as_ref().expect("the argument");
        assert_eq!(
            (&details["argument"], &details["argument_problem"]),
            (&json!(argument), &json!(problem)),
            "{line:?}: {shown}"
        );
    }
    let result = run_cli(["--json", "color", "other"], true);
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, "validation_failed");
}

/// Saves a frame of 40x20, its left half `left` and its right half black, as `name`.
fn saved(temp: &TempDir, name: &str, left: [u8; 3]) -> PathBuf {
    let row = [left.repeat(20), vec![0; 3 * 20]].concat();
    let png = Frame::from_pixels(
        40,
        20,
        row.repeat(20),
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

#[test]
fn cp_frames_and_colors_repeat_and_are_answered_in_order() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    let temp = TempDir::new().unwrap();
    let green = saved(&temp, "green.png", [0, 200, 0]);
    let gray = saved(&temp, "gray.png", [90, 90, 90]);
    // On the base of 20x10 the left half is ten columns wide.
    let line = [
        "--scene",
        green.to_str().unwrap(),
        "--scene",
        gray.to_str().unwrap(),
        "--rect",
        "8, 2, 4, 4",
        "--against",
        "14,2,4,4",
        "--color",
        "0,198,2",
        "--color",
        "70,70,70",
        "--tolerance",
        "2",
        "--base-width-px",
        "20",
        "--base-height-px",
        "10",
    ];
    let answered = |global: &[&'static str]| {
        let words = global.iter().copied().chain(["--json", "color", "probe"]);
        let result = run_cli(words.chain(line.iter().copied()), true);
        assert_eq!(result.exit_code(), 0, "{}", result.envelope_json());
        result.envelope.data.expect("the answer")
    };
    let answer = answered(&[]);
    assert_eq!(
        answer["rect"],
        json!({"x": 8, "y": 2, "width": 4, "height": 4})
    );
    assert_eq!(answer["base"], json!({"width": 20, "height": 10}));
    assert_eq!(answer["colors"], json!([[0, 198, 2], [70, 70, 70]]));
    assert_eq!(answer["tolerance"], 2);
    let frames = answer["scene"].as_array().expect("the frames");
    assert_eq!(frames.len(), 2);
    for (frame, share_milli, at_24, left) in [
        (&frames[0], 500, 500, [0, 200, 0]),
        (&frames[1], 0, 500, [90, 90, 90]),
    ] {
        assert_eq!(frame["frame"], json!({"width": 40, "height": 20}));
        assert_eq!(frame["share"]["share_milli"], share_milli, "{frame}");
        assert_eq!(
            frame["share"]["by_tolerance"][2],
            json!({"tolerance": 24, "share_milli": at_24})
        );
        assert_eq!(
            frame["main_colors"],
            json!([
                {"color": [0, 0, 0], "pixels": 8, "share_milli": 500},
                {"color": left, "pixels": 8, "share_milli": 500}
            ])
        );
        assert_eq!(frame["compare"]["against_median"], json!([0, 0, 0]));
    }
    assert_eq!(answered(&["--dry-run"]), answer);
}
