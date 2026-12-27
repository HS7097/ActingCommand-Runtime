// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522, since 0.12.198 (`contracts/display-adapter.md` section 15, "What a failure
//! measured"): a run whose calibration found its factor and did not recognise the declared page
//! names the target that kept it from being recognised, why, and its score or confidence, never
//! what was read; a provider that fails is no unrecognised page.
//!
//! The device and the host are #522 C3's (`gate_522_c3`), on its game root, whose feature package
//! compares by `ccoeff_normed` here and asks one target more of `home` beside its colour. The
//! frames are 320x144, a scale frame of 160x72 drawn twice as large, so the first factor of the
//! sweep, 2000, brings it back pixel for pixel: the page's colour in the first corner, C3's marks
//! where a factor of 2 puts them, and at (26, 4) the texture of #392 RM-1's host gate
//! (`gate_392_rm1`) as a resampled frame softens it. The template `grain` is the texture as it is,
//! at a threshold of 0.75: worked out off the repository it scores 0.6109 there and 0.8997 when
//! both sides are smoothed. `caption` is a text at a fixed place, `hung` one beside `grain`.

use super::gate_392_da2a::{HOME, TERMINAL, package_at};
use super::gate_392_da2b_b::{configure_key, failed_terminals};
use super::gate_392_da3::InputRun;
use super::gate_392_rm1::{SIDE, SOFTENED, SWITCH, template_png};
use super::gate_522_c3::{FEATURES, Fixture, cell, root, write_json};
use super::*;
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};

const FRAME: (u32, u32) = (320, 144);
const GRAIN_AT: (usize, usize) = (26, 4);
const GRAIN_SCORE: u32 = 610;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The text the package expects, and another one a screen could show.
const EXPECTED: &str = "expected caption";
const OTHER: &str = "somebody's own words";

/// What the fake provider answers to every read.
#[derive(Debug, Clone, Copy)]
enum Answer {
    Reads(&'static str, Option<f32>),
    Fails(VisionProviderErrorCode),
}

#[derive(Debug)]
struct Reader {
    answer: Answer,
    reads: AtomicUsize,
}

fn no_nn_model() -> VisionProviderError {
    VisionProviderError::new(
        VisionProviderErrorCode::Unavailable,
        "no NN model in this fixture",
    )
}

impl VisionProvider for Reader {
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
        Err(no_nn_model())
    }

    fn read_text(
        &self,
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        self.reads.fetch_add(1, Ordering::AcqRel);
        match self.answer {
            Answer::Reads(text, confidence) => Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.to_owned(),
                blocks: Vec::new(),
                confidence,
                detection: None,
            }),
            Answer::Fails(code) => Err(VisionProviderError::new(code, "the fixture's read fails")),
        }
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(no_nn_model())
    }
}

/// C3's game root whose `home` asks `target` too.
fn asking(target: &'static str) -> impl FnOnce(&TempDir) -> PathBuf {
    move |temp| {
        let packages = root(temp);
        let directory = packages
            .join("neutral")
            .join(FEATURES)
            .join("resources/operations/task");
        fs::write(directory.join("assets/grain.png"), template_png()).expect("the grain");
        let path = directory.join("task.json");
        let mut task: Value =
            serde_json::from_slice(&fs::read(&path).expect("C3's task")).expect("task JSON");
        task["defaults"]["match_metric"] = json!("ccoeff_normed");
        task["verify_templates"]
            .as_array_mut()
            .expect("C3's marks")
            .push(json!({
                "id": "grain", "template": "assets/grain.png", "threshold": 0.75,
                "region": {"mode": "rect",
                           "rect": {"x": 22, "y": 0, "width": 20, "height": 18}}
            }));
        let region = match target {
            "caption" => Some(json!({
                "mode": "rect", "rect": {"x": 22, "y": 20, "width": 20, "height": 8}
            })),
            "hung" => Some(json!({
                "mode": "template_relative", "anchor_target_id": "grain",
                "offset": {"x": 0, "y": 12}, "width": 20, "height": 8
            })),
            _ => None,
        };
        if let Some(region) = region {
            task["ocr_targets"] = json!([{
                "id": target, "region": region, "languages": ["en"], "timeout_ms": 1000,
                "match_mode": "exact", "expected": [EXPECTED], "case_sensitive": false,
                "minimum_confidence": 0.5, "model_ref": "neutral-ocr-model",
                "model_sha256": MODEL_SHA256
            }]);
        }
        task["page_rules"]["home"]["required"] = json!(["home_light", target]);
        write_json(&path, task);
        packages
    }
}

/// The module header's frame, which shows `home` until the first input.
fn drawn(inputs: usize) -> Vec<(usize, [u8; 3])> {
    let within =
        |at: usize, from: usize, side: usize| at.checked_sub(from).filter(|off| *off < side);
    let shown = |x: usize, y: usize| {
        if x < 2 && y < 2 {
            return if inputs == 0 { HOME } else { TERMINAL };
        }
        let mark = [(8, 8), (140, 52)]
            .into_iter()
            .enumerate()
            .find_map(|(mark, (left, top))| {
                Some(cell(mark, within(x, left, 12)?, within(y, top, 12)?))
            });
        let grain = || {
            let column = within(x, GRAIN_AT.0, SIDE)?;
            let row = within(y, GRAIN_AT.1, SIDE)?;
            Some([SOFTENED[row * SIDE + column]; 3])
        };
        mark.or_else(grain).unwrap_or([128; 3])
    };
    (0..FRAME.1 as usize)
        .flat_map(|y| (0..FRAME.0 as usize).map(move |x| (x, y)))
        .map(|(x, y)| shown(x / 2, y / 2))
        .enumerate()
        .collect()
}

fn run(fixture: &Fixture) -> InputRun {
    fixture.run_drawn(FRAME, &package_at(128, 72), |_, inputs| drawn(inputs))
}

/// The outcome of a run that failed without an input or a fact, as its receipt and its one failure
/// record both name it.
#[track_caller]
fn failed(fixture: &Fixture, run: &InputRun) -> [Outcome; 2] {
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Failed,
        "{:?}",
        run.receipt
    );
    fixture.assert_no_input_or_write(run);
    let records = failed_terminals(&fixture.host);
    let [recorded] = records.as_slice() else {
        panic!("one failure record: {records:?}")
    };
    [run.receipt.outcome().clone(), recorded.clone()]
}

/// `outcome` is `calibration_unverified` with no page recognised, and names `target`, `problem` and
/// `score`.
#[track_caller]
fn assert_unmet(outcome: &Outcome, target: &str, problem: &str, score: Option<u32>) {
    let value = |key: &str| outcome.value(key).cloned();
    assert_eq!(
        outcome.code().as_str(),
        "display_map_unresolved",
        "{outcome:?}"
    );
    assert_eq!(
        value("display_problem"),
        Some(json!("calibration_unverified")),
        "{outcome:?}"
    );
    assert_eq!(value("page_id"), Some(json!("home")), "{outcome:?}");
    assert_eq!(value("page_ids"), Some(json!([])), "{outcome:?}");
    assert_eq!(value("unmet_target_id"), Some(json!(target)), "{outcome:?}");
    assert_eq!(
        value("unmet_target_problem"),
        Some(json!(problem)),
        "{outcome:?}"
    );
    assert_eq!(
        value("unmet_target_score_milli"),
        score.map(|score| json!(score)),
        "{outcome:?}"
    );
}

/// The Runtime as it ships compares the template once: the run fails and names it with its score.
/// With the switch on it compares a second time, recognises the page and stores its factor. The
/// layout probe answers the same frame alike either way
/// (`c4_the_page_check_judges_as_the_runtime_ships_and_as_its_switch_says`).
#[test]
fn unmet_a_template_is_named_with_its_score_unless_the_runs_switch_has_it_found() {
    let fixture = Fixture::on_root(asking("grain"));
    let first = run(&fixture);
    for outcome in failed(&fixture, &first) {
        assert_unmet(
            &outcome,
            "grain",
            "template_below_threshold",
            Some(GRAIN_SCORE),
        );
    }
    fixture.host.close().expect("close");

    let fixture = Fixture::on_root(asking("grain"));
    let configured = configure_key(&fixture.host, SWITCH, json!(true));
    assert_eq!(
        configured.state(),
        RuntimeReceiptState::Completed,
        "{configured:?}"
    );
    let found = run(&fixture);
    assert_eq!(
        found.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        found.receipt
    );
    assert_eq!(fixture.written().len(), 1);
    fixture.host.close().expect("close");
}

/// A text that did not pass is told by its word: the template it hangs on was not found, so
/// nothing was read, and the score is the template's; the read gave nothing; it gave another text;
/// it gave the expected one with less than the least confidence. Neither the other text nor the
/// expected one is anywhere in the outcome, on the receipt or on the record.
#[test]
fn unmet_a_text_is_told_by_its_word_and_confidence_and_never_by_what_was_read() {
    for (target, answer, problem, score, reads) in [
        (
            "hung",
            Answer::Reads(OTHER, Some(0.75)),
            "anchor_not_matched",
            Some(GRAIN_SCORE),
            0,
        ),
        ("caption", Answer::Reads("", None), "text_not_read", None, 1),
        (
            "caption",
            Answer::Reads(OTHER, Some(0.75)),
            "text_mismatch",
            Some(750),
            1,
        ),
        (
            "caption",
            Answer::Reads(EXPECTED, Some(0.25)),
            "low_confidence",
            Some(250),
            1,
        ),
    ] {
        let reader = Arc::new(Reader {
            answer,
            reads: AtomicUsize::new(0),
        });
        let fixture = Fixture::on_root_read_by(asking(target), reader.clone());
        let run = run(&fixture);
        for outcome in failed(&fixture, &run) {
            assert_unmet(&outcome, target, problem, score);
            let told = serde_json::to_string(&outcome).expect("the outcome's JSON");
            for text in [OTHER, EXPECTED] {
                assert!(!told.contains(text), "{problem}: {told}");
            }
        }
        assert_eq!(reader.reads.load(Ordering::Acquire), reads, "{problem}");
        fixture.host.close().expect("close");
    }
}

/// A provider that is not there or runs out of its time gives no answer, so no page was judged:
/// the run ends as any page recognition whose provider failed, not `calibration_unverified`, and
/// names no target.
#[test]
fn unmet_a_provider_that_is_unavailable_or_out_of_time_is_a_recognition_failure() {
    for code in [
        VisionProviderErrorCode::Unavailable,
        VisionProviderErrorCode::Timeout,
    ] {
        let reader = Arc::new(Reader {
            answer: Answer::Fails(code),
            reads: AtomicUsize::new(0),
        });
        let fixture = Fixture::on_root_read_by(asking("caption"), reader.clone());
        let run = run(&fixture);
        for outcome in failed(&fixture, &run) {
            assert_eq!(
                outcome.code().as_str(),
                "contained_task_vision_provider_failed",
                "{code:?}: {outcome:?}"
            );
            for key in ["display_problem", "page_ids", "unmet_target_id"] {
                assert_eq!(outcome.value(key), None, "{code:?}: {outcome:?}");
            }
        }
        assert_eq!(reader.reads.load(Ordering::Acquire), 1, "{code:?}");
        fixture.host.close().expect("close");
    }
}
