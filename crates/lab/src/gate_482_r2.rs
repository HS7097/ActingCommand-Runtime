// SPDX-License-Identifier: AGPL-3.0-only

// #482 R2 (0.12.112; contracts/lab-recording.md, "Declaring a loop after stop"; contracts/
// linear-steps.md, "What a round reads"): a loop a stopped recording declares may name the
// readings each round reads for itself (`reads`, `--loop-reads <id,…>`), and record stop generates
// them as the entry task's loop's `reads`, the form a package writes by hand, which the kernel's
// admission takes. The kernel's rules of `reads` refuse a declaration by their own words, nothing
// written: `loop_reads_first`, `loop_reads_duplicate`, `loop_reads_mark`, `loop_reads_page`; a
// `reads` of no entry or of more than 16 is malformed. A loop without `reads` generates what it
// generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60). The path, one screen per step:
// 1. the list: a square of gray 200 at (2, 50, 4, 4), its color mark `list/page`, and a number at
//    (60, 2, 30, 5) that no mark reads until a test marks it; left at (60, 40, 20, 16);
// 2. the shop: a square of gray 140 at (88, 50, 4, 4), its color mark `shop/page`, the balance at
//    (2, 42, 30, 6), its OCR mark `ocr/balance` whose reading is `balance`, and two slots (8, 8, 32,
//    32) and (48, 8, 32, 32) whose names are read in (10, 28, 28, 8) and (50, 28, 28, 8), a marker
//    pixel at (12 + 40k, 30) naming each; the select presses `item_a` (slot 0);
// 3. the dialog: a square of gray 120 at (20, 50, 4, 4), its color mark `dialog/title`; confirmed
//    at (16, 20, 24, 16), back to the shop;
// 4. the shop again, the balance lower, with a sold badge of gray 180 at (70, 10, 4, 4), its own
//    color mark `shop/sold`; left at (60, 40, 20, 16) for the list;
// 5. the list again, with a square of gray 100 at (30, 50, 4, 4), its own color mark `list/again`;
//    left for good at (60, 40, 20, 16);
// 6. the next screen (the usual ending): a noise patch at (40, 46, 12, 12), its template `ui/next`.
// The scripted OCR provider reads, where the top-left pixel of the requested region is a number's
// gray, that number in one block at confidence 0.95, with the evidence of one CPU read; elsewhere
// one block per marker pixel inside the region at confidence 0.9. No device is used; the tests
// sleep nowhere and read no clock. Every expected value comes from the brief's and the contracts'
// lines and the values above.

use crate::codes::{LabCode, LoopProblem};
use crate::recording::crosscheck::admit;
use crate::recording::store::{old_record_path, recording_path};
use crate::{
    ClickEffect, CommitClickRequest, LAB_RECORD_MARK_SCHEMA, LabOcr, MarkOutcome, MarkRequest,
    PlanClickRequest, RecordDestination, RecordRect, RecordStartOptions, RecordStopOptions,
    RecordingLock, record_commit_click, record_mark, record_plan_click, record_start, record_stop,
};
use actingcommand_contract::LabError;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrExecutionProviderKind, OcrProviderExecutionEvidence,
    OcrProviderObservation, OcrProviderRequest, OcrProviderResult, OcrProviderTextBlock, PackRect,
    VisionProvider, VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_r2";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const NEXT_SEED: u64 = 0x0482_0201;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const LIST_MARK: &str = "list/page";
const SHOP_MARK: &str = "shop/page";
const SELECT_OPERATION: &str = "step_02_select";
const ROUNDS: u32 = 5;
const ROUND_MS: u64 = 20_000;

// The OCR mark of the shop's balance, its reading's id and key; the OCR mark of the list's number,
// its reading's id and key.
const BALANCE_MARK: &str = "ocr/balance";
const BALANCE: &str = "balance";
const BALANCE_KEY: &str = "resource.balance";
const LEVEL_MARK: &str = "ocr/level";
const LEVEL: &str = "level";
const LEVEL_KEY: &str = "resource.level";

// The gray value of a marker pixel and the name the provider reads from it.
const ALPHA: u8 = 211;
const BRAVO: u8 = 212;
const MARKERS: [(u8, &str); 2] = [(ALPHA, "ALPHA"), (BRAVO, "BRAVO")];

// The gray value of a region's top-left pixel that makes the provider read a number there.
const READS_25000: u8 = 101;
const READS_19000: u8 = 102;
const NUMBERS: [(u8, &str); 2] = [(READS_25000, "25000"), (READS_19000, "19000")];

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

const LIST_AREA: RecordRect = rect(2, 50, 4, 4);
const SHOP_AREA: RecordRect = rect(88, 50, 4, 4);
const TITLE_AREA: RecordRect = rect(20, 50, 4, 4);
const SOLD_AREA: RecordRect = rect(70, 10, 4, 4);
const AGAIN_AREA: RecordRect = rect(30, 50, 4, 4);
const BALANCE_AREA: RecordRect = rect(2, 42, 30, 6);
const LEVEL_AREA: RecordRect = rect(60, 2, 30, 5);
const PATCH: RecordRect = rect(40, 46, 12, 12);
const SLOTS: [RecordRect; 2] = [rect(8, 8, 32, 32), rect(48, 8, 32, 32)];
const NAMES: [RecordRect; 2] = [rect(10, 28, 28, 8), rect(50, 28, 28, 8)];
const LEAVE_CLICK: RecordRect = rect(60, 40, 20, 16);
const CONFIRM_CLICK: RecordRect = rect(16, 20, 24, 16);

// The top-left pixel of `area`, which selects the number the provider reads there.
const fn corner(area: RecordRect) -> RecordRect {
    rect(area.x, area.y, 1, 1)
}

// Reads the number the top-left pixel of the requested region selects (`NUMBERS`) at confidence
// 0.95; else one block per marker pixel inside the region at confidence 0.9; a region without
// either reads nothing, with no confidence.
#[derive(Debug)]
struct ScriptedOcr;

impl VisionProvider for ScriptedOcr {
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
        let region = request.region;
        let pixel = |x: i32, y: i32| {
            request
                .frame
                .rgb8_pixels
                .get((y as usize * request.frame.width as usize + x as usize) * 3)
                .copied()
        };
        if let Some((_, number)) = NUMBERS
            .iter()
            .find(|(value, _)| Some(*value) == pixel(region.x, region.y))
        {
            return Ok(OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: (*number).to_owned(),
                blocks: vec![OcrProviderTextBlock {
                    text: (*number).to_owned(),
                    rect: region,
                    confidence: Some(0.95),
                }],
                confidence: Some(0.95),
                detection: None,
            });
        }
        let mut blocks = Vec::new();
        for y in region.y..region.y + region.height {
            for x in region.x..region.x + region.width {
                if let Some((_, name)) = MARKERS
                    .iter()
                    .find(|(value, _)| Some(*value) == pixel(x, y))
                {
                    blocks.push(OcrProviderTextBlock {
                        text: (*name).to_owned(),
                        rect: PackRect {
                            x,
                            y,
                            width: 1,
                            height: 1,
                        },
                        confidence: Some(0.9),
                    });
                }
            }
        }
        let text = blocks
            .iter()
            .map(|block| block.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            confidence: (!blocks.is_empty()).then_some(0.9),
            text,
            blocks,
            detection: None,
        })
    }

    // A reading is read as the kernel reads it, by the raw observation of the mark's target, which
    // refuses a read without the evidence of its execution: the same answer as `read_text`, with
    // the evidence of one CPU read of the request's model.
    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderObservation, VisionProviderError> {
        let result = self.read_text(request)?;
        Ok(OcrProviderObservation {
            result,
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "reading-ocr".to_owned(),
                session_id: "reading-session".to_owned(),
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

// A deterministic generator of neutral gray noise below every marker value.
struct Noise(u64);

impl Noise {
    fn between(&mut self, low: u8, high: u8) -> u8 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        low + ((self.0 >> 33) % (u64::from(high - low) + 1)) as u8
    }
}

// A flat screen with, when `patch`, the noise patch, when `names`, the two names' markers, and
// each of `squares` in its gray, as a PNG.
fn screen(patch: bool, names: bool, squares: &[(RecordRect, u8)]) -> Vec<u8> {
    let width = WIDTH as usize;
    let mut values = vec![BACKGROUND; width * HEIGHT as usize];
    if patch {
        let mut noise = Noise(NEXT_SEED);
        for row in 0..12 {
            for column in 0..12 {
                values[(46 + row) * width + 40 + column] = noise.between(1, 99);
            }
        }
    }
    if names {
        for (slot, (marker, _)) in MARKERS.iter().enumerate() {
            values[30 * width + 12 + 40 * slot] = *marker;
        }
    }
    for (area, gray) in squares {
        for row in area.y..area.y + area.height {
            for column in area.x..area.x + area.width {
                values[row as usize * width + column as usize] = *gray;
            }
        }
    }
    let pixels = values
        .iter()
        .flat_map(|value| [*value; 3])
        .collect::<Vec<_>>();
    Frame::from_pixels(
        WIDTH,
        HEIGHT,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

fn color(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "color", "region": area})
}

fn template(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "template", "region": area, "search": area})
}

// An OCR mark of `area` that passes where a digit shows, declaring the reading `reading` of the
// key `fact_key`, a number in 0..=99999.
fn reading_mark(id: &str, area: RecordRect, reading: &str, fact_key: &str) -> Value {
    json!({
        "id": id,
        "family": "ocr",
        "region": area,
        "languages": ["en"],
        "timeout_ms": 1000,
        "match_mode": "contains",
        "expected": DIGITS,
        "case_sensitive": false,
        "minimum_confidence": 0.8,
        "model_ref": "neutral-ocr",
        "model_sha256": MODEL_SHA256,
        "reading": {
            "id": reading,
            "fact_key": fact_key,
            "value": {"type": "unsigned_integer", "min": 0, "max": 99_999},
            "minimum_confidence_milli": 900,
            "valid_for_ms": 21_600_000
        }
    })
}

// The select over the two slots: the names item_a (ALPHA) and item_b (BRAVO), the wanted value
// `list_item` whose default is item_b, item_a pressed.
fn select() -> Value {
    json!({
        "slots": [{"rect": SLOTS[0], "name": NAMES[0]}, {"rect": SLOTS[1], "name": NAMES[1]}],
        "read": {"languages": ["en"], "timeout_ms": 1000, "minimum_confidence_milli": 800,
                 "model_ref": "neutral-ocr", "model_sha256": MODEL_SHA256},
        "names": [{"id": "item_a", "aliases": ["ALPHA"]}, {"id": "item_b", "aliases": ["BRAVO"]}],
        "match": {"max_distance": 1, "minimum_margin": 1},
        "wanted": {"name": "list_item", "default": "item_b"},
        "pressed": "item_a"
    })
}

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

fn outcome_json(outcome: &MarkOutcome) -> Value {
    serde_json::to_value(outcome).expect("outcome JSON")
}

fn performed() -> CommitClickRequest {
    CommitClickRequest {
        effect: ClickEffect::Performed,
        has_failure: false,
        carrier_package: None,
        req_id: None,
        correlation_id: None,
        action_id: None,
        lease_id: None,
        failure: None,
        before: None,
        after: None,
    }
}

// A loop of the steps `first` to `last`, five rounds of 20 s at most, with `continue` and `reads`
// when given.
fn declared(first: u32, last: u32, continue_mark: Option<&str>, reads: Option<Value>) -> Value {
    let mut value = json!({"first": first, "last": last, "rounds_at_most": ROUNDS,
                           "round_ms": ROUND_MS});
    if let Some(mark) = continue_mark {
        value["continue"] = json!(mark);
    }
    if let Some(reads) = reads {
        value["reads"] = reads;
    }
    value
}

// A state directory with an active session of `INSTANCE` and its local Lab recording, before any
// step, with the scripted OCR provider. The lock is dropped before the directory.
struct Recording {
    lock: RecordingLock,
    ocr: LabOcr,
    temp: TempDir,
}

impl Recording {
    fn new() -> Self {
        let temp = TempDir::new().expect("temporary directory");
        let state = temp.path().join("state");
        fs::create_dir_all(&state).expect("state directory");
        fs::write(
            old_record_path(&state, INSTANCE),
            serde_json::to_vec(&json!({
                "record_id": RECORD_ID,
                "task_id": TASK_ID,
                "instance": INSTANCE,
                "status": "active",
                "started_at_unix_ms": 1_700_000_000_000_u64
            }))
            .expect("session JSON"),
        )
        .expect("session file");
        let lock =
            RecordingLock::acquire(&state, INSTANCE, "gate_r2", "Lab-CLI").expect("recording lock");
        record_start(
            &lock,
            &RecordStartOptions {
                game: Some("neutral".to_owned()),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                destination: RecordDestination::Local,
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(ScriptedOcr)),
            temp,
        }
    }

    fn state(&self) -> PathBuf {
        self.temp.path().join("state")
    }

    // Writes `bytes` as the frame file `name` on the caller's side and returns its path.
    fn frame(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.temp.path().join(format!("{name}.png"));
        fs::write(&path, bytes).expect("frame file");
        path.display().to_string()
    }

    fn mark(&self, value: Value) -> Result<MarkOutcome, LabError> {
        record_mark(&self.lock, &request(value), false, &self.ocr)
    }

    fn marked(&self, value: Value) -> Value {
        outcome_json(
            &self
                .mark(value)
                .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details)),
        )
    }

    // The click of the open step planned and committed as performed, which closes the step.
    fn press_open_step(&self) {
        let plan = record_plan_click(&self.lock, &PlanClickRequest::default())
            .unwrap_or_else(|error| panic!("plan click: {} {:?}", error.code, error.details));
        record_commit_click(&self.lock, &plan, &performed())
            .unwrap_or_else(|error| panic!("commit click: {} {:?}", error.code, error.details));
    }

    // The six steps of the path above, the select's press performed.
    fn record_path(&self) {
        let list = screen(
            false,
            false,
            &[(LIST_AREA, 200), (corner(LEVEL_AREA), READS_25000)],
        );
        let shop = screen(
            false,
            true,
            &[(SHOP_AREA, 140), (corner(BALANCE_AREA), READS_25000)],
        );
        let dialog = screen(false, false, &[(TITLE_AREA, 120)]);
        let shop_again = screen(
            false,
            true,
            &[
                (SHOP_AREA, 140),
                (SOLD_AREA, 180),
                (corner(BALANCE_AREA), READS_19000),
            ],
        );
        let list_again = screen(false, false, &[(LIST_AREA, 200), (AGAIN_AREA, 100)]);
        let next = screen(true, false, &[]);
        self.marked(json!({"frame": self.frame("list", &list),
                           "add": [color(LIST_MARK, LIST_AREA)],
                           "click": {"region": LEAVE_CLICK}}));
        self.marked(json!({"frame": self.frame("shop", &shop),
                           "add": [color(SHOP_MARK, SHOP_AREA),
                                   reading_mark(BALANCE_MARK, BALANCE_AREA, BALANCE, BALANCE_KEY)],
                           "select": select()}));
        self.press_open_step();
        self.marked(json!({"frame": self.frame("dialog", &dialog),
                           "add": [color("dialog/title", TITLE_AREA)],
                           "click": {"region": CONFIRM_CLICK}}));
        self.marked(json!({"frame": self.frame("shop_again", &shop_again),
                           "add": [color("shop/sold", SOLD_AREA)],
                           "click": {"region": LEAVE_CLICK}}));
        self.marked(json!({"frame": self.frame("list_again", &list_again),
                           "add": [color("list/again", AGAIN_AREA)],
                           "click": {"region": LEAVE_CLICK}}));
        self.marked(json!({"frame": self.frame("next", &next),
                           "add": [template("ui/next", PATCH)]}));
    }

    fn stop(&self) -> Value {
        let outcome = record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr)
            .unwrap_or_else(|error| {
                panic!(
                    "record stop: {}: {} {:?}",
                    error.code, error.message, error.details
                )
            });
        let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
        lab["lab_status"] = json!(outcome.lab_status);
        lab
    }

    // The path recorded and stopped (generated), then the session file stopped as the command
    // leaves it, so that the stopped recording takes `record mark` ("Marking after stop").
    fn stopped(&self) -> Value {
        self.record_path();
        let lab = self.stop();
        assert_eq!(lab["lab_status"], "generated", "{lab}");
        let path = old_record_path(&self.state(), INSTANCE);
        let mut session: Value =
            serde_json::from_slice(&fs::read(&path).expect("session file")).expect("session");
        session["status"] = json!("stopped");
        fs::write(&path, serde_json::to_vec(&session).expect("session JSON"))
            .expect("session file");
        lab
    }

    // The files of the package `record stop` wrote.
    fn package(&self, lab: &Value) -> BTreeMap<String, Vec<u8>> {
        let bytes = fs::read(lab["path"].as_str().expect("package path")).expect("package");
        expand_content_container(&bytes, ContentContainer::Zip, ContainmentLimits::default())
            .expect("package container")
    }

    fn recording_bytes(&self) -> Vec<u8> {
        fs::read(recording_path(&self.state(), RECORD_ID)).expect("recording file")
    }

    fn recording(&self) -> Value {
        serde_json::from_slice(&self.recording_bytes()).expect("recording")
    }
}

fn task_path() -> String {
    format!("resources/operations/{TASK_ID}/task.json")
}

fn task(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    serde_json::from_slice(entries.get(&task_path()).expect("task.json")).expect("task JSON")
}

// The entry task without its generation time (the time the recording was last written, which
// every `record mark` changes).
fn unclocked(mut task: Value) -> Value {
    task["provenance"]
        .as_object_mut()
        .expect("provenance")
        .remove("generated_at_unix_ms")
        .expect("the generation time");
    task
}

// A refusal's `loop_problem` and its details; the refusal is `record_loop_invalid` and its outcome
// carries the same word.
fn problem(error: LabError) -> (String, Value) {
    assert_eq!(
        error.code,
        LabCode::RecordLoopInvalid.as_str(),
        "{}: {:?}",
        error.message,
        error.details
    );
    let details = error.details.expect("details");
    assert_eq!(
        details["outcome"]["values"]["loop_problem"], details["loop_problem"],
        "{details}"
    );
    (
        details["loop_problem"].as_str().expect("a word").to_owned(),
        details,
    )
}

// The brief's generation item: the loop of steps 2 to 3, the select step 2 opening each round,
// declared with reads ["balance"], the reading of step 2's OCR mark, is answered loop_declared
// with its reads and held so in recording.json; record stop generates the entry task's loop from
// step_02_select to step_03_click with reads ["balance"], the form a package writes by hand, beside
// the task's resource_readings entry `balance` on the loop page step_02; and the kernel's admission
// (the declaration gate, the loop rules with those of reads, the select's) takes the package.
#[test]
fn r2_a_loop_with_reads_is_generated_with_them_and_the_kernel_admits_the_package() {
    let recording = Recording::new();
    recording.stopped();
    let loop_with_reads = declared(2, 3, None, Some(json!([BALANCE])));

    let marked = recording.marked(json!({"loop": loop_with_reads}));

    assert_eq!(marked["status"], "loop_declared", "{marked}");
    assert_eq!(marked["loop"], loop_with_reads, "{marked}");
    assert_eq!(recording.recording()["loop"], loop_with_reads);
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["loop"],
        json!({"first": SELECT_OPERATION, "last": "step_03_click",
               "rounds": {"at_most": ROUNDS}, "round_ms": ROUND_MS, "reads": [BALANCE]}),
        "{task}"
    );
    let readings = task["resource_readings"]
        .as_array()
        .expect("resource_readings");
    assert_eq!(readings.len(), 1, "{task}");
    assert_eq!(readings[0]["id"], BALANCE, "{task}");
    assert_eq!(readings[0]["fact_key"], BALANCE_KEY, "{task}");
    assert_eq!(readings[0]["page_id"], "step_02", "{task}");
    assert_eq!(readings[0]["target_id"], BALANCE_MARK, "{task}");
    let prepared = admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
    assert_eq!(prepared.reading_keys(), [BALANCE_KEY.to_owned()]);
}

// The brief's refusal of reads where no select step opens the round: the loop of steps 1 to 4,
// step 1 a click step and continue on the list's mark (a loop the recording takes without reads),
// declared with reads ["balance"], is refused record_loop_invalid with loop_reads_first naming
// step 1; the recording is as it was.
#[test]
fn r2_reads_beside_a_first_that_is_no_select_step_is_refused_loop_reads_first() {
    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();

    let error = recording
        .mark(json!({"loop": declared(1, 4, Some(LIST_MARK), Some(json!([BALANCE])))}))
        .expect_err("reads beside a click first");

    let (word, details) = problem(error);
    assert_eq!(word, LoopProblem::LoopReadsFirst.as_str(), "{details}");
    assert_eq!(details["step"], 1, "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");
}

// The brief's refusal of an id named twice: reads ["balance", "balance"] on the loop of steps 2 to
// 3 is refused record_loop_invalid with loop_reads_duplicate naming the entry (reading_id balance);
// the recording is as it was.
#[test]
fn r2_a_reading_named_twice_is_refused_loop_reads_duplicate() {
    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();

    let error = recording
        .mark(json!({"loop": declared(2, 3, None, Some(json!([BALANCE, BALANCE])))}))
        .expect_err("an id named twice");

    let (word, details) = problem(error);
    assert_eq!(word, LoopProblem::LoopReadsDuplicate.as_str(), "{details}");
    assert_eq!(details["reading_id"], BALANCE, "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");
}

// The brief's refusal of an id that is no reading the recording declares: reads naming the OCR
// mark's own id (`ocr/balance`, whose reading is `balance`), and an id no mark declares, are each
// refused record_loop_invalid with loop_reads_mark naming the entry; the recording is as it was.
#[test]
fn r2_an_id_that_is_no_reading_of_the_recording_is_refused_loop_reads_mark() {
    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();

    for id in [BALANCE_MARK, "nothing"] {
        let error = recording
            .mark(json!({"loop": declared(2, 3, None, Some(json!([id])))}))
            .expect_err("an id that is no reading");

        let (word, details) = problem(error);
        assert_eq!(word, LoopProblem::LoopReadsMark.as_str(), "{id}: {details}");
        assert_eq!(details["reading_id"], id, "{details}");
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }
}

// The brief's refusal of a reading off the loop page: step 1 takes an OCR mark whose reading is
// `level` after the stop (the list's number), and reads ["level"] on the loop of steps 2 to 3,
// whose page is step 2's, is refused record_loop_invalid with loop_reads_page naming the entry and
// step 1, the step whose mark declares it; the recording is as it was.
#[test]
fn r2_a_reading_of_another_page_is_refused_loop_reads_page() {
    let recording = Recording::new();
    recording.stopped();
    recording.marked(json!({"step": 1, "add": [
        reading_mark(LEVEL_MARK, LEVEL_AREA, LEVEL, LEVEL_KEY)
    ]}));
    let before = recording.recording_bytes();

    let error = recording
        .mark(json!({"loop": declared(2, 3, None, Some(json!([LEVEL])))}))
        .expect_err("a reading of another page");

    let (word, details) = problem(error);
    assert_eq!(word, LoopProblem::LoopReadsPage.as_str(), "{details}");
    assert_eq!(details["reading_id"], LEVEL, "{details}");
    assert_eq!(details["step"], 1, "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");
}

// The declaration gate's form of reads: no entry, or more than 16, is malformed (validation_failed)
// before the recording is read; the recording is as it was.
#[test]
fn r2_reads_of_no_entry_or_more_than_sixteen_is_malformed() {
    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();
    let seventeen = (1..=17)
        .map(|index| format!("reading_{index:02}"))
        .collect::<Vec<_>>();

    for reads in [json!([]), json!(seventeen)] {
        let error = recording
            .mark(json!({"loop": declared(2, 3, None, Some(reads.clone()))}))
            .expect_err("a malformed reads");

        assert_eq!(
            error.code, "validation_failed",
            "{reads}: {}",
            error.message
        );
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }
}

// The brief's byte-for-byte item: the loop of steps 2 to 3 without reads is held in recording.json
// and answered without the member, and generates a package; declared again with reads ["balance"]
// its package differs from that one only by the loop's reads (every other file byte for byte, the
// entry task otherwise equal but for its generation time); declared again without reads, the
// package is the first one byte for byte but for its generation time.
#[test]
fn r2_a_loop_without_reads_is_generated_as_before() {
    let recording = Recording::new();
    recording.stopped();
    let plain_loop = declared(2, 3, None, None);
    let marked = recording.marked(json!({"loop": plain_loop}));
    assert_eq!(marked["loop"], plain_loop, "{marked}");
    assert!(
        recording.recording()["loop"].get("reads").is_none(),
        "no reads in recording.json"
    );
    let plain = recording.package(&recording.stop());
    assert!(task(&plain)["loop"].get("reads").is_none(), "no reads");

    recording.marked(json!({"loop": declared(2, 3, None, Some(json!([BALANCE])))}));
    let with_reads = recording.package(&recording.stop());

    assert_eq!(
        with_reads.keys().collect::<Vec<_>>(),
        plain.keys().collect::<Vec<_>>()
    );
    let task_file = task_path();
    for (name, bytes) in &plain {
        if *name != task_file {
            assert!(with_reads.get(name) == Some(bytes), "{name} differs");
        }
    }
    let mut read_task = unclocked(task(&with_reads));
    assert_eq!(
        read_task["loop"]
            .as_object_mut()
            .expect("the loop")
            .remove("reads"),
        Some(json!([BALANCE]))
    );
    assert_eq!(read_task, unclocked(task(&plain)));

    recording.marked(json!({"loop": plain_loop}));
    let again = recording.package(&recording.stop());
    assert_eq!(
        again.keys().collect::<Vec<_>>(),
        plain.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &plain {
        if *name != task_file {
            assert!(again.get(name) == Some(bytes), "{name} differs");
        }
    }
    assert_eq!(unclocked(task(&again)), unclocked(task(&plain)));
}
