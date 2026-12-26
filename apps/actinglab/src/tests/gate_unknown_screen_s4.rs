// SPDX-License-Identifier: AGPL-3.0-only

// The coordinator's rulings of 12-25 on the unknown screen, items 16 and 20
// (`contracts/contained-page-observation.md`, "The offline trial"): `actinglab unknown-screen
// probe`, its command line and the bound of its answer.
// - `us4_the_command_line_is_refused_before_anything_is_read`: without `--scene`, `--root` or the
//   global `--server` `required`, naming the option; `--scene` twice `repeated`; a factor of 999
//   `out_of_range`; an anchor area without a factor `conflicting`; a further word `unknown`; each
//   `validation_failed` while the root and the frame named do not exist. A subcommand it has not is
//   `validation_failed` too.
// - `us4_the_answer_is_cut_from_the_bottom_of_the_screen_to_the_bound`: a frame with nine long texts,
//   one under the other: the line printed is at most the bound, `texts` the first ones from the top
//   with no room for the next, `texts_truncated` true and `texts_total` 9; the verdict and the
//   positions are whole, the template allowance given is answered, and no file is written. Nine
//   short texts are answered whole, `texts_truncated` false.
// - `us3b_the_roots_display_layout_decides_over_the_command_line` (item 45 of the rulings of 12-26 on
//   the unknown screen): over a root without a display-layout.json an inset or an anchor area without a
//   factor is refused as every offline reader refuses it, naming the option, the root absent or not.
//   Over one with a file whose anchors lie on the safe area the inset is taken, and a factor and an
//   anchor area are refused, naming theirs.
// A synthetic `neutral` game root (gate_373_navt's, 16x9) whose feature package reads the whole frame,
// a fake OCR provider and a green frame, on which no page of its list is recognised. No Runtime, no
// model, no clock: temporary files.

use super::*;
use crate::cli_module::own_line;
use crate::standard_pack_cli::gate_373_navt::{FEATURES, HOME_TO_SHOP, game_root};
use crate::unknown_screen_cli::{ANSWER_MAX_BYTES, probe};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::LabOcr;
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderDetection, OcrProviderRequest,
    OcrProviderResult, OcrProviderTextBlock, PackRect, VisionProvider, VisionProviderError,
    VisionProviderErrorCode,
};
use std::path::PathBuf;

/// The texts of the frame, one a row.
const ROWS: i32 = 9;

/// The fake OCR provider: a text on every row of the frame, `length` letters and the row's number.
#[derive(Debug)]
struct Rows {
    length: usize,
}

impl Rows {
    fn text(&self, row: i32) -> String {
        format!("{}{row}", "a".repeat(self.length))
    }
}

impl VisionProvider for Rows {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(no_classifier())
    }

    fn read_text(
        &self,
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        // From the bottom row up, so that the order answered is the evaluation's.
        let blocks = (0..ROWS)
            .rev()
            .map(|row| OcrProviderTextBlock {
                text: self.text(row),
                rect: PackRect {
                    x: 0,
                    y: row,
                    width: 8,
                    height: 1,
                },
                confidence: Some(0.9),
            })
            .collect::<Vec<_>>();
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: String::new(),
            blocks,
            confidence: Some(0.9),
            detection: Some(OcrProviderDetection {
                detected: 9,
                limit: 32,
                served: None,
            }),
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(no_classifier())
    }
}

fn no_classifier() -> VisionProviderError {
    VisionProviderError::new(
        VisionProviderErrorCode::Unavailable,
        "no classifier in this fixture",
    )
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("a fixture file")).expect("fixture JSON")
}

fn write_json(path: &Path, value: &Value) {
    fs::write(
        path,
        serde_json::to_vec_pretty(value).expect("fixture JSON"),
    )
    .expect("a fixture file");
}

/// The game root with an `unknown_screen`, its feature package reading the whole frame, and the
/// saved frame, a green one but for its last pixel (one of one colour alone would be no screen).
fn fixture(temp: &TempDir) -> (PathBuf, PathBuf) {
    let root = game_root(temp, HOME_TO_SHOP);
    let task = root
        .join(FEATURES)
        .join("resources/operations/task/task.json");
    let mut declared = read_json(&task);
    declared["ocr_targets"] = json!([{
        "id": "unknown/text", "region": {"mode": "full_frame"}, "languages": ["en"],
        "timeout_ms": 1000, "match_mode": "exact", "expected": ["close-a"],
        "case_sensitive": false, "minimum_confidence": 0.5,
        "model_ref": "neutral-ocr-model", "model_sha256": "a".repeat(64),
        "locate": {"normalize": "identity_v1", "blocks": "detect", "line_merge": {"gap_factor": 1}}
    }]);
    write_json(&task, &declared);
    write_json(
        &root.join("interrupts.json"),
        &json!({
            "schema_version": "actingcommand.interrupts.v1",
            "game": "neutral",
            "interrupts": [],
            "unknown_screen": {
                "text_target": "unknown/text",
                "close_words": ["close-a"],
                "choice_words": ["choice-a"],
                "icon_targets": [],
                "positions": [{"id": "blank", "x": 0, "y": 6, "width": 2, "height": 2}],
                "back_key": false,
                "settle_ms": 3000,
                "after_press_ms": 500,
                "max_presses": 8,
                "max_ms": 60_000
            }
        }),
    );
    let scene = temp.path().join("frame.png");
    let pixels = [[0, 255, 0].repeat(16 * 9 - 1), vec![0; 3]].concat();
    let png = Frame::from_pixels(
        16,
        9,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("a fixture frame")
    .encode_png_fast()
    .expect("its PNG");
    fs::write(&scene, png).expect("the saved frame");
    (root, scene)
}

#[test]
fn us4_the_command_line_is_refused_before_anything_is_read() {
    let _guard = env_lock();
    let _app_env = set_isolated_app_env();
    set_missing_config_env();
    let temp = TempDir::new().unwrap();
    let absent = temp.path().join("absent").display().to_string();
    let (scene, root, server) = (
        ["--scene", absent.as_str()],
        ["--root", absent.as_str()],
        ["--server", "test"],
    );
    let whole = [scene, root, server].concat();
    let and = |more: &[&'static str]| [whole.as_slice(), more].concat();
    for (line, argument, problem) in [
        ([root, server].concat(), "--scene", "required"),
        ([scene, server].concat(), "--root", "required"),
        ([scene, root].concat(), "--server", "required"),
        ([scene, root, server, scene].concat(), "--scene", "repeated"),
        (
            and(&["--factor-milli", "999"]),
            "--factor-milli",
            "out_of_range",
        ),
        (
            and(&["--anchor-area", "safe_area"]),
            "--anchor-area",
            "conflicting",
        ),
        (and(&["further"]), "further", "unknown"),
    ] {
        let words = ["--json", "unknown-screen", "probe"].into_iter();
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
    let result = run_cli(["--json", "unknown-screen", "other"], true);
    let error = result.envelope.error.as_ref().expect("a refusal");
    assert_eq!(error.code, "validation_failed");
}

#[test]
fn us3b_the_roots_display_layout_decides_over_the_command_line() {
    let temp = TempDir::new().unwrap();
    let (root, scene) = fixture(&temp);
    let global = GlobalOptions {
        server: Some("test".to_owned()),
        ..GlobalOptions::default()
    };
    let ocr = LabOcr::with_provider(Arc::new(Rows { length: 4 }));
    let tried = |root: &Path, options: &[&str]| {
        let named = [
            "--scene",
            scene.to_str().unwrap(),
            "--root",
            root.to_str().unwrap(),
        ];
        let args = [&named[..], options]
            .concat()
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        probe(&global, &args, || &ocr)
    };
    let refused = |root: &Path, options: &[&str]| {
        let error = tried(root, options).expect_err("a refusal");
        assert_eq!(error.code, "validation_failed", "{options:?}");
        let details = error.details.expect("the argument");
        assert_eq!(details["argument_problem"], "conflicting", "{options:?}");
        (details["argument"].clone(), error.message)
    };
    let inset = ["--inset-left-px", "2"];
    let area = ["--anchor-area", "screen"];
    let absent = temp.path().join("absent");
    for options in [&inset, &area] {
        let (argument, message) = refused(&root, options);
        assert_eq!(argument, options[0]);
        assert_eq!(refused(&absent, options), (argument, message));
    }

    let layout = |area: &str| {
        write_json(
            &root.join("display-layout.json"),
            &json!({
                "schema_version": "actingcommand.display-layout.v1",
                "game": "neutral",
                "scale": {"by": "height", "area": "screen"},
                "anchor_area": area,
                "correction": {"radius_px": 0}
            }),
        );
    };
    layout("safe_area");
    let answer =
        tried(&root, &inset).unwrap_or_else(|error| panic!("{}: {}", error.code, error.message));
    assert_eq!(answer["root_display"]["anchor_area"], "safe_area");
    assert_eq!(answer["root_display"]["insets"]["left"], 2);
    for options in [&["--factor-milli", "1000"], &area] {
        let (argument, message) = refused(&root, options);
        assert_eq!(argument, options[0]);
        assert!(message.contains("display-layout.json"), "{message}");
    }
    layout("screen");
    let (argument, message) = refused(&root, &inset);
    assert_eq!(argument, inset[0]);
    assert!(message.contains("display-layout.json"), "{message}");
    assert!(tried(&root, &[]).is_ok(), "the root's own rule alone");
}

#[test]
fn us4_the_answer_is_cut_from_the_bottom_of_the_screen_to_the_bound() {
    let temp = TempDir::new().unwrap();
    let (root, scene) = fixture(&temp);
    let global = GlobalOptions {
        server: Some("test".to_owned()),
        ..GlobalOptions::default()
    };
    let args = [
        "--scene",
        scene.to_str().unwrap(),
        "--root",
        root.to_str().unwrap(),
        "--template-allowance-milli",
        "30",
    ]
    .map(str::to_owned);
    let answered = |length: usize| {
        let ocr = LabOcr::with_provider(Arc::new(Rows { length }));
        probe(&global, &args, || &ocr)
            .unwrap_or_else(|error| panic!("{}: {}", error.code, error.message))
    };
    let printed = |answer: &Value| {
        own_line::success("unknown-screen probe", answer.clone())
            .line
            .expect("the line")
            .to_string()
            .len()
    };

    let long = Rows { length: 3_000 };
    let answer = answered(long.length);
    let bytes = printed(&answer);
    assert!(bytes <= ANSWER_MAX_BYTES, "{bytes}");
    let texts = answer["texts"].as_array().expect("texts");
    assert!(!texts.is_empty() && texts.len() < 9, "{}", texts.len());
    for (row, text) in (0..ROWS).zip(texts) {
        assert_eq!(text["text"], long.text(row));
        assert_eq!(text["rect"]["y"], row);
    }
    assert!(
        bytes + texts[0].to_string().len() >= ANSWER_MAX_BYTES,
        "no room for the next: {bytes}"
    );
    assert_eq!(answer["texts_total"], 9);
    assert_eq!(answer["texts_truncated"], true);
    assert_eq!(answer["verdict"], "positions");
    assert_eq!(answer["positions"][0]["device"], json!({"x": 1, "y": 7}));
    assert_eq!(answer["template_allowance_milli"], 30);

    let answer = answered(4);
    assert_eq!(answer["texts"].as_array().map(Vec::len), Some(9));
    assert_eq!(answer["texts_total"], 9);
    assert_eq!(answer["texts_truncated"], false);

    let mut names = fs::read_dir(temp.path())
        .expect("the directory")
        .map(|entry| entry.expect("an entry").file_name())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, ["frame.png", "packages"], "nothing is written");
}
