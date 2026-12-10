// SPDX-License-Identifier: AGPL-3.0-only

// #517 LOOK (contracts/lab-two-entries.md §9.3, "A look"; contracts/lab-operations.json, the rows
// `tap`, `swipe`, `long-tap` and `frame`): a press and the screen after it, or one frame, with a
// small JPEG of the screen.
// - `look_517_look_and_record_together_are_refused`: `tap 1 2`, `swipe 1 2 3 4 300` and `long-tap 1
//   2 800`, each with `--look` and `--record`, are `validation_failed` with `details{argument:
//   "look", reason: "conflicting"}`, before any recording lock or Runtime connection.
// - `look_517_the_four_flags_are_the_looks_with_look`: with `--look` (and no `--record`) the
//   three take `--after-ms`, `--interval-ms`, `--still-ms` and `--still-max-ms` and `--look-edge`
//   (no `record_only`): under a dry run each line reaches the look's own refusal, `look`
//   `conflicting` (a dry run sends no press, so there is no screen after it), nothing sent.
// - `look_517_the_looks_values_are_checked_before_anything`: `--look-edge` 319 and 1281 and
//   `--still-max-ms` 60001 are `range`, `--look-edge abc` `wrong_type`, `--look-edge` without
//   `--look` `look_only`; each before any Runtime connection.
// - `look_517_a_press_that_was_not_sent_takes_no_look` (test 6 of the ruling): the answer of a press
//   with `--look` (`look::after_press`): a press that was not sent is answered as it is and the
//   look is never taken (nothing captured, no image); a press that was sent gets the look's block
//   as `look`, taken once.
// - `look_517_an_image_over_its_bound_is_encoded_once_more_at_half_its_edge` (test 5, actinglab's
//   half): a 640x360 frame's image at edge 960 keeps the frame's size; at edge 320 it is 320x180;
//   over a bound one byte under its size it is encoded once more at half its long edge (320x180,
//   `halved`, within the bound); over a bound of one byte it is halved and still over it, which the
//   MCP server then does not attach.
// - `look_517_the_look_folder_keeps_the_newest_200` (test 7): 205 images written into the look
//   folder, then pruned to 200: the five oldest are gone, the 200 newest stay, and every file the
//   look did not write (another name, a partial file, a PNG) is left as it was.
// No Runtime, no device: an isolated environment whose Runtime state root does not exist, and
// temporary folders.

use super::env_lock;
use super::gate_434_lab5b4::{Isolated, printed};
use crate::CliError;
use crate::look::{KEPT_FILES, after_press, image_of, prune_look_files, write_look_file};
use actingcommand_recognition::Scene;
use serde_json::{Value, json};
use std::cell::Cell;
use std::fs;

// What actinglab prints for `line`: its line.
fn answered(line: &[&str]) -> Value {
    printed(line)
        .line
        .unwrap_or_else(|text| panic!("{line:?} printed no line: {text}"))
}

const PRESSES: [&[&str]; 3] = [
    &["tap", "1", "2"],
    &["swipe", "1", "2", "3", "4", "300"],
    &["long-tap", "1", "2", "800"],
];

#[test]
fn look_517_look_and_record_together_are_refused() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    for command in PRESSES {
        let mut line = vec!["--json"];
        line.extend_from_slice(command);
        line.extend(["--look", "--record"]);
        let shown = answered(&line);
        assert_eq!(
            shown["outcome"]["code"], "validation_failed",
            "{line:?}: {shown}"
        );
        assert_eq!(shown["details"]["argument"], "look", "{line:?}: {shown}");
        assert_eq!(
            shown["details"]["reason"], "conflicting",
            "{line:?}: {shown}"
        );
    }
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );
}

#[test]
fn look_517_the_four_flags_are_the_looks_with_look() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    for command in PRESSES {
        let mut line = vec!["--json", "--dry-run"];
        line.extend_from_slice(command);
        line.extend([
            "--look",
            "--after-ms",
            "50",
            "--interval-ms",
            "100",
            "--still-ms",
            "200",
            "--still-max-ms",
            "1000",
            "--look-edge",
            "640",
        ]);
        let shown = answered(&line);
        assert_eq!(
            shown["outcome"]["code"], "validation_failed",
            "{line:?}: {shown}"
        );
        assert_eq!(shown["details"]["argument"], "look", "{line:?}: {shown}");
        assert_eq!(
            shown["details"]["reason"], "conflicting",
            "{line:?}: {shown}"
        );
        assert_eq!(
            shown["details"]["input_outcome"]["input_stage"], "not_submitted",
            "{line:?}: {shown}"
        );
    }
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );
}

#[test]
fn look_517_the_looks_values_are_checked_before_anything() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    for (flags, argument, reason) in [
        (&["--look", "--look-edge", "319"][..], "look_edge", "range"),
        (&["--look", "--look-edge", "1281"][..], "look_edge", "range"),
        (
            &["--look", "--look-edge", "abc"][..],
            "look_edge",
            "wrong_type",
        ),
        (
            &["--look", "--still-max-ms", "60001"][..],
            "still_max_ms",
            "range",
        ),
        (&["--look-edge", "960"][..], "look_edge", "look_only"),
    ] {
        for command in PRESSES {
            let mut line = vec!["--json"];
            line.extend_from_slice(command);
            line.extend_from_slice(flags);
            let shown = answered(&line);
            assert_eq!(
                shown["outcome"]["code"], "validation_failed",
                "{line:?}: {shown}"
            );
            assert_eq!(shown["details"]["argument"], argument, "{line:?}: {shown}");
            assert_eq!(shown["details"]["reason"], reason, "{line:?}: {shown}");
        }
    }
    assert!(
        !isolated.runtime.exists(),
        "a refusal reached the Runtime's state root"
    );
}

#[test]
fn look_517_a_press_that_was_not_sent_takes_no_look() {
    let looked = Cell::new(0_u32);
    let refused = CliError::device("the Runtime refused the press");
    let answer = after_press(Err(refused.clone()), || {
        looked.set(looked.get() + 1);
        json!({"path": "never"})
    });
    let error = answer.expect_err("the press's own refusal");
    assert_eq!(error.code, refused.code);
    assert_eq!(error.message, refused.message);
    assert_eq!(looked.get(), 0, "no look of a press that was not sent");

    let answer = after_press(Ok(json!({"status": "sent"})), || {
        looked.set(looked.get() + 1);
        json!({"path": "the image"})
    })
    .expect("the press's answer");
    assert_eq!(looked.get(), 1, "one look of a press that was sent");
    assert_eq!(
        answer,
        json!({"status": "sent", "look": {"path": "the image"}})
    );
}

/// A `width` x `height` frame of noise, which JPEG does not shrink much.
fn noisy(width: u32, height: u32) -> Scene {
    let mut state = 0x2545_f491_u32;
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

#[test]
fn look_517_an_image_over_its_bound_is_encoded_once_more_at_half_its_edge() {
    let scene = noisy(640, 360);
    let whole = image_of(&scene, 960, None).expect("the image");
    assert_eq!((whole.width, whole.height, whole.halved), (640, 360, false));
    assert!(whole.jpeg.starts_with(&[0xff, 0xd8]), "a JPEG");
    let edged = image_of(&scene, 320, None).expect("the image at edge 320");
    assert_eq!((edged.width, edged.height, edged.halved), (320, 180, false));

    let bound = u64::try_from(whole.jpeg.len()).expect("a size") - 1;
    let halved = image_of(&scene, 960, Some(bound)).expect("the image halved");
    assert_eq!(
        (halved.width, halved.height, halved.halved),
        (320, 180, true)
    );
    assert!(
        u64::try_from(halved.jpeg.len()).expect("a size") <= bound,
        "half the edge fits: {} of {bound}",
        halved.jpeg.len()
    );

    let over = image_of(&scene, 960, Some(1)).expect("the image halved, still over");
    assert_eq!((over.width, over.height, over.halved), (320, 180, true));
    assert!(over.jpeg.len() > 1, "still over its bound");

    let fitting = image_of(&scene, 960, Some(bound + 1)).expect("the image");
    assert!(!fitting.halved, "at its bound it is not encoded again");
}

#[test]
fn look_517_the_look_folder_keeps_the_newest_200() {
    let folder = tempfile::tempdir().expect("tempdir");
    let look = folder.path().join("look");
    let mut written = Vec::new();
    for stamp in 1..=205_u64 {
        let path = write_look_file(&look, stamp, &stamp.to_le_bytes()).expect("an image written");
        written.push(path);
    }
    let foreign = [
        "notes.txt",
        "look-123.jpg",
        "look-0000000000001-0123456789abcdef.png",
        "look-0000000000001-0123456789abcdef.jpg.77.part",
    ];
    for name in foreign {
        fs::write(look.join(name), b"not the look's").expect("a foreign file");
    }
    let removed = prune_look_files(&look, KEPT_FILES).expect("pruned");
    assert_eq!(KEPT_FILES, 200);
    assert_eq!(removed, 5);
    for (index, path) in written.iter().enumerate() {
        assert_eq!(
            path.exists(),
            index >= 5,
            "{}: the five oldest go, the 200 newest stay",
            path.display()
        );
    }
    for name in foreign {
        assert_eq!(
            fs::read(look.join(name)).expect("a foreign file stays"),
            b"not the look's",
            "{name}"
        );
    }
    assert_eq!(
        prune_look_files(&look, KEPT_FILES).expect("pruned again"),
        0,
        "nothing more to remove"
    );
}
