// SPDX-License-Identifier: AGPL-3.0-only

// #482 L1 (0.12.110; contracts/lab-recording.md, "Declaring a loop after stop"; contracts/
// linear-steps.md, "A bounded loop"): a select step may open each round of a loop a stopped
// recording declares, without `continue`: its decision is the round's condition, and record stop
// generates it without `on_empty` and without its mapping, which the kernel's admission takes. A
// select that does not open the loop is generated as before; a select that scrolls straight to the
// wanted item without an end mark cannot open one (`loop_scan_end_absent`), nothing written; giving
// the loop up gives back the package generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60). The path, one screen per step:
// 1. the list: a square of gray 200 at (2, 50, 4, 4), its color mark `list/page`; left at (60, 40,
//    20, 16) for the shop;
// 2. the shop: a square of gray 140 at (88, 50, 4, 4), its color mark `shop/page`, and two slots
//    (8, 8, 32, 32) and (48, 8, 32, 32) whose names are read in (10, 28, 28, 8) and (50, 28, 28,
//    8), a marker pixel at (12 + 40k, 30) naming each; the select presses `item_a` (slot 0), the
//    wanted value's default is `item_b`;
// 3. the dialog: a square of gray 120 at (20, 50, 4, 4), its color mark `dialog/title`; confirmed
//    at (16, 20, 24, 16), back to the shop;
// 4. the shop again, with a sold badge of gray 180 at (70, 10, 4, 4), its own color mark
//    `shop/sold`; left at (60, 40, 20, 16) for the list;
// 5. the list again, with a balance square of gray 100 at (30, 50, 4, 4), its own color mark
//    `list/again`; left for good at (60, 40, 20, 16);
// 6. the next screen (the usual ending): a noise patch at (40, 46, 12, 12), its template `ui/next`.
// The scripted OCR provider reads one block per marker pixel inside the requested region at
// confidence 0.9. No device is used; the tests sleep nowhere and read no clock. Every expected
// value comes from the brief's and the contracts' lines and the values above.
//
// LAB-SELECT-B (contracts/lab-recording.md, "Declaring a loop after stop" and "A variable a rule
// gives"; the Lab alone, the kernel and every interface revision unchanged): the loop's
// `empty_ends_run: true` makes the empty decision of the select that opens each round end the run
// with its `on_empty` key (the kernel's LOOP-EMPTY), and a select's `wanted.given_by: "rule"` makes
// its variable one a rule gives, which the Lab tries at the pressed name. Beside the frames above:
// the shop with ALPHA in both slots (the wanted default `item_b` in none). A kernel run takes the
// device below: each capture shows the screen of the inputs sent so far, and the run's fact
// snapshot holds the values the device is given, overlaid as the host overlays them; its clock is
// the scripted clock of `scripted_clock.rs`, which moves only by the run's pauses.

use crate::codes::{LabCode, LoopProblem};
use crate::recording::crosscheck::admit;
use crate::recording::store::{old_record_path, recording_path};
use crate::scripted_clock::ScriptedClock;
use crate::{
    ClickEffect, CommitClickRequest, LAB_RECORD_MARK_SCHEMA, LabOcr, MarkOutcome, MarkRequest,
    PlanClickRequest, RecordRect, RecordStartOptions, RecordStopOptions, RecordingLock,
    record_commit_click, record_mark, record_plan_click, record_start, record_stop,
};
use actingcommand_contract::{
    InputAction, InstanceFactContext, InstanceFactSnapshot, LabError, TaskOutcome,
};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_execution_kernel::{
    ContainedTaskRuntime, ContainedTaskTrace, InputFrameContext, ObservedFrame, OfflineDecision,
    RunParameters, SelectionState, SelectionStateRequest, simulate_contained_task_at,
};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use actingcommand_recognition_pack::{
    NnProviderRequest, NnProviderResult, OcrProviderRequest, OcrProviderResult,
    OcrProviderTextBlock, PackRect, VisionProvider, VisionProviderError, VisionProviderErrorCode,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_l1";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const NEXT_SEED: u64 = 0x0482_0001;
const MODEL_SHA256: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const LIST_MARK: &str = "list/page";
const SHOP_MARK: &str = "shop/page";
const SOLD_MARK: &str = "shop/sold";
// The select's on_empty key by default, its operation and its policy document.
const NOT_FOUND: &str = "neutral_task_not_found";
const SELECT_OPERATION: &str = "step_02_select";
const POLICY: &str = "resources/operations/neutral_task/policies/step_02_select.json";
const ROUNDS: u32 = 5;
const ROUND_MS: u64 = 20_000;

// The gray value of a marker pixel and the name the provider reads from it.
const ALPHA: u8 = 211;
const BRAVO: u8 = 212;
const MARKERS: [(u8, &str); 2] = [(ALPHA, "ALPHA"), (BRAVO, "BRAVO")];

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
const BALANCE_AREA: RecordRect = rect(30, 50, 4, 4);
const PATCH: RecordRect = rect(40, 46, 12, 12);
const SLOTS: [RecordRect; 2] = [rect(8, 8, 32, 32), rect(48, 8, 32, 32)];
const NAMES: [RecordRect; 2] = [rect(10, 28, 28, 8), rect(50, 28, 28, 8)];
const LEAVE_CLICK: RecordRect = rect(60, 40, 20, 16);
const CONFIRM_CLICK: RecordRect = rect(16, 20, 24, 16);

// Reads one block per marker pixel of the requested region at confidence 0.9; a region without a
// marker reads nothing, with no confidence.
#[derive(Debug)]
struct NamesOcr;

impl VisionProvider for NamesOcr {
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
        let (right, bottom) = (region.x + region.width, region.y + region.height);
        let mut blocks = Vec::new();
        for y in region.y..bottom {
            for x in region.x..right {
                let index = (y as usize * request.frame.width as usize + x as usize) * 3;
                let pixel = request.frame.rgb8_pixels.get(index).copied();
                if let Some((_, name)) = MARKERS.iter().find(|(value, _)| Some(*value) == pixel) {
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
                values[(46 + row) * width + 40 + column] = noise.between(1, 199);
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

// A loop of the steps `first` to `last`, five rounds of 20 s at most, with `continue` when given.
fn declared(first: u32, last: u32, continue_mark: Option<&str>) -> Value {
    let mut value = json!({"first": first, "last": last, "rounds_at_most": ROUNDS,
                           "round_ms": ROUND_MS});
    if let Some(mark) = continue_mark {
        value["continue"] = json!(mark);
    }
    value
}

// A state directory with an active session of `INSTANCE` and its Lab recording, before any step,
// with the scripted OCR provider. The lock is dropped before the directory.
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
            RecordingLock::acquire(&state, INSTANCE, "gate_l1", "Lab-CLI").expect("recording lock");
        record_start(
            &lock,
            &RecordStartOptions {
                game: Some("neutral".to_owned()),
                server: Some("test".to_owned()),
                locale: Some("en-US".to_owned()),
                ..RecordStartOptions::default()
            },
        )
        .expect("record start");
        Self {
            lock,
            ocr: LabOcr::with_provider(Arc::new(NamesOcr)),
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
        let list = screen(false, false, &[(LIST_AREA, 200)]);
        let shop = screen(false, true, &[(SHOP_AREA, 140)]);
        let dialog = screen(false, false, &[(TITLE_AREA, 120)]);
        let shop_again = screen(false, true, &[(SHOP_AREA, 140), (SOLD_AREA, 180)]);
        let list_again = screen(false, false, &[(LIST_AREA, 200), (BALANCE_AREA, 100)]);
        let next = screen(true, false, &[]);
        self.marked(json!({"frame": self.frame("list", &list),
                           "add": [color(LIST_MARK, LIST_AREA)],
                           "click": {"region": LEAVE_CLICK}}));
        self.marked(json!({"frame": self.frame("shop", &shop),
                           "add": [color(SHOP_MARK, SHOP_AREA)],
                           "select": select()}));
        self.press_open_step();
        self.marked(json!({"frame": self.frame("dialog", &dialog),
                           "add": [color("dialog/title", TITLE_AREA)],
                           "click": {"region": CONFIRM_CLICK}}));
        self.marked(json!({"frame": self.frame("shop_again", &shop_again),
                           "add": [color(SOLD_MARK, SOLD_AREA)],
                           "click": {"region": LEAVE_CLICK}}));
        self.marked(json!({"frame": self.frame("list_again", &list_again),
                           "add": [color("list/again", BALANCE_AREA)],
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

fn task(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    let bytes = entries
        .get(&format!("resources/operations/{TASK_ID}/task.json"))
        .expect("task.json");
    serde_json::from_slice(bytes).expect("task JSON")
}

// The operation of the task with the id `id`.
fn operation(task: &Value, id: &str) -> Value {
    task["operations"]
        .as_array()
        .and_then(|operations| operations.iter().find(|operation| operation["id"] == id))
        .cloned()
        .unwrap_or_else(|| panic!("no operation {id} in {task}"))
}

// The files of a package, the task's provenance without its generation time (the time the
// recording was last written, which every `record mark` changes).
fn without_generation_time(mut entries: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    for (name, bytes) in &mut entries {
        if !name.ends_with("/task.json") {
            continue;
        }
        let mut task: Value = serde_json::from_slice(bytes).expect("task JSON");
        task["provenance"]
            .as_object_mut()
            .expect("provenance")
            .remove("generated_at_unix_ms")
            .expect("the generation time");
        *bytes = serde_json::to_vec(&task).expect("task bytes");
    }
    entries
}

// The `loop_problem` of a `record_loop_invalid` refusal, its outcome carrying the same word.
fn problem(error: LabError) -> String {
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
    details["loop_problem"].as_str().expect("a word").to_owned()
}

// The brief's declaration-to-admission item: the loop of steps 2 to 3, the select step 2 opening
// each round and no continue, is declared on the stopped recording. record stop generates the
// entry task's loop from step_02_select to step_03_click without continue; the select operation
// declares its layout and policy and no on_empty; the scheduling outcome maps the usual ending
// alone, not the select's not-found key on its page; the select's on_empty_key is null in
// lab.selects and in the provenance; the step after the loop's last leaves the select's page; and
// the kernel's admission (the declaration gate, the loop rules and the select's) takes the package.
#[test]
fn l1_a_select_step_opens_each_round_without_continue_and_the_kernel_admits_the_package() {
    let recording = Recording::new();
    recording.stopped();

    let marked = recording.marked(json!({"loop": declared(2, 3, None)}));

    assert_eq!(marked["status"], "loop_declared", "{marked}");
    assert_eq!(marked["loop"], declared(2, 3, None), "{marked}");
    assert_eq!(recording.recording()["loop"], declared(2, 3, None));
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["loop"],
        json!({"first": SELECT_OPERATION, "last": "step_03_click",
               "rounds": {"at_most": ROUNDS}, "round_ms": ROUND_MS}),
        "{task}"
    );
    let select = operation(&task, SELECT_OPERATION);
    assert_eq!(
        select["select"],
        json!({"layout_id": "layout/step_02",
               "policy": {"path": "policies/step_02_select.json"}}),
        "{select}"
    );
    assert_eq!(select["from"], "step_02", "{select}");
    assert_eq!(
        task["scheduling_outcome"]["mappings"],
        json!([{"outcome_key": "neutral_task_done", "effect": "no_designated_effect",
                "terminal_pages": ["step_06"]}]),
        "{task}"
    );
    assert!(!task.to_string().contains(NOT_FOUND), "{task}");
    assert_eq!(lab["selects"][0]["op"], SELECT_OPERATION, "{lab}");
    assert_eq!(lab["selects"][0]["on_empty_key"], Value::Null, "{lab}");
    assert_eq!(
        task["provenance"]["steps"][1]["select"]["on_empty_key"],
        Value::Null,
        "{task}"
    );
    let back = operation(&task, "step_03_click");
    assert_eq!(back["to"], "step_02", "{back}");
    let leave = operation(&task, "step_04_click");
    assert_eq!(leave["from"], "step_02", "{leave}");
    assert_eq!(leave["to"], "step_05", "{leave}");
    assert!(!task.to_string().contains(SOLD_MARK), "{task}");
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's item on a select that does not open the loop: the loop of steps 1 to 4 with
// continue on the list's mark holds the select step 2 in its body; record stop generates it as the
// package without a loop did: the select operation with its on_empty, the same scheduling outcome
// (the not-found key on the select's page), the same layout, the same policy document byte for
// byte and the same lab.selects entry; the kernel's admission takes the package.
#[test]
fn l1_a_select_that_does_not_open_the_loop_is_generated_as_without_a_loop() {
    let recording = Recording::new();
    let before = recording.stopped();
    let entries_before = recording.package(&before);
    let task_before = task(&entries_before);
    assert_eq!(
        operation(&task_before, SELECT_OPERATION)["select"]["on_empty"],
        json!({"outcome_key": NOT_FOUND}),
        "{task_before}"
    );

    recording.marked(json!({"loop": declared(1, 4, Some(LIST_MARK))}));
    let lab = recording.stop();

    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(task["loop"]["first"], "step_01_click", "{task}");
    assert_eq!(task["loop"]["last"], "step_04_click", "{task}");
    assert_eq!(
        operation(&task, SELECT_OPERATION),
        operation(&task_before, SELECT_OPERATION)
    );
    assert_eq!(
        task["scheduling_outcome"], task_before["scheduling_outcome"],
        "{task}"
    );
    assert_eq!(
        task["candidate_layouts"], task_before["candidate_layouts"],
        "{task}"
    );
    assert_eq!(entries.get(POLICY), entries_before.get(POLICY));
    assert!(entries.contains_key(POLICY), "{:?}", entries.keys());
    assert_eq!(lab["selects"], before["selects"], "{lab}");
    assert_eq!(
        task["provenance"]["steps"][1]["select"], task_before["provenance"]["steps"][1]["select"],
        "{task}"
    );
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's refusal item: where step 2's select scrolls straight to the wanted item and declares
// no end mark (made one in the recording's file: the test has no list to scroll), it cannot open a
// loop, with or without continue: record_loop_invalid with loop_scan_end_absent naming step 2, and
// the recording is as it was.
#[test]
fn l1_a_scan_straight_to_the_wanted_item_without_an_end_cannot_open_a_loop() {
    let recording = Recording::new();
    recording.stopped();
    let path = recording_path(&recording.state(), RECORD_ID);
    let mut file = recording.recording();
    let declaration = &mut file["steps"][1]["select"]["declaration"];
    declaration
        .as_object_mut()
        .expect("the select's declaration")
        .remove("slots")
        .expect("the slots");
    declaration["rows"] = json!({"row": rect(8, 8, 72, 16), "anchor": rect(8, 8, 8, 8),
                                 "name": rect(20, 10, 40, 8)});
    declaration["scan"] = json!({"list": rect(4, 4, 88, 40), "start": rect(4, 4, 8, 4),
                                 "stop": "wanted"});
    fs::write(&path, serde_json::to_vec(&file).expect("recording JSON")).expect("recording file");
    let before = recording.recording_bytes();

    for continue_mark in [None, Some(SHOP_MARK)] {
        let error = recording
            .mark(json!({"loop": declared(2, 3, continue_mark)}))
            .expect_err("a scan without an end opens no loop");
        let details = error.details.clone().expect("details");
        assert_eq!(
            problem(error),
            LoopProblem::LoopScanEndAbsent.as_str(),
            "{continue_mark:?}"
        );
        assert_eq!(details["step"], 2, "{details}");
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }
}

// The brief's regeneration item: the package of the recording without a loop, the package with the
// loop opened by the select (another), and, the loop given up, the package generated before byte
// for byte but for its generation time.
#[test]
fn l1_giving_up_the_loop_gives_back_the_package_generated_before() {
    let recording = Recording::new();
    let generated = recording.stopped();
    let package = without_generation_time(recording.package(&generated));
    recording.marked(json!({"loop": declared(2, 3, None)}));
    let with_loop = recording.stop();
    assert_ne!(
        without_generation_time(recording.package(&with_loop)),
        package
    );

    let removed = recording.marked(json!({"remove_loop": true}));

    assert_eq!(removed["status"], "loop_removed", "{removed}");
    let regenerated = recording.stop();
    assert_eq!(regenerated["lab_status"], "regenerated", "{regenerated}");
    assert_eq!(
        without_generation_time(recording.package(&regenerated)),
        package
    );
}

// ---- LAB-SELECT-B ----------------------------------------------------------------------------

// The usual ending's key, an on_empty key of the agent's, and the instant of a kernel run's fact
// snapshot.
const DONE: &str = "neutral_task_done";
const SOLD_OUT: &str = "neutral_task_sold_out";
const NOW_UNIX_MS: u64 = 1_700_000_000_000;

// A loop as `declared` gives it, whose first step's empty decision ends the run.
fn ending_run(first: u32, last: u32, continue_mark: Option<&str>) -> Value {
    let mut value = declared(first, last, continue_mark);
    value["empty_ends_run"] = json!(true);
    value
}

// The select above whose wanted says a rule gives its variable, `item_a` pressed.
fn rule_given_select() -> Value {
    let mut select = select();
    select["wanted"] = json!({"name": "list_item", "given_by": "rule"});
    select
}

// The shop with the marker `markers[k]` in slot k, as `screen` draws the two names.
fn shop_showing(markers: [u8; 2]) -> Vec<u8> {
    let width = WIDTH as usize;
    let mut values = vec![BACKGROUND; width * HEIGHT as usize];
    for (slot, marker) in markers.iter().enumerate() {
        values[30 * width + 12 + 40 * slot] = *marker;
    }
    for row in SHOP_AREA.y..SHOP_AREA.y + SHOP_AREA.height {
        for column in SHOP_AREA.x..SHOP_AREA.x + SHOP_AREA.width {
            values[row as usize * width + column as usize] = 140;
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

// Whether the point `(x, y)` lies in `rect`.
fn inside(rect: RecordRect, x: i32, y: i32) -> bool {
    x >= rect.x && y >= rect.y && x < rect.x + rect.width && y < rect.y + rect.height
}

// A device for the kernel's interpreter (`PreparedContainedTask::run`): each capture shows the
// screen of the inputs sent so far, the last screen once they are spent; each input is kept and
// performs nothing; a select step's fact snapshot holds `values`, overlaid at `NOW_UNIX_MS` as the
// host overlays a run's values. Its clock moves only by the run's pauses.
struct Device {
    screens: Vec<Vec<u8>>,
    inputs: Vec<InputAction>,
    values: RunParameters,
    clock: ScriptedClock,
}

impl Device {
    fn new(screens: Vec<Vec<u8>>, values: RunParameters) -> Self {
        Self {
            screens,
            inputs: Vec::new(),
            values,
            clock: ScriptedClock::started(),
        }
    }
}

impl ContainedTaskRuntime for Device {
    type Error = &'static str;

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        let index = self.inputs.len().min(self.screens.len().saturating_sub(1));
        let png = self.screens.get(index).ok_or("no screen")?.clone();
        Frame::from_png(png, CaptureBackendName::AdbScreencap)
            .map(ObservedFrame::from)
            .map_err(|_| "a screen that does not decode")
    }

    fn selection_state(
        &mut self,
        request: SelectionStateRequest,
    ) -> Result<SelectionState, Self::Error> {
        let mut snapshot = InstanceFactSnapshot {
            snapshot_id: "lab.select.b".to_owned(),
            ledger_position: 1,
            context: InstanceFactContext {
                instance_id: INSTANCE.to_owned(),
                server_id: request.server,
                game_id: request.game,
            },
            records: Vec::new(),
        };
        self.values.overlay(&mut snapshot, NOW_UNIX_MS);
        Ok(SelectionState::Snapshot {
            snapshot,
            now_unix_ms: NOW_UNIX_MS,
        })
    }

    fn input(
        &mut self,
        action: InputAction,
        _frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inputs.push(action);
        Ok(())
    }

    fn record(&mut self, _trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        Ok(())
    }

    fn monotonic_now(&mut self) -> Instant {
        self.clock.now()
    }

    fn pause(&mut self, duration: Duration) {
        self.clock.pause(duration);
    }
}

// The usual ending's mapping and the mapping of the select's page, step 2's, to `key`.
fn keyed_mappings(key: &str) -> Value {
    json!([
        {"outcome_key": DONE, "effect": "no_designated_effect", "terminal_pages": ["step_06"]},
        {"outcome_key": key, "effect": "no_designated_effect", "terminal_pages": ["step_02"]}
    ])
}

// The brief's test 1: on the stopped recording, the loop of steps 1 to 4 that goes on while the
// list's mark shows, its first step a click, takes no empty_ends_run (record_loop_invalid,
// loop_empty_first, nothing written); the loop of steps 2 to 3, the select step 2 opening each
// round, takes it. record stop generates the entry task's loop as before, and the select operation
// with its on_empty, the default not-found key, and that key's mapping on the select's page, the
// loop page; the key in lab.selects and the provenance; the kernel's admission takes the package;
// and the kernel's interpreter, run over the list and then the shop with the wanted default
// `item_b` in no slot, presses step 1 alone and ends the run Completed on the loop page with the
// key after two steps: the step after the loop never runs.
#[test]
fn b1_a_loop_whose_empty_ends_the_run_generates_on_empty_and_a_run_ends_with_its_key() {
    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();
    let error = recording
        .mark(json!({"loop": ending_run(1, 4, Some(LIST_MARK))}))
        .expect_err("a loop whose first step is no select step");
    let details = error.details.clone().expect("details");
    assert_eq!(problem(error), LoopProblem::LoopEmptyFirst.as_str());
    assert_eq!(details["step"], 1, "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");

    let marked = recording.marked(json!({"loop": ending_run(2, 3, None)}));

    assert_eq!(marked["status"], "loop_declared", "{marked}");
    assert_eq!(marked["loop"], ending_run(2, 3, None), "{marked}");
    assert_eq!(recording.recording()["loop"], ending_run(2, 3, None));
    let lab = recording.stop();
    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["loop"],
        json!({"first": SELECT_OPERATION, "last": "step_03_click",
               "rounds": {"at_most": ROUNDS}, "round_ms": ROUND_MS}),
        "{task}"
    );
    let select = operation(&task, SELECT_OPERATION);
    assert_eq!(
        select["select"],
        json!({"layout_id": "layout/step_02",
               "policy": {"path": "policies/step_02_select.json"},
               "on_empty": {"outcome_key": NOT_FOUND}}),
        "{select}"
    );
    assert_eq!(
        task["scheduling_outcome"]["mappings"],
        keyed_mappings(NOT_FOUND),
        "{task}"
    );
    assert_eq!(lab["selects"][0]["on_empty_key"], NOT_FOUND, "{lab}");
    assert_eq!(
        task["provenance"]["steps"][1]["select"]["on_empty_key"], NOT_FOUND,
        "{task}"
    );
    let prepared = admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
    let list = screen(false, false, &[(LIST_AREA, 200)]);
    let mut device = Device::new(
        vec![list, shop_showing([ALPHA, ALPHA])],
        prepared.default_run_values(),
    );

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("the run: {error:?}"));

    assert_eq!(outcome.outcome, TaskOutcome::Success, "{outcome:?}");
    assert_eq!(
        outcome.selected_scheduling_outcome.as_deref(),
        Some(NOT_FOUND),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.final_page.as_deref(),
        Some("neutral/step_02"),
        "{outcome:?}"
    );
    assert_eq!(outcome.executed_steps, 2, "{outcome:?}");
    assert_eq!(device.inputs.len(), 1, "{:?}", device.inputs);
}

// The brief's test 2: the loop of steps 2 to 3 without empty_ends_run generates its select without
// on_empty, as L1's first test pins; declared with the member it generates another package;
// declared again with empty_ends_run false, and again without the member, it generates the first
// package byte for byte but for its generation time.
#[test]
fn b1_without_empty_ends_run_the_loop_is_generated_byte_for_byte_as_before() {
    let recording = Recording::new();
    recording.stopped();
    recording.marked(json!({"loop": declared(2, 3, None)}));
    let entries = recording.package(&recording.stop());
    assert_eq!(
        operation(&task(&entries), SELECT_OPERATION)["select"].get("on_empty"),
        None
    );
    let package = without_generation_time(entries);

    recording.marked(json!({"loop": ending_run(2, 3, None)}));
    let with_member = without_generation_time(recording.package(&recording.stop()));
    assert_ne!(with_member, package);

    let mut not_given = declared(2, 3, None);
    not_given["empty_ends_run"] = json!(false);
    recording.marked(json!({"loop": not_given}));
    let given_false = without_generation_time(recording.package(&recording.stop()));
    assert_eq!(given_false, package);

    recording.marked(json!({"loop": declared(2, 3, None)}));
    assert_eq!(recording.recording()["loop"], declared(2, 3, None));
    let again = without_generation_time(recording.package(&recording.stop()));
    assert_eq!(again, package);
}

// The brief's test 3: on the stopped recording whose loop of steps 2 to 3 gives empty_ends_run,
// the select of step 2 declared again with each form of on_empty_key is taken or refused as on the
// same recording without a loop: a key out of its grammar (on_empty_key_invalid) and the usual
// ending's key (on_empty_key_reserved) are record_select_invalid, nothing written; a key of its own
// is the select's on_empty and the mapping of its page; no key is the default not-found key; and
// lab.selects carries the key alike.
#[test]
fn b1_each_form_of_the_on_empty_key_is_taken_or_refused_as_outside_a_loop() {
    let plain = Recording::new();
    plain.stopped();
    let looped = Recording::new();
    looped.stopped();
    looped.marked(json!({"loop": ending_run(2, 3, None)}));
    let declared_again = |key: Option<&str>| {
        let mut select = select();
        if let Some(key) = key {
            select["on_empty_key"] = json!(key);
        }
        json!({"step": 2, "select": select})
    };

    for (key, word) in [
        ("Sold Out", "on_empty_key_invalid"),
        (DONE, "on_empty_key_reserved"),
    ] {
        for recording in [&plain, &looped] {
            let before = recording.recording_bytes();
            let error = recording
                .mark(declared_again(Some(key)))
                .expect_err("a key the select does not take");
            assert_eq!(
                error.code,
                LabCode::RecordSelectInvalid.as_str(),
                "{key}: {} {:?}",
                error.message,
                error.details
            );
            let details = error.details.expect("details");
            assert_eq!(details["select_problem"], word, "{key}: {details}");
            assert_eq!(
                details["outcome"]["values"]["select_problem"], word,
                "{key}: {details}"
            );
            assert_eq!(
                recording.recording_bytes(),
                before,
                "{key}: nothing written"
            );
        }
    }

    for (key, expected) in [(Some(SOLD_OUT), SOLD_OUT), (None, NOT_FOUND)] {
        let mut mappings = Vec::new();
        for recording in [&plain, &looped] {
            recording.marked(declared_again(key));
            let lab = recording.stop();
            assert_eq!(lab["lab_status"], "regenerated", "{lab}");
            let task = task(&recording.package(&lab));
            let select = operation(&task, SELECT_OPERATION);
            assert_eq!(
                select["select"]["on_empty"],
                json!({"outcome_key": expected}),
                "{select}"
            );
            assert_eq!(lab["selects"][0]["on_empty_key"], expected, "{lab}");
            mappings.push(task["scheduling_outcome"]["mappings"].clone());
        }
        assert_eq!(mappings[0], keyed_mappings(expected), "{expected}");
        assert_eq!(mappings[1], mappings[0], "{expected}");
    }
}

// The brief's test 4 for fixed slots: a recording of two steps, the shop's select (step 1), whose
// wanted says a rule gives its variable and which presses item_a, then the next screen. The
// mark-time self-test passes, the decision on the shop frame read with the package's own policy
// being the pressed name's, slot 0: the self-test tried the variable at the pressed name. record
// stop generates the variable `ordered` with given_by rule and no default, min_count 1 and
// max_count 2 (two names); the first decision is the tap inside slot 0, which the offline
// simulation makes only when it is handed the value, and item 8's decisions the same; the kernel's
// admission takes the package, and its interpreter, the run handed ["item_a"], taps inside slot 0
// once and completes on the next screen. A run the rule gives nothing is the kernel's to refuse:
// the offline simulation refuses it before any capture, contained_task_variable_value_missing with
// the variable's name.
#[test]
fn b2_a_fixed_slot_select_whose_variable_a_rule_gives_is_tried_at_the_pressed_name() {
    let recording = Recording::new();
    let shop = screen(false, true, &[(SHOP_AREA, 140)]);
    let next = screen(true, false, &[]);
    let marked = recording.marked(json!({"frame": recording.frame("shop", &shop),
                                         "add": [color(SHOP_MARK, SHOP_AREA)],
                                         "select": rule_given_select()}));
    let selected = json!({"result": "selected", "slot": 0});
    let self_test = &marked["select"]["self_test"];
    assert_eq!(self_test["status"], "passed", "{marked}");
    assert_eq!(self_test["frames"][0]["default"], selected, "{marked}");
    assert_eq!(self_test["frames"][0]["pressed"], selected, "{marked}");
    recording.press_open_step();
    recording.marked(json!({"frame": recording.frame("next", &next),
                           "add": [template("ui/next", PATCH)]}));

    let lab = recording.stop();

    assert_eq!(lab["lab_status"], "generated", "{lab}");
    let entries = recording.package(&lab);
    let control: Value = serde_json::from_slice(entries.get("control.json").expect("control.json"))
        .expect("control JSON");
    let variable = &control["variables"][0];
    assert_eq!(variable["name"], "list_item", "{variable}");
    assert_eq!(variable["type"], "ordered", "{variable}");
    assert_eq!(variable["min_count"], 1, "{variable}");
    assert_eq!(variable["max_count"], 2, "{variable}");
    assert_eq!(variable["given_by"], "rule", "{variable}");
    assert_eq!(variable.get("default"), None, "{variable}");
    assert_eq!(
        variable["options"].as_array().map(Vec::len),
        Some(2),
        "{variable}"
    );
    let decision = &lab["first_decision"];
    assert_eq!(decision["status"], "would_click", "{lab}");
    assert_eq!(decision["operation_label"], "step_01_select", "{lab}");
    assert_eq!(decision["slot"], 0, "{lab}");
    let checked = &lab["selects"][0];
    assert_eq!(
        checked["wanted"],
        json!({"name": "list_item", "given_by": "rule"}),
        "{checked}"
    );
    assert_eq!(checked["frames"][0]["default"], selected, "{checked}");
    let prepared = admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
    let given = prepared
        .given_variable_values(&[("list_item".to_owned(), json!(["item_a"]))])
        .expect("the pressed name is a value of the variable");
    let mut device = Device::new(
        vec![shop.clone(), next],
        prepared.default_run_parameters().with_variables(given),
    );

    let outcome = prepared
        .run(&mut device)
        .unwrap_or_else(|error| panic!("the run: {error:?}"));

    assert_eq!(outcome.outcome, TaskOutcome::Success, "{outcome:?}");
    assert_eq!(
        outcome.final_page.as_deref(),
        Some("neutral/step_02"),
        "{outcome:?}"
    );
    match device.inputs.as_slice() {
        [InputAction::Tap { x, y }] => assert!(inside(SLOTS[0], *x, *y), "({x}, {y})"),
        other => panic!("one tap, got {other:?}"),
    }

    let frame = Frame::from_png(shop, CaptureBackendName::AdbScreencap).expect("the shop frame");
    let simulated =
        simulate_contained_task_at(&prepared, vec![frame], NOW_UNIX_MS).expect("a simulation");
    assert_eq!(simulated.capture_count, 0, "{:?}", simulated.decision);
    match &simulated.decision {
        OfflineDecision::Refused { code, detail, .. } => {
            assert_eq!(code.as_str(), "contained_task_variable_value_missing");
            assert_eq!(detail.as_deref(), Some("variable_name=list_item"));
        }
        other => panic!("a refused run, got {other:?}"),
    }
}

// The brief's test 5: a select whose wanted gives given_by rule beside a default, beside fixed
// names, or without a pressed name is validation_failed, and nothing is written.
#[test]
fn b2_given_by_beside_a_default_or_fixed_names_or_without_pressed_is_refused() {
    let recording = Recording::new();
    let frame = recording.frame("shop", &screen(false, true, &[(SHOP_AREA, 140)]));
    let mut with_default = rule_given_select();
    with_default["wanted"]["default"] = json!("item_b");
    let mut with_fixed = rule_given_select();
    with_fixed["wanted"]["fixed"] = json!(["item_b"]);
    let mut without_pressed = rule_given_select();
    without_pressed
        .as_object_mut()
        .expect("the select")
        .remove("pressed")
        .expect("the pressed name");
    let before = recording.recording_bytes();

    for (what, select) in [
        ("a default", with_default),
        ("fixed names", with_fixed),
        ("no pressed name", without_pressed),
    ] {
        let error = recording
            .mark(json!({"frame": frame.as_str(),
                         "add": [color(SHOP_MARK, SHOP_AREA)],
                         "select": select}))
            .expect_err(what);
        assert_eq!(error.code, "validation_failed", "{what}: {}", error.message);
        assert!(
            error.message.contains("given_by"),
            "{what}: {}",
            error.message
        );
        assert_eq!(
            recording.recording_bytes(),
            before,
            "{what}: nothing written"
        );
    }
}
