// SPDX-License-Identifier: AGPL-3.0-only

// #517 LOOK (contracts/lab-two-entries.md §9.3, "A look"; contracts/lab-operations.json, the rows
// `tap`, `swipe` and `long-tap`): a press and the screen after it, with a small JPEG of the screen.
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
//   as `look`, taken once, with the pins of the frames it was sent on. Fix round 1 (G2): a press
//   that was not sent but was to be sent on a frame says what became of that frame's pin in
//   `details.look`, the warning `look_frame_pin_kept` with `pins_kept` when it is kept.
// - `look_517_a_look_that_failed_says_what_became_of_its_pins` (fix round 1, G1): a look that
//   could not be taken answers `{failure, frames_released, warnings}`, and with a pin kept
//   `pins_kept` and the warning `look_frame_pin_kept`.
// - `look_517_an_image_over_its_bound_is_encoded_once_more_at_half_its_edge` (test 5, actinglab's
//   half): a 640x360 frame's image at edge 960 keeps the frame's size; at edge 320 it is 320x180;
//   over a bound one byte under its size it is encoded once more at half its long edge (320x180,
//   `halved`, within the bound); over a bound of one byte it is halved and still over it, which the
//   MCP server then does not attach.
// - `look_517_the_look_folder_keeps_the_newest_200` (test 7): 205 images written into the look
//   folder, then pruned to 200: the five oldest are gone, the 200 newest stay, and every file the
//   look did not write (another name, a partial file, a PNG) is left as it was.
// - `look_517_a_file_that_cannot_be_removed_stops_no_pruning` (fix round 1, G4): of the five
//   oldest, one cannot be removed and one another process removed first: the other four are gone,
//   the one stays, and the pruning counts four removed, one not removed, its failure kept.
// #517 LOOK-2 (the row `look`: the look of an instance with no press). Its test 1 runs on a sealed
// Runtime host, beside LOOK's pin test: `runtime_capture_backend::tests::
// look2_517_one_frame_at_once_is_answered_and_its_pin_released`.
// - `look2_517_with_still_ms_the_screen_is_taken_until_still` (test 2): through made-up captures
//   and a clock that moves only by its waits, `look --still-ms 300`: one other screen, the same
//   screen three times: no wait but the zero one before the first capture (no press), one every
//   200 ms, still at the fourth (`still` true, `waited_ms` 600), every capture's pin released
//   (`frames_released` 4), no `after_ms` in the block; its JPEG in the look folder, whose 200 older
//   files lose their oldest (M5). Screens that never settle: 1 + 3000 / 200 = 16 captures,
//   `still` false, `waited_ms` 3000, `after_not_still`, 16 pins released.
// - `look2_517_a_capture_that_failed_after_its_commit_says_what_became_of_its_pin` (test 3): the
//   one capture of `look` failed after the Runtime committed its frame: the operation's failure is
//   the capture's own (`device_error`), `details.look` saying its pin was released, or kept with
//   why and `look_frame_pin_kept`; a capture that committed nothing fails with its error as it is;
//   no image of a look that failed. With `--still-ms`, a later capture that failed so ends the
//   loop: the look stands (`unfinished`, `stopped_by`), its pins said (2 released, 1 kept).
// - `look2_517_the_values_of_look_are_checked_before_anything` (test 4): `--look-edge` 319, 1281
//   and `abc`, `--still-ms` 5001, `--interval-ms` 19 and `--still-max-ms` 60001 beside
//   `--still-ms` are `validation_failed` (`range`, `wrong_type`); `--interval-ms` or
//   `--still-max-ms` without `--still-ms` is `still_only`; `--after-ms`, `--look`, `--record` and a
//   positional instance are refused by its read list (`unknown`); a dry run is
//   `dry_run_unsupported`; each before any Runtime connection.
// No Runtime, no device: an isolated environment whose Runtime state root does not exist, and
// temporary folders.

use super::env_lock;
use super::gate_434_lab5b4::{Isolated, printed};
use crate::look::{
    KEPT_FILES, LOOK_READS, LookPins, LookRequest, LookShot, LookSource, Pruned, after_press,
    failure, image_of, look_once, prune_look_files, prune_look_files_by, write_look_file,
};
use crate::{CliError, FlagArgs};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::{AttachFrameRequest, CapturedFrame};
use actingcommand_recognition::Scene;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::VecDeque;
use std::fs;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::Duration;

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

/// Pins of which `released` were released and `kept` kept, each kept one for the reason `why`.
fn pins(released: u32, kept: &[&str]) -> LookPins {
    let mut pins = LookPins::default();
    for _ in 0..released {
        pins.note(Some(Ok(())));
    }
    for why in kept {
        pins.note(Some(Err((*why).to_owned())));
    }
    pins.note(None);
    pins
}

#[test]
fn look_517_a_press_that_was_not_sent_takes_no_look() {
    let looked = Cell::new(0_u32);
    let refused = CliError::device("the Runtime refused the press")
        .with_details(json!({"input_outcome": {"input_stage": "not_submitted"}}));
    let answer = after_press(Err(refused.clone()), LookPins::default(), |_| {
        looked.set(looked.get() + 1);
        json!({"path": "never"})
    });
    let error = answer.expect_err("the press's own refusal");
    assert_eq!(error.code, refused.code);
    assert_eq!(error.message, refused.message);
    assert_eq!(error.details, refused.details, "as without --look");
    assert_eq!(looked.get(), 0, "no look of a press that was not sent");

    // Fix round 1 (G2): the frame it was to be sent on keeps its pin, which its failure says.
    let answer = after_press(
        Err(refused.clone()),
        pins(0, &["the Runtime did not release it"]),
        |_| {
            looked.set(looked.get() + 1);
            json!({"path": "never"})
        },
    );
    let error = answer.expect_err("the press's own refusal");
    assert_eq!(error.code, refused.code);
    assert_eq!(looked.get(), 0, "no look of a press that was not sent");
    let details = error.details.expect("its details");
    assert_eq!(
        details["input_outcome"]["input_stage"], "not_submitted",
        "{details}"
    );
    assert_eq!(
        details["look"],
        json!({
            "frames_released": 0,
            "pins_kept": ["the Runtime did not release it"],
            "warnings": ["look_frame_pin_kept"]
        }),
        "{details}"
    );

    let answer = after_press(Ok(json!({"status": "sent"})), pins(1, &[]), |pins| {
        looked.set(looked.get() + 1);
        assert_eq!(
            pins,
            self::pins(1, &[]),
            "the press's frame's pin, released"
        );
        json!({"path": "the image"})
    })
    .expect("the press's answer");
    assert_eq!(looked.get(), 1, "one look of a press that was sent");
    assert_eq!(
        answer,
        json!({"status": "sent", "look": {"path": "the image"}})
    );
}

#[test]
fn look_517_a_look_that_failed_says_what_became_of_its_pins() {
    let error = CliError::device("the Runtime's capture failed");
    assert_eq!(
        failure(&error, &pins(2, &[])),
        json!({
            "failure": {"code": error.code, "message": error.message},
            "frames_released": 2,
            "warnings": []
        })
    );
    let why = "the observation's records hold 0 pins of its frame, not one";
    assert_eq!(
        failure(&error, &pins(1, &[why])),
        json!({
            "failure": {"code": error.code, "message": error.message},
            "frames_released": 1,
            "pins_kept": [why],
            "warnings": ["look_frame_pin_kept"]
        })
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
    let pruned = prune_look_files(&look, KEPT_FILES).expect("pruned");
    assert_eq!(KEPT_FILES, 200);
    assert_eq!(
        pruned,
        Pruned {
            removed: 5,
            not_removed: 0,
            first_failure: None
        }
    );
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
        Pruned::default(),
        "nothing more to remove"
    );
}

#[test]
fn look_517_a_file_that_cannot_be_removed_stops_no_pruning() {
    let folder = tempfile::tempdir().expect("tempdir");
    let look = folder.path().join("look");
    let mut written = Vec::new();
    for stamp in 1..=205_u64 {
        let path = write_look_file(&look, stamp, &stamp.to_le_bytes()).expect("an image written");
        written.push(path);
    }
    // The second oldest cannot be removed (held open elsewhere); the third another process
    // removed first.
    let (locked, raced) = (written[1].clone(), written[2].clone());
    let mut tried = Vec::new();
    let pruned = prune_look_files_by(&look, KEPT_FILES, |path: &Path| {
        tried.push(path.to_path_buf());
        if path == locked {
            return Err(Error::new(ErrorKind::PermissionDenied, "held open"));
        }
        fs::remove_file(path)?;
        if path == raced {
            return Err(Error::new(ErrorKind::NotFound, "removed by another"));
        }
        Ok(())
    })
    .expect("pruned");
    assert_eq!(tried, written[..5], "the five oldest tried, in order");
    assert_eq!(pruned.removed, 4, "{pruned:?}");
    assert_eq!(pruned.not_removed, 1, "{pruned:?}");
    let first = pruned.first_failure.expect("the failure kept");
    assert!(first.contains("held open"), "{first}");
    for (index, path) in written.iter().enumerate() {
        assert_eq!(
            path.exists(),
            index == 1 || index >= 5,
            "{}: the four others of the five oldest go",
            path.display()
        );
    }
}

/// #517 LOOK-2: the synthetic screens of the made-up captures, 160x90 and of one colour; two that
/// differ by the frame-change measure.
const WIDTH: u32 = 160;
const HEIGHT: u32 = 90;
const FIRST: [u8; 3] = [200, 40, 40];
const SETTLED: [u8; 3] = [40, 200, 40];

/// The PNG of a screen of one colour.
fn screen(color: [u8; 3]) -> Vec<u8> {
    let pixels = (0..WIDTH * HEIGHT).flat_map(|_| color).collect::<Vec<_>>();
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a frame")
    .encode_png_fast()
    .expect("its PNG")
}

/// A capture of a screen of `color`, its frame's Lab pin released.
fn shot(color: [u8; 3]) -> LookShot {
    LookShot {
        taken: Ok(CapturedFrame {
            frame: AttachFrameRequest {
                png: screen(color),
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

/// A capture that failed, `pin` what became of the pin of the frame it committed (`None`: it
/// committed none).
fn failed(pin: Option<Result<(), String>>) -> LookShot {
    LookShot {
        taken: Err(CliError::device(
            "the made-up Runtime's frame could not be read back",
        )),
        pin,
    }
}

/// A look's made-up captures and the caller's clock: the shots its captures answer, in order, and
/// the clock, which moves only by the waits it is asked for, each kept in milliseconds.
struct Shots {
    shots: VecDeque<LookShot>,
    now: Duration,
    waits: Vec<u128>,
}

impl Shots {
    fn of(shots: Vec<LookShot>) -> Self {
        Self {
            shots: shots.into(),
            now: Duration::ZERO,
            waits: Vec::new(),
        }
    }
}

impl LookSource for Shots {
    fn shot(&mut self) -> LookShot {
        self.shots
            .pop_front()
            .expect("a capture the test did not script")
    }

    fn wait(&mut self, duration: Duration) {
        self.now += duration;
        self.waits.push(duration.as_millis());
    }

    fn elapsed(&mut self) -> Duration {
        self.now
    }
}

/// The look `look`'s command line `flags` asks for, read as `look` reads it.
fn look_request(flags: &[&str]) -> LookRequest {
    let words = flags
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let parsed = FlagArgs::parse_reading(&words, &LOOK_READS).expect("look's flags");
    LookRequest::of_look(&parsed).expect("look's values")
}

#[test]
fn look2_517_with_still_ms_the_screen_is_taken_until_still() {
    let folder = tempfile::tempdir().expect("tempdir");
    let directory = folder.path().join("look");
    // M5: the folder already holds 200 images the look wrote; the oldest of them goes.
    let mut older = Vec::new();
    for stamp in 1..=200_u64 {
        let path =
            write_look_file(&directory, stamp, &stamp.to_le_bytes()).expect("an older image");
        older.push(path);
    }
    let request = look_request(&["--still-ms", "300"]);
    assert_eq!(request.after.after_ms, 0, "no press, no wait before it");

    let mut shots = Shots::of(vec![
        shot(FIRST),
        shot(SETTLED),
        shot(SETTLED),
        shot(SETTLED),
    ]);
    let look = look_once(&mut shots, &request, || Ok(directory.clone())).expect("the look");
    // The captures start at 0, 200, 400 and 600; the settled screen's run begins at 200 and is
    // 400 ms old at 600: still.
    assert_eq!(shots.waits, [0, 200, 200, 200]);
    assert!(shots.shots.is_empty(), "every scripted capture was taken");
    assert_eq!(look["still"], true, "{look}");
    assert_eq!(look["captures"], 4, "{look}");
    assert_eq!(look["waited_ms"], 600, "{look}");
    assert_eq!(look["interval_ms"], 200, "{look}");
    assert_eq!(look["still_ms"], 300, "{look}");
    assert_eq!(look["still_max_ms"], 3000, "{look}");
    assert!(
        look.get("after_ms").is_none(),
        "no press, no after_ms: {look}"
    );
    assert_eq!(look["frames_released"], 4, "every capture's pin: {look}");
    assert!(look.get("pins_kept").is_none(), "{look}");
    assert_eq!(look["warnings"], json!([]), "{look}");
    // A frame smaller than the edge keeps its size.
    assert_eq!(look["width"], WIDTH, "{look}");
    assert_eq!(look["device_width"], WIDTH, "{look}");
    assert_eq!(look["halved"], false, "{look}");
    let path = PathBuf::from(look["path"].as_str().expect("the image's path"));
    assert_eq!(path.parent(), Some(directory.as_path()), "{look}");
    let image = fs::read(path).expect("the image");
    assert!(image.starts_with(&[0xff, 0xd8]), "a JPEG");
    assert_eq!(look["bytes"], image.len(), "{look}");
    assert!(!older[0].exists(), "the oldest image went");
    assert!(
        older[1..].iter().all(|kept| kept.exists()),
        "the 199 others stay"
    );
    assert_eq!(
        fs::read_dir(&directory).expect("the look folder").count(),
        KEPT_FILES,
        "the folder keeps the newest 200"
    );

    // Screens that never settle: taken to the bound, warned, every pin released.
    let captures = 1 + 3_000 / 200;
    let mut shots = Shots::of(
        (0..captures)
            .map(|index| shot(if index % 2 == 0 { FIRST } else { SETTLED }))
            .collect(),
    );
    let look = look_once(&mut shots, &request, || Ok(directory.clone())).expect("the look");
    assert!(shots.shots.is_empty(), "every scripted capture was taken");
    assert_eq!(look["still"], false, "{look}");
    assert_eq!(look["captures"], 16, "{look}");
    assert_eq!(look["waited_ms"], 3000, "{look}");
    assert_eq!(look["frames_released"], 16, "{look}");
    assert_eq!(look["warnings"], json!(["after_not_still"]), "{look}");
}

#[test]
fn look2_517_a_capture_that_failed_after_its_commit_says_what_became_of_its_pin() {
    let folder = tempfile::tempdir().expect("tempdir");
    let directory = folder.path().join("look");
    let once = look_request(&[]);
    assert_eq!(
        (once.after.after_ms, once.after.still_ms),
        (0, Some(0)),
        "one capture at once, untested"
    );

    // Committed, its frame not read back, its pin found and released: said in the failure.
    let mut shots = Shots::of(vec![failed(Some(Ok(())))]);
    let error =
        look_once(&mut shots, &once, || Ok(directory.clone())).expect_err("the capture's failure");
    assert_eq!(error.code, "device_error", "{}", error.message);
    let details = error.details.expect("its details");
    assert_eq!(
        details["look"],
        json!({"frames_released": 1, "warnings": []}),
        "{details}"
    );

    // Its pin could not be released: kept, why, and the warning.
    let why = "the observation was committed but its records could not be read again";
    let mut shots = Shots::of(vec![failed(Some(Err(why.to_owned())))]);
    let error =
        look_once(&mut shots, &once, || Ok(directory.clone())).expect_err("the capture's failure");
    assert_eq!(error.code, "device_error", "{}", error.message);
    let details = error.details.expect("its details");
    assert_eq!(
        details["look"],
        json!({"frames_released": 0, "pins_kept": [why], "warnings": ["look_frame_pin_kept"]}),
        "{details}"
    );

    // A capture that committed nothing pinned nothing: its error as it is.
    let mut shots = Shots::of(vec![failed(None)]);
    let error =
        look_once(&mut shots, &once, || Ok(directory.clone())).expect_err("the capture's failure");
    assert_eq!(error.code, "device_error", "{}", error.message);
    assert!(error.details.is_none(), "{:?}", error.details);
    assert!(!directory.exists(), "no image of a look that failed");

    // Until still, a later capture that failed after its commit ends the loop; the look stands.
    let until_still = look_request(&["--still-ms", "300"]);
    let mut shots = Shots::of(vec![
        shot(FIRST),
        shot(SETTLED),
        failed(Some(Err(why.to_owned()))),
    ]);
    let look = look_once(&mut shots, &until_still, || Ok(directory.clone())).expect("the look");
    assert_eq!(look["unfinished"], true, "{look}");
    assert_eq!(look["stopped_by"]["code"], "device_error", "{look}");
    assert_eq!(look["captures"], 2, "{look}");
    assert!(look["still"].is_null(), "{look}");
    assert_eq!(look["frames_released"], 2, "{look}");
    assert_eq!(look["pins_kept"], json!([why]), "{look}");
    assert_eq!(look["warnings"], json!(["look_frame_pin_kept"]), "{look}");
}

#[test]
fn look2_517_the_values_of_look_are_checked_before_anything() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    for (flags, argument, reason) in [
        (&["--look-edge", "319"][..], "look_edge", "range"),
        (&["--look-edge", "1281"][..], "look_edge", "range"),
        (&["--look-edge", "abc"][..], "look_edge", "wrong_type"),
        (&["--still-ms", "5001"][..], "still_ms", "range"),
        (
            &["--still-ms", "300", "--interval-ms", "19"][..],
            "interval_ms",
            "range",
        ),
        (
            &["--still-ms", "300", "--still-max-ms", "60001"][..],
            "still_max_ms",
            "range",
        ),
        (&["--interval-ms", "100"][..], "interval_ms", "still_only"),
        (
            &["--still-max-ms", "1000"][..],
            "still_max_ms",
            "still_only",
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
    // What `look` does not read: refused by its read list, the word named.
    for (flags, word) in [
        (&["--after-ms", "100"][..], "--after-ms"),
        (&["--look"][..], "--look"),
        (&["--record"][..], "--record"),
        (&["neutral.a"][..], "neutral.a"),
    ] {
        let mut line = vec!["--json", "look"];
        line.extend_from_slice(flags);
        let shown = answered(&line);
        assert_eq!(
            shown["outcome"]["code"], "validation_failed",
            "{line:?}: {shown}"
        );
        assert_eq!(
            shown["details"],
            json!({"argument": word, "argument_problem": "unknown"}),
            "{line:?}: {shown}"
        );
    }
    // A dry run: refused once the values are read, before anything is read or sent.
    let line = ["--json", "--dry-run", "look", "--instance", "neutral.a"];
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
