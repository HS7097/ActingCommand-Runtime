// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S5 (0.12.108; register §1.571; contracts/resource-readings.md, "A check that
// stands for the number"; contracts/ocr-fields.md, the paragraph of Workflow #506 S5;
// contracts/business-identity-consensus.md, "A check that stands for a number"), the kernel's
// half. A reading mark's declared word reads its number and a word nobody declared stays
// `invalid_integer`; a check of the mark's page that passed is the reading's number at the check's
// confidence, the text not read, one that did not pass or could not be evaluated leaves the text
// to be read; the checks are judged in their order; a run records each check and publishes the
// reading as any; admission and the declaration gate refuse each rule at its member; a list's
// column and a select's field read a sold-out card's 0 as a number; and a mark without the members
// reads and records as before.
//
// The device shows one page at a time on a frame one pixel high: its first pixel is the page's
// colour, and each other pixel holds what one region shows, read by the scripted OCR provider:
// its first byte the kind of text (a number, the declared word, another word, a check's mark, a
// card's name, an unreadable text, or a provider failure), its second byte the number or the name.
// Every text and every name is made up.

use super::*;
use crate::contained_task::list_reading::{ListRead, list_rows_of};
use crate::contained_task::scan::ListPosition;
use crate::contained_task::selection::{PreparedSelect, dry_run_select_with_facts};
use actingcommand_contract::{CandidateFeature, FactScalar, ResourceDeclarationReason};
use actingcommand_device::CaptureBackendName;
use actingcommand_recognition_pack::{
    FsAssetResolver, NnProviderRequest, NnProviderResult, OcrExecutionProviderKind,
    OcrProviderExecutionEvidence, OcrProviderObservation, OcrProviderRequest, OcrProviderResult,
    OcrProviderTextBlock, VisionProviderError, VisionProviderErrorCode, load_pack_from_json_str,
};
use actingcommand_selection_policy::{
    CandidateStatus, SelectionFactSnapshot, SelectionOutcome, SelectionPolicy,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::PathBuf;
use zip::{ZipWriter, write::FileOptions};

const WIDTH: u32 = 13;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PAGES: [(&str, [u8; 3]); 2] = [("home", [255, 0, 0]), ("terminal", [0, 0, 255])];
const LEFT_KEY: &str = "resource.neutral.left";
const LAYOUT: &str = "layout/shelf";
const NOW_UNIX_MS: u64 = 1_000_000;
// The pixels the mark's text and its page's checks stand on.
const COUNT_AT: usize = 1;
const STAMP_AT: usize = 2;
const VEIL_AT: usize = 3;
// The first pixel of the cards of the shelf, three pixels a card: its name, its stamp, its count.
const CARDS_AT: usize = 4;
// What a pixel shows (its first byte).
const SHOWS_OFF: u8 = 0;
const SHOWS_NUMBER: u8 = 1;
const SHOWS_WORD: u8 = 2;
const SHOWS_STAMP: u8 = 3;
const SHOWS_VEIL: u8 = 4;
const SHOWS_FAILURE: u8 = 5;
const SHOWS_OTHER_WORD: u8 = 6;
const SHOWS_UNREADABLE: u8 = 7;
const SHOWS_NAME: u8 = 8;
/// The made-up word shown where the number stands when nothing is left, and one nobody declares.
const NIL_WORD: &str = "STOCK-NIL";
const OTHER_WORD: &str = "OTHER-NIL";
/// The made-up texts the two checks read when their marks are shown.
const STAMP: &str = "STAMP-ON";
const VEIL: &str = "VEIL-ON";
const NAMES: [&str; 3] = ["alpha", "bravo", "charlie"];

fn colour(page: &str) -> [u8; 3] {
    PAGES
        .iter()
        .find(|(name, _)| *name == page)
        .map(|(_, rgb)| *rgb)
        .unwrap_or_else(|| panic!("unknown fixture page {page}"))
}

// The text one pixel shows and its confidence: a check's mark at 0.875 (875 milli), every other
// text at 0.9375 (937 milli); a failure is the provider's.
fn shown_text(pixel: &[u8]) -> Result<(String, f32), VisionProviderError> {
    let text = match pixel[0] {
        SHOWS_NUMBER => pixel[1].to_string(),
        SHOWS_WORD => NIL_WORD.to_owned(),
        SHOWS_STAMP => return Ok((STAMP.to_owned(), 0.875)),
        SHOWS_VEIL => return Ok((VEIL.to_owned(), 0.875)),
        SHOWS_FAILURE => {
            return Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "the fixture fails this region",
            ));
        }
        SHOWS_OTHER_WORD => OTHER_WORD.to_owned(),
        SHOWS_UNREADABLE => "##".to_owned(),
        SHOWS_NAME => NAMES[usize::from(pixel[1])].to_owned(),
        _ => "OFF".to_owned(),
    };
    Ok((text, 0.9375))
}

// Reads the pixel its region starts on, as one block over the region.
#[derive(Debug, Default)]
struct Shown;

impl Shown {
    fn result(request: &OcrProviderRequest<'_>) -> Result<OcrProviderResult, VisionProviderError> {
        let start = usize::try_from(request.region.x).expect("a region on the frame") * 3;
        let (text, confidence) = shown_text(&request.frame.rgb8_pixels[start..start + 3])?;
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.clone(),
            blocks: vec![OcrProviderTextBlock {
                text,
                rect: request.region,
                confidence: Some(confidence),
            }],
            confidence: Some(confidence),
            detection: None,
        })
    }
}

impl VisionProvider for Shown {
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
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        Self::result(&request)
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        Ok(OcrProviderObservation {
            result: Self::result(&request)?,
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "shown-ocr".to_owned(),
                session_id: "shown-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// The pixels of a frame of `page` whose other pixels show `shown`, each pixel not named `OFF`.
fn pixels(page: &str, shown: &[(usize, [u8; 3])]) -> Vec<u8> {
    let mut bytes = vec![0_u8; WIDTH as usize * 3];
    bytes[..3].copy_from_slice(&colour(page));
    for (at, pixel) in shown {
        bytes[at * 3..at * 3 + 3].copy_from_slice(pixel);
    }
    bytes
}

fn number(value: u8) -> [u8; 3] {
    [SHOWS_NUMBER, value, 0]
}

fn shows(kind: u8) -> [u8; 3] {
    [kind, 0, 0]
}

// The device, its clock and the run's records: what the terminal page shows, and the checks and
// the texts the run recorded at its join.
struct Device {
    page: &'static str,
    elapsed_ms: u64,
    terminal: Vec<(usize, [u8; 3])>,
    traces: Vec<ContainedTaskTrace>,
    checks: Vec<(String, bool)>,
    texts: Vec<String>,
}

impl Device {
    // Starts on `home`; the tap at column 1 moves to `terminal`, which shows `terminal`.
    fn on_home(terminal: &[(usize, [u8; 3])]) -> Self {
        Self {
            page: "home",
            elapsed_ms: 0,
            terminal: terminal.to_vec(),
            traces: Vec::new(),
            checks: Vec::new(),
            texts: Vec::new(),
        }
    }

    // Every reading of every joined frame: its key, its value and its confidence.
    fn readings(&self) -> Vec<(String, u64, u16)> {
        self.traces
            .iter()
            .flat_map(|trace| match trace {
                ContainedTaskTrace::ResourceReadings { readings, .. } => readings
                    .iter()
                    .map(|reading| {
                        (
                            reading.fact_key.clone(),
                            reading.value,
                            reading.confidence_milli,
                        )
                    })
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            })
            .collect()
    }
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let shown = if self.page == "terminal" {
            self.terminal.clone()
        } else {
            Vec::new()
        };
        let mut frame = Frame::from_pixels(
            WIDTH,
            1,
            pixels(self.page, &shown),
            PixelFormat::Rgb8,
            CaptureBackendName::FixtureSimulation,
        )
        .expect("fixture frame");
        frame.captured_at = UNIX_EPOCH + Duration::from_millis(1_700_000_000_000 + self.elapsed_ms);
        Ok(frame.into())
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        let InputAction::Tap { x: 1, .. } = action else {
            return Err("the fixture takes the tap at column 1 only");
        };
        self.page = "terminal";
        Ok(())
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.traces.push(trace);
        Ok(())
    }

    fn record_reading_evaluation(
        &mut self,
        _captured_at: SystemTime,
        target_id: &str,
        _result: &RecognitionPackResult<OcrObservationEvaluation>,
    ) -> Result<(), Self::Error> {
        self.texts.push(target_id.to_owned());
        Ok(())
    }

    fn record_reading_check(
        &mut self,
        _captured_at: SystemTime,
        target_id: &str,
        result: &RecognitionPackResult<TargetEvaluation>,
    ) -> Result<(), Self::Error> {
        self.checks.push((
            target_id.to_owned(),
            result.as_ref().is_ok_and(|evaluation| evaluation.passed),
        ));
        Ok(())
    }

    fn sampling_supported(&self) -> bool {
        true
    }

    fn pause(&mut self, duration: Duration) {
        self.elapsed_ms += u64::try_from(duration.as_millis()).expect("a pause in u64");
    }
}

fn region(x: usize) -> Value {
    json!({"x": x, "y": 0, "width": 1, "height": 1})
}

fn ocr(id: &str, x: usize, expected: &str) -> Value {
    json!({
        "type": "ocr", "id": id, "region": region(x), "languages": ["en"], "timeout_ms": 1000,
        "match_mode": "exact", "expected": [expected], "case_sensitive": false,
        "minimum_confidence": 0.5, "model_ref": "PP-OCRv6_medium", "model_sha256": MODEL_SHA256
    })
}

// The shelf's layout: each card's name (`member`, an identity), its stamp (`stamp`, a check) and
// its count (`left`, an integer of `integer`).
fn shelf(integer: Value) -> Value {
    let slots = (0..3)
        .map(|card| {
            let at = CARDS_AT + 3 * card;
            json!({"rect": {"x": at, "y": 0, "width": 3, "height": 1},
                   "click": {"x": at, "y": 0, "width": 3, "height": 1},
                   "targets": {"member": format!("card{card}/name"),
                               "stamp": format!("card{card}/stamp"),
                               "left": format!("card{card}/left")}})
        })
        .collect::<Vec<_>>();
    json!({
        "id": LAYOUT, "page_id": "neutral/terminal", "kind": "fixed_slots",
        "features": [
            {"name": "member", "value": "identity", "identity": {
                "entries": NAMES.iter().zip(["member.a", "member.b", "member.c"])
                    .map(|(name, id)| json!({"id": id, "aliases": [name]}))
                    .collect::<Vec<_>>(),
                "recognition": {"kind": "ocr_aliases", "max_distance": 1, "minimum_margin": 1,
                                "minimum_confidence_milli": 800}}},
            {"name": "stamp", "value": "passed"},
            {"name": "left", "value": "ocr_integer", "integer": integer}
        ],
        "slots": slots
    })
}

// The pages' colour targets, the mark's count, the page's checks (two OCR checks and a colour
// one), a check no page names, and with `layout` the shelf's targets and layout.
fn pack_json(layout: Option<Value>) -> Value {
    let mut targets = PAGES
        .iter()
        .map(|(page, rgb)| {
            json!({"type": "color", "id": format!("page/{page}"), "region": region(0),
                   "expected": rgb})
        })
        .collect::<Vec<_>>();
    targets.extend([
        ocr("count/left", COUNT_AT, "0"),
        ocr("check/stamp", STAMP_AT, STAMP),
        ocr("check/veil", VEIL_AT, VEIL),
        ocr("check/other", VEIL_AT, VEIL),
        json!({"type": "color", "id": "check/tint", "region": region(STAMP_AT),
               "expected": [9, 9, 9]}),
    ]);
    let mut pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": WIDTH, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": targets
    });
    if let Some(layout) = layout {
        for card in 0..3 {
            let at = CARDS_AT + 3 * card;
            pack["targets"].as_array_mut().expect("targets").extend([
                ocr(&format!("card{card}/name"), at, "unused"),
                ocr(&format!("card{card}/stamp"), at + 1, STAMP),
                ocr(&format!("card{card}/left"), at + 2, "unused"),
            ]);
        }
        pack["candidate_layouts"] = json!([layout]);
    }
    pack
}

// The page definitions: `terminal` names the two OCR checks and the colour check as optional, and
// (fix round 1) forbids `home`'s colour, which never shows on it.
fn page_definitions() -> Vec<Value> {
    PAGES
        .iter()
        .map(|(page, _)| {
            let (optional, forbidden) = if *page == "terminal" {
                (
                    json!(["check/stamp", "check/veil", "check/tint"]),
                    json!(["page/home"]),
                )
            } else {
                (json!([]), json!([]))
            };
            json!({"id": format!("neutral/{page}"), "required": [format!("page/{page}")],
                   "optional": optional, "forbidden": forbidden})
        })
        .collect()
}

fn control(max_steps: Option<usize>) -> Value {
    let mut declared = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.shelf.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": WIDTH, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 200,
        "timeout_ms": 60000
    });
    if let Some(max_steps) = max_steps {
        declared["max_steps"] = json!(max_steps);
    }
    declared
}

// The count mark on `terminal`, its value `value`, with `when_seen` when given.
fn mark(value: Value, when_seen: Option<Value>) -> Value {
    let mut declared = json!({
        "id": "left", "fact_key": LEFT_KEY, "page_id": "terminal", "target_id": "count/left",
        "trim": "whitespace_v1", "value": value, "minimum_confidence_milli": 900,
        "valid_for_ms": 43200000
    });
    if let Some(when_seen) = when_seen {
        declared["when_seen"] = when_seen;
    }
    declared
}

// A count of 0..=99, with `dictionary` when given.
fn count_value(dictionary: Option<Value>) -> Value {
    let mut value = json!({"type": "unsigned_integer", "min": 0, "max": 99});
    if let Some(dictionary) = dictionary {
        value["dictionary"] = dictionary;
    }
    value
}

fn nil_words() -> Value {
    json!({"words": [{"text": NIL_WORD, "value": 0}]})
}

fn seen(target_id: &str, value: u64) -> Value {
    json!({"target_id": target_id, "value": value})
}

// The page-graph task: one tap `open` from `home` to `terminal`, with `marks`.
fn open_task(marks: Vec<Value>) -> Value {
    json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": WIDTH, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "scheduling_outcome": {"mappings": [{"outcome_key": "done",
                                             "effect": "no_designated_effect",
                                             "terminal_pages": ["terminal"]}]},
        "operations": [{
            "id": "open", "from": "home", "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true, "retryable": false
        }],
        "resource_readings": marks
    })
}

fn shelf_evaluator(layout: Option<Value>) -> RecognitionEvaluator {
    RecognitionEvaluator::with_vision_provider(
        load_pack_from_json_str(&pack_json(layout).to_string()).expect("recognition pack"),
        Arc::new(FsAssetResolver::new(PathBuf::new())),
        Arc::new(Shown),
    )
    .expect("recognition evaluator")
}

// The task `program` prepared over the pack with `layout`, as admission prepares it.
fn prepared(program: Value, layout: Option<Value>) -> PreparedContainedTask {
    let task_control: TaskControl = serde_json::from_value(control(None)).expect("task control");
    let program: TaskProgram = serde_json::from_value(program).expect("task program");
    let detector = PageDetector::new(
        serde_json::from_value(json!({"schema_version": "0.6", "pages": page_definitions()}))
            .expect("page set"),
    )
    .expect("page detector");
    let scheduling_outcome = program.scheduling_outcome.clone();
    PreparedContainedTask {
        control: task_control,
        program,
        evaluator: shelf_evaluator(layout),
        detector,
        entry_page: None,
        scheduling_outcome,
        post_admission_ocr: None,
        post_admission_fields: None,
        entry_count: 1,
        task_count: 1,
    }
}

// Admits the task `task` as a sealed package, through the declaration gate and admission.
fn admit(task: Value) -> Result<PreparedContainedTask, ContainedTaskError> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in [
        ("control.json", control(Some(1))),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        (
            "resources/recognition/neutral.test.pack.json",
            pack_json(None),
        ),
        (
            "resources/recognition/neutral.test.pages.json",
            json!({"schema_version": "0.3", "pages": page_definitions()}),
        ),
    ] {
        zip.start_file(path, options).expect("zip entry");
        serde_json::to_writer(&mut zip, &value).expect("zip JSON");
        zip.write_all(b"\n").expect("zip newline");
    }
    let bytes = zip.finish().expect("finish zip").into_inner();
    PreparedContainedTask::load_with_vision_provider("neutral.instance", &bytes, Arc::new(Shown))
}

// The pointer and reason of the declaration gate's refusal.
fn refused_at(result: Result<PreparedContainedTask, ContainedTaskError>) -> (String, String) {
    let error = match result {
        Ok(_) => panic!("the declaration is refused"),
        Err(error) => error,
    };
    assert_eq!(
        error.code().as_str(),
        SharedCode::ResourceDeclarationInvalid.as_str()
    );
    let issue = error
        .declaration_issue()
        .expect("the refusal names its declaration");
    (issue.field_path.clone(), format!("{:?}", issue.reason))
}

fn reading_mark(declared: Value) -> ResourceReadingDeclaration {
    serde_json::from_value(declared).expect("a reading mark")
}

// What recognition gives `declaration` on a frame of `terminal` showing `shown`.
fn read_on(
    evaluator: &RecognitionEvaluator,
    declaration: &ResourceReadingDeclaration,
    shown: &[(usize, [u8; 3])],
) -> MarkRead {
    let scene = Scene::from_rgb8(WIDTH, 1, &pixels("terminal", shown)).expect("scene");
    read_mark(&evaluator.scene_context(&scene), &JobMark::of(declaration))
}

// The judgement of `read`: each reading's value and confidence, or the problem.
fn judged(
    declaration: &ResourceReadingDeclaration,
    read: &MarkRead,
) -> Result<Vec<(u64, u16)>, ResourceReadingProblem> {
    judge_mark(declaration, read).map(|readings| {
        readings
            .iter()
            .map(|reading| (reading.value, reading.confidence_milli))
            .collect()
    })
}

// The checks `read` evaluated, in their order, each with whether it passed.
fn checks_of(read: &MarkRead) -> Vec<(String, bool)> {
    read.checks
        .iter()
        .map(|(target, result)| {
            (
                target.clone(),
                result.as_ref().is_ok_and(|evaluation| evaluation.passed),
            )
        })
        .collect()
}

fn succeeded(
    result: Result<ContainedTaskOutcome, ContainedTaskRunError<&'static str>>,
) -> ContainedTaskOutcome {
    match result {
        Ok(outcome) if outcome.outcome == TaskOutcome::Success => outcome,
        other => panic!("expected a successful run, got {other:?}"),
    }
}

// Ruling 1 on a reading mark: a text equal to the declared word is the word's number, at the text's
// confidence; a readable number is read as before; a word nobody declared stays `invalid_integer`.
// No check is evaluated for a mark without `when_seen`, and its text is read.
#[test]
fn s5_k1_a_declared_word_reads_its_number_on_a_mark_and_an_undeclared_word_stays_invalid() {
    let evaluator = shelf_evaluator(None);
    let declaration = reading_mark(mark(count_value(Some(nil_words())), None));
    for (shown, expected) in [
        (shows(SHOWS_WORD), Ok(vec![(0, 937)])),
        (number(12), Ok(vec![(12, 937)])),
        (
            shows(SHOWS_OTHER_WORD),
            Err(ResourceReadingProblem::InvalidInteger),
        ),
    ] {
        let read = read_on(&evaluator, &declaration, &[(COUNT_AT, shown)]);
        assert_eq!(judged(&declaration, &read), expected, "{shown:?}");
        assert!(read.checks.is_empty(), "{shown:?}");
        assert!(read.text.is_some(), "{shown:?}");
    }
}

// Rulings 2 and 3: a check of the mark's page that passed is the reading's number, at the check's
// confidence (875, below the mark's own floor of 900, which is the text's), and the text is not
// read, even a readable one; a check that did not pass, and one whose evaluation failed (it cannot
// be judged and counts as not seen), leave the text to be read: a readable number is read, and a
// number hidden under the mark the check could not see fails as it does without the member.
#[test]
fn s5_k2_a_check_that_passed_stands_for_the_number_and_one_that_failed_leaves_the_text() {
    let evaluator = shelf_evaluator(None);
    let declaration = reading_mark(mark(
        count_value(None),
        Some(json!([seen("check/stamp", 0)])),
    ));
    let stamp = |passed: bool| vec![("check/stamp".to_owned(), passed)];
    for (case, stamp_shows, count_shows, expected, checked, text_read) in [
        (
            "the stamp over an unreadable count",
            shows(SHOWS_STAMP),
            shows(SHOWS_UNREADABLE),
            Ok(vec![(0, 875)]),
            stamp(true),
            false,
        ),
        (
            "the stamp over a readable count",
            shows(SHOWS_STAMP),
            number(12),
            Ok(vec![(0, 875)]),
            stamp(true),
            false,
        ),
        (
            "no stamp",
            shows(SHOWS_OFF),
            number(12),
            Ok(vec![(12, 937)]),
            stamp(false),
            true,
        ),
        (
            "a check that fails over a readable count",
            shows(SHOWS_FAILURE),
            number(12),
            Ok(vec![(12, 937)]),
            stamp(false),
            true,
        ),
        (
            "a check that fails over an unreadable count",
            shows(SHOWS_FAILURE),
            shows(SHOWS_UNREADABLE),
            Err(ResourceReadingProblem::InvalidInteger),
            stamp(false),
            true,
        ),
    ] {
        let read = read_on(
            &evaluator,
            &declaration,
            &[(STAMP_AT, stamp_shows), (COUNT_AT, count_shows)],
        );
        assert_eq!(judged(&declaration, &read), expected, "{case}");
        assert_eq!(checks_of(&read), checked, "{case}");
        assert_eq!(read.text.is_some(), text_read, "{case}");
    }
    // The check that failed was evaluated and failed; it gave no number.
    let failed = read_on(
        &evaluator,
        &declaration,
        &[(STAMP_AT, shows(SHOWS_FAILURE)), (COUNT_AT, number(12))],
    );
    assert!(failed.checks[0].1.is_err());
    assert_eq!(failed.held, None);
}

// Ruling 2: the checks are judged in their order and the first that passes stands: the next is not
// evaluated; a first check that does not pass leaves the next to be judged.
#[test]
fn s5_k3_the_checks_are_judged_in_their_order() {
    let evaluator = shelf_evaluator(None);
    let both = [
        (STAMP_AT, shows(SHOWS_STAMP)),
        (VEIL_AT, shows(SHOWS_VEIL)),
        (COUNT_AT, number(12)),
    ];
    let in_order = |first: (&str, u64), second: (&str, u64)| {
        reading_mark(mark(
            count_value(None),
            Some(json!([seen(first.0, first.1), seen(second.0, second.1)])),
        ))
    };

    let stamp_first = in_order(("check/stamp", 0), ("check/veil", 1));
    let read = read_on(&evaluator, &stamp_first, &both);
    assert_eq!(judged(&stamp_first, &read), Ok(vec![(0, 875)]));
    assert_eq!(checks_of(&read), [("check/stamp".to_owned(), true)]);

    let veil_first = in_order(("check/veil", 1), ("check/stamp", 0));
    let read = read_on(&evaluator, &veil_first, &both);
    assert_eq!(judged(&veil_first, &read), Ok(vec![(1, 875)]));
    assert_eq!(checks_of(&read), [("check/veil".to_owned(), true)]);

    let read = read_on(
        &evaluator,
        &stamp_first,
        &[
            (STAMP_AT, shows(SHOWS_OFF)),
            (VEIL_AT, shows(SHOWS_VEIL)),
            (COUNT_AT, number(12)),
        ],
    );
    assert_eq!(judged(&stamp_first, &read), Ok(vec![(1, 875)]));
    assert_eq!(
        checks_of(&read),
        [
            ("check/stamp".to_owned(), false),
            ("check/veil".to_owned(), true)
        ]
    );
}

// Rulings 3 and 6, through a run: a run whose terminal page shows the stamp over an unreadable
// count records the check on its frame, records no evaluation of the count, and gives the reading
// 0 at the check's confidence, an ordinary reading of the mark's key; the same run of the mark
// without `when_seen` over a readable count records the count's evaluation alone, as before, and
// reads it.
#[test]
fn s5_k4_a_run_records_the_check_and_gives_its_number_as_any_reading() {
    let mut stamped = Device::on_home(&[
        (STAMP_AT, shows(SHOWS_STAMP)),
        (COUNT_AT, shows(SHOWS_UNREADABLE)),
    ]);
    succeeded(
        prepared(
            open_task(vec![mark(
                count_value(None),
                Some(json!([seen("check/stamp", 0)])),
            )]),
            None,
        )
        .run(&mut stamped),
    );
    assert_eq!(stamped.readings(), [(LEFT_KEY.to_owned(), 0, 875)]);
    assert_eq!(stamped.checks, [("check/stamp".to_owned(), true)]);
    assert!(stamped.texts.is_empty(), "the count is not read");

    let mut plain = Device::on_home(&[(STAMP_AT, shows(SHOWS_STAMP)), (COUNT_AT, number(12))]);
    succeeded(prepared(open_task(vec![mark(count_value(None), None)]), None).run(&mut plain));
    assert_eq!(plain.readings(), [(LEFT_KEY.to_owned(), 12, 937)]);
    assert!(plain.checks.is_empty());
    assert_eq!(plain.texts, ["count/left".to_owned()]);
}

// Ruling 4: admission refuses a check that no declaration of the mark's page names and one whose
// kind gives no confidence, at the entry's target; the declaration gate refuses a check's number
// outside the range, checks beside current_capacity, five checks, an entry's unknown and missing
// member, a word's number outside the range, a text declared twice, and words beside clock_hms
// and current_capacity, each at its member. A check its page names is admitted.
#[test]
fn s5_k5_admission_and_the_declaration_gate_refuse_each_rule_at_its_member() {
    let admitted = admit(open_task(vec![mark(
        count_value(None),
        Some(json!([seen("check/stamp", 0)])),
    )]))
    .unwrap_or_else(|error| panic!("a check of the page is admitted: {error:?}"));
    assert_eq!(admitted.reading_keys(), [LEFT_KEY]);

    for (check, refusal) in [
        ("check/other", "left:seen_target_not_of_page"),
        ("check/tint", "left:seen_target_no_confidence"),
    ] {
        let error = match admit(open_task(vec![mark(
            count_value(None),
            Some(json!([seen("check/stamp", 0), seen(check, 0)])),
        )])) {
            Ok(_) => panic!("{check} is refused"),
            Err(error) => error,
        };
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::ContainedTaskResourceReadingInvalid.as_str(),
            "{check}"
        );
        assert_eq!(error.detail(), Some(refusal), "{check}");
        assert_eq!(
            error
                .declaration_issue()
                .map(|issue| issue.field_path.as_str()),
            Some("/resource_readings/0/when_seen/1/target_id"),
            "{check}"
        );
    }

    let with_format = |format: &str, dictionary: Option<Value>| {
        let mut value = count_value(dictionary);
        value["format"] = json!(format);
        value
    };
    let invalid = format!("{:?}", ResourceDeclarationReason::InvalidValue);
    for (case, declared, pointer, reason) in [
        (
            "a check's number outside the range",
            mark(count_value(None), Some(json!([seen("check/stamp", 100)]))),
            "/resource_readings/0/when_seen/0/value",
            invalid.clone(),
        ),
        (
            "checks beside current_capacity",
            mark(
                with_format("current_capacity", None),
                Some(json!([seen("check/stamp", 0)])),
            ),
            "/resource_readings/0/when_seen",
            invalid.clone(),
        ),
        (
            "five checks",
            mark(
                count_value(None),
                Some(json!([
                    seen("check/stamp", 0),
                    seen("check/veil", 0),
                    seen("check/stamp", 1),
                    seen("check/veil", 1),
                    seen("check/stamp", 2)
                ])),
            ),
            "/resource_readings/0/when_seen",
            invalid.clone(),
        ),
        (
            "an entry's unknown member",
            mark(
                count_value(None),
                Some(json!([{"target_id": "check/stamp", "value": 0, "other": 1}])),
            ),
            "/resource_readings/0/when_seen/0/other",
            format!("{:?}", ResourceDeclarationReason::UnknownField),
        ),
        (
            "an entry without its number",
            mark(
                count_value(None),
                Some(json!([{"target_id": "check/stamp"}])),
            ),
            "/resource_readings/0/when_seen/0/value",
            format!("{:?}", ResourceDeclarationReason::MissingField),
        ),
        (
            "a word's number outside the range",
            mark(
                count_value(Some(json!({"words": [{"text": NIL_WORD, "value": 100}]}))),
                None,
            ),
            "/resource_readings/0/value/dictionary/words/0/value",
            invalid.clone(),
        ),
        (
            "a text declared twice",
            mark(
                count_value(Some(json!({"words": [
                    {"text": NIL_WORD, "value": 0}, {"text": NIL_WORD, "value": 1}
                ]}))),
                None,
            ),
            "/resource_readings/0/value/dictionary/words/1/text",
            invalid.clone(),
        ),
        (
            "words beside clock_hms",
            mark(with_format("clock_hms", Some(nil_words())), None),
            "/resource_readings/0/value/dictionary/words",
            invalid.clone(),
        ),
        (
            "words beside current_capacity",
            mark(with_format("current_capacity", Some(nil_words())), None),
            "/resource_readings/0/value/dictionary/words",
            invalid.clone(),
        ),
    ] {
        assert_eq!(
            refused_at(admit(open_task(vec![declared]))),
            (pointer.to_owned(), reason),
            "{case}"
        );
    }
}

// The shelf's three cards: the first stamped over an unreadable count, the second showing the
// declared word, the third a count of 5, each with its name.
fn shelf_shown() -> Vec<(usize, [u8; 3])> {
    let card_shown = |card: usize, stamp: [u8; 3], count: [u8; 3]| {
        let at = CARDS_AT + 3 * card;
        let name = [SHOWS_NAME, u8::try_from(card).expect("a card"), 0];
        [(at, name), (at + 1, stamp), (at + 2, count)]
    };
    [
        card_shown(0, shows(SHOWS_STAMP), shows(SHOWS_UNREADABLE)),
        card_shown(1, shows(SHOWS_OFF), shows(SHOWS_WORD)),
        card_shown(2, shows(SHOWS_OFF), number(5)),
    ]
    .concat()
}

// The integer of the shelf's count: 0..=99 at 800 milli, with the declared word and the stamp
// standing for 0 when `stand_ins`.
fn shelf_integer(stand_ins: bool) -> Value {
    let mut integer = json!({"min": 0, "max": 99, "minimum_confidence_milli": 800});
    if stand_ins {
        integer["dictionary"] = nil_words();
        integer["when_seen"] = json!([{"feature": "stamp", "value": 0}]);
    }
    integer
}

// Ruling 2's consumers, the list: projected on the shelf, a card the stamp covers and a card that
// shows the declared word hold a known 0 in their count, so the list of the three cards is whole:
// rows `member.a` 0, `member.b` 0 and `member.c` 5, at the lowest confidence of the features read
// (the stamp's 875). Without the members both counts are unknown, which a list holds unread and
// publishes nothing for.
#[test]
fn s5_k6_a_list_column_of_sold_out_cards_holds_their_zero() {
    let scene = Scene::from_rgb8(WIDTH, 1, &pixels("terminal", &shelf_shown())).expect("scene");
    let row = |id: &str, left: i64| {
        BTreeMap::from([
            ("id".to_owned(), FactScalar::String(id.to_owned())),
            ("left".to_owned(), FactScalar::Integer(left)),
        ])
    };

    let with_members = shelf_evaluator(Some(shelf(shelf_integer(true))));
    let projection = with_members
        .scene_context(&scene)
        .project_candidates(LAYOUT)
        .unwrap_or_else(|failure| panic!("the shelf projects: {failure}"));
    let list = list_rows_of(
        projection
            .candidates()
            .iter()
            .map(|candidate| ListPosition::Row(&candidate.features)),
        "member",
        "id",
        &[("left".to_owned(), "left".to_owned())],
    )
    .expect("the rows");
    match list {
        ListRead::Whole(whole) => {
            assert_eq!(
                whole.rows,
                vec![row("member.a", 0), row("member.b", 0), row("member.c", 5)]
            );
            assert_eq!(whole.confidence_milli, 875);
        }
        other => panic!("a whole list, got {other:?}"),
    }

    let without = evaluator_of_plain_shelf();
    let projection = without
        .scene_context(&scene)
        .project_candidates(LAYOUT)
        .unwrap_or_else(|failure| panic!("the shelf projects: {failure}"));
    for card in 0..2 {
        assert!(
            matches!(
                projection.candidates()[card].features["left"],
                CandidateFeature::Unknown { .. }
            ),
            "card {card} without the members"
        );
    }
}

fn evaluator_of_plain_shelf() -> RecognitionEvaluator {
    shelf_evaluator(Some(shelf(shelf_integer(false))))
}

// The select step `pick` on `terminal` over the shelf, its policy keeping a card with at least one
// left and aborting where a count is unknown.
fn shelf_select(stand_ins: bool) -> PreparedContainedTask {
    let mut task = prepared(
        json!({
            "schema_version": "0.9",
            "task_id": "task",
            "game": "neutral",
            "server_scope": ["test"],
            "coordinate_space": {"width": WIDTH, "height": 1},
            "entry_page": "terminal",
            "target_page": "home",
            "scheduling_outcome": {"mappings": [{"outcome_key": "done",
                                                 "effect": "no_designated_effect",
                                                 "terminal_pages": ["home"]}]},
            "operations": [{
                "id": "pick", "from": "terminal", "to": "home",
                "click": {"kind": "point", "x": 1, "y": 0},
                "unguarded_trusted_coordinate": true, "retryable": false
            }]
        }),
        Some(shelf(shelf_integer(stand_ins))),
    );
    let policy: SelectionPolicy = serde_json::from_value(json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "shelf-in-stock",
        "applies_to": {
            "candidate_layout_id": LAYOUT,
            "outcome_keys": {"selected": "card_selected", "empty": "card_empty",
                             "insufficient": "card_insufficient",
                             "ambiguous": "card_ambiguous", "unknown": "card_unknown"}
        },
        "fields": [{"name": "left", "value_type": {"type": "integer"}}],
        "facts": [],
        "gates": [{"gate_id": "in_stock",
                   "predicate": {"kind": "integer_at_least",
                                 "value": {"source": "field", "field": "left"},
                                 "threshold": 1},
                   "on_unknown": {"kind": "abort_evaluation"}}],
        "scoring": [],
        "selection": {"mode": "exactly_one", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    }))
    .expect("selection policy");
    policy.validate().expect("valid selection policy");
    task.program.operations[0].prepared_select =
        Some(Box::new(PreparedSelect::for_test(LAYOUT, policy)));
    task
}

// Ruling 2's consumers, the select: on the shelf, the policy reads the two sold-out cards' 0 as a
// number, so its gate refuses them and the card with 5 left is the one selected; without the
// members their counts are unknown and the policy aborts.
#[test]
fn s5_k7_a_selects_policy_reads_the_zero_as_a_number() {
    let frame = Frame::from_pixels(
        WIDTH,
        1,
        pixels("terminal", &shelf_shown()),
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame");
    let facts = SelectionFactSnapshot::from_fact_records("snapshot-shelf", NOW_UNIX_MS, &[]);
    let decide = |stand_ins: bool| {
        dry_run_select_with_facts(
            &shelf_select(stand_ins),
            "pick",
            &frame,
            (&facts, NOW_UNIX_MS),
            None,
        )
        .unwrap_or_else(|error| panic!("the select step evaluates: {error:?}"))
        .decision
    };

    let decision = decide(true);
    assert_eq!(decision.outcome, SelectionOutcome::Selected { count: 1 });
    assert_eq!(decision.selected, [format!("{LAYOUT}#02")]);
    for card in ["#00", "#01"] {
        let verdict = decision
            .candidates
            .iter()
            .find(|verdict| verdict.candidate_id == format!("{LAYOUT}{card}"))
            .unwrap_or_else(|| panic!("the verdict of {card}"));
        assert_eq!(verdict.status, CandidateStatus::GateRejected, "{card}");
    }

    assert!(
        matches!(decide(false).outcome, SelectionOutcome::Unknown { .. }),
        "without the members the counts are unknown"
    );
}

// Fix round 1, ruling 3: admission refuses a reading that a check would make constant, each with
// its reason at the entry's target: a check an earlier entry names, the mark's own target, a target
// the page requires (it passes on every frame of the page, so the text would never be read) and
// one the page forbids (it never passes). The first entry, an optional check, is admitted in each.
#[test]
fn s5_k8_admission_refuses_a_constant_reading_each_with_its_reason() {
    for (case, second, refusal) in [
        (
            "a check named twice",
            "check/stamp",
            "left:seen_target_repeated",
        ),
        (
            "the mark's own target",
            "count/left",
            "left:seen_target_mark_target",
        ),
        (
            "a target the page requires",
            "page/terminal",
            "left:seen_target_required",
        ),
        (
            "a target the page forbids",
            "page/home",
            "left:seen_target_forbidden",
        ),
    ] {
        let error = match admit(open_task(vec![mark(
            count_value(None),
            Some(json!([seen("check/stamp", 0), seen(second, 1)])),
        )])) {
            Ok(_) => panic!("{case} is refused"),
            Err(error) => error,
        };
        assert_eq!(
            error.code().as_str(),
            ExecutionKernelCode::ContainedTaskResourceReadingInvalid.as_str(),
            "{case}"
        );
        assert_eq!(error.detail(), Some(refusal), "{case}");
        assert_eq!(
            error
                .declaration_issue()
                .map(|issue| issue.field_path.as_str()),
            Some("/resource_readings/0/when_seen/1/target_id"),
            "{case}"
        );
    }
}

// Fix round 1, rulings 4 and 5, through the declaration gate: a word whose text the mark already
// reads as a number (by its format, or after its dictionary's confusions) and a word with a blank
// at either end are refused at the word's text; a mark whose range is reversed is refused at the
// range, not at a word or a check the reversed range would put outside it.
#[test]
fn s5_k9_the_gate_refuses_words_that_cannot_be_right_and_a_reversed_range_at_the_range() {
    let words = |dictionary: Value| count_value(Some(dictionary));
    let word = |text: &str| json!({"words": [{"text": text, "value": 0}]});
    let text_at = "/resource_readings/0/value/dictionary/words/0/text";
    let reversed = json!({"type": "unsigned_integer", "min": 5, "max": 1,
                          "dictionary": nil_words()});
    for (case, declared, pointer) in [
        (
            "a text the format reads as a number",
            mark(words(word("12")), None),
            text_at,
        ),
        (
            "a text the confusions make a number",
            mark(
                words(json!({"confusions": [["O", "0"]],
                             "words": [{"text": "1O", "value": 0}]})),
                None,
            ),
            text_at,
        ),
        (
            "a blank before the text",
            mark(words(word(" STOCK-NIL")), None),
            text_at,
        ),
        (
            "a blank after the text",
            mark(words(word("STOCK-NIL ")), None),
            text_at,
        ),
        (
            "a reversed range with a word and a check",
            mark(reversed, Some(json!([seen("check/stamp", 0)]))),
            "/resource_readings/0/value/min",
        ),
    ] {
        assert_eq!(
            refused_at(admit(open_task(vec![declared]))),
            (
                pointer.to_owned(),
                format!("{:?}", ResourceDeclarationReason::InvalidValue)
            ),
            "{case}"
        );
    }
}
