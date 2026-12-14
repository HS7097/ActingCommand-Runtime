// SPDX-License-Identifier: AGPL-3.0-only

// #506 T2 (0.12.109; contracts/lab-recording.md, "Inserting a press before a step after stop";
// contracts/linear-steps.md, "Pressing on one page" and "The maximum"): a stopped recording takes a
// press step on the page of one of its recorded steps, before that step's effect, from a frame it
// stored or a PNG of its size, without recording again; record stop generates it as a press step
// that stays on that page (presses {"maximum": true} or a number), which the declaration gate and
// admission of 0.12.108 take, and lists it as needing review; giving it up gives back the package
// generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60). The list (step 1) is flat; its color mark
// `state/list` (2, 50, 4, 4) recognizes it, and it is left at (8, 8, 32, 32). The dialog (step 2)
// carries a square of gray 120 at (20, 50, 4, 4), its color mark `dialog/title`, and the control
// that sets its quantity to the most, a square of gray 180 at (70, 10, 4, 4); it is confirmed at
// (16, 20, 24, 16). The next screen (step 3, the usual ending) carries a noise patch at (40, 46, 12,
// 12), its template `ui/next`. The press step's mark is the control's color, `dialog/max`, and it
// presses (66, 6, 12, 12). There is no OCR model and no device; the tests sleep nowhere and read no
// clock. Every expected value comes from the brief's and the contracts' lines and the values above.

use crate::codes::{InsertBeforeProblem, LabCode};
use crate::recording::crosscheck::admit;
use crate::recording::store::{hex_sha256, old_record_path, recording_path};
use crate::{
    LAB_RECORD_MARK_SCHEMA, LabOcr, MarkOutcome, MarkRequest, RecordRect, RecordStartOptions,
    RecordStopOptions, RecordingLock, record_mark, record_start, record_status, record_stop,
};
use actingcommand_contract::LabError;
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_pack_containment::{
    ContainmentLimits, ContentContainer, expand_content_container,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tempfile::TempDir;

const INSTANCE: &str = "neutral.instance";
const RECORD_ID: &str = "record_t2";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const NEXT_SEED: u64 = 0x0506_0002;
const TITLE_GRAY: u8 = 120;
const MAX_GRAY: u8 = 180;
const MAX_MARK: &str = "dialog/max";
// The pages record stop names: the list, the dialog (package step 3 once the press step is
// package step 2) and the next screen.
const DIALOG_PAGE: &str = "step_03";

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

// The list's mark and click, the dialog's title, its confirm click and its control, the control's
// press, the next screen's noise patch.
const LIST_AREA: RecordRect = rect(2, 50, 4, 4);
const LIST_CLICK: RecordRect = rect(8, 8, 32, 32);
const TITLE_AREA: RecordRect = rect(20, 50, 4, 4);
const CONFIRM_CLICK: RecordRect = rect(16, 20, 24, 16);
const MAX_AREA: RecordRect = rect(70, 10, 4, 4);
const MAX_CLICK: RecordRect = rect(66, 6, 12, 12);
const PATCH: RecordRect = rect(40, 46, 12, 12);

// A deterministic generator of neutral gray noise.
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

// A flat screen with, when `patch`, the noise patch, and each of `squares` in its gray, as a PNG.
fn screen(patch: bool, squares: &[(RecordRect, u8)]) -> Vec<u8> {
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

fn list() -> Vec<u8> {
    screen(false, &[])
}

fn dialog() -> Vec<u8> {
    screen(false, &[(TITLE_AREA, TITLE_GRAY), (MAX_AREA, MAX_GRAY)])
}

fn next() -> Vec<u8> {
    screen(true, &[])
}

fn color(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "color", "region": area})
}

fn template(id: &str, area: RecordRect) -> Value {
    json!({"id": id, "family": "template", "region": area, "search": area})
}

fn request(mut value: Value) -> MarkRequest {
    value["schema_version"] = json!(LAB_RECORD_MARK_SCHEMA);
    serde_json::from_value(value).expect("a record mark request")
}

fn outcome_json(outcome: &MarkOutcome) -> Value {
    serde_json::to_value(outcome).expect("outcome JSON")
}

// A state directory with an active session of `INSTANCE` and its Lab recording, before any step,
// without an OCR model. The lock is dropped before the directory.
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
            RecordingLock::acquire(&state, INSTANCE, "gate_t2", "Lab-CLI").expect("recording lock");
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
            ocr: LabOcr::from_vision_root(&temp.path().join("no-vision")),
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

    // The path: step 1, the list with its mark and its click; step 2, the dialog with its title
    // and its confirm click; step 3, the next screen with its template, the usual ending.
    fn record_path(&self) {
        for (name, value) in [
            (
                "step 1",
                json!({"frame": self.frame("list", &list()),
                       "add": [color("state/list", LIST_AREA)],
                       "click": {"region": LIST_CLICK}}),
            ),
            (
                "step 2",
                json!({"frame": self.frame("dialog", &dialog()),
                       "add": [color("dialog/title", TITLE_AREA)],
                       "click": {"region": CONFIRM_CLICK}}),
            ),
            (
                "step 3",
                json!({"frame": self.frame("next", &next()),
                       "add": [template("ui/next", PATCH)]}),
            ),
        ] {
            self.mark(value).unwrap_or_else(|error| {
                panic!("record mark of {name}: {} {:?}", error.code, error.details)
            });
        }
    }

    fn stop(&self) -> Result<Value, LabError> {
        record_stop(&self.lock, &RecordStopOptions::default(), &self.ocr).map(|outcome| {
            let mut lab = serde_json::to_value(&outcome.lab).expect("lab JSON");
            lab["lab_status"] = json!(outcome.lab_status);
            lab
        })
    }

    fn stopped_again(&self) -> Value {
        self.stop()
            .unwrap_or_else(|error| panic!("record stop: {} {:?}", error.code, error.details))
    }

    // The path recorded and stopped (generated), then the session file stopped as the command
    // leaves it, so that the stopped recording takes `record mark` ("Marking after stop").
    fn stopped(&self) -> Value {
        self.record_path();
        let lab = self.stopped_again();
        assert_eq!(lab["lab_status"], "generated", "{lab}");
        let path = old_record_path(&self.state(), INSTANCE);
        let mut session: Value =
            serde_json::from_slice(&fs::read(&path).expect("session file")).expect("session");
        session["status"] = json!("stopped");
        fs::write(&path, serde_json::to_vec(&session).expect("session JSON"))
            .expect("session file");
        lab
    }

    // The request of the press step before `step`: the dialog's frame as a PNG, the control's
    // mark, its press and `presses`.
    fn insert(&self, step: u32, presses: Value) -> Value {
        json!({"insert_before": {"step": step, "frame": self.frame("caller_dialog", &dialog()),
                                  "add": [color(MAX_MARK, MAX_AREA)],
                                  "click": {"region": MAX_CLICK}, "presses": presses}})
    }

    // The press step of the maximum before step 2.
    fn insert_maximum(&self) -> MarkOutcome {
        self.mark(self.insert(2, json!({"maximum": true})))
            .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details))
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

    // The serial numbers of the steps `record status` lists, in its order, with their package
    // numbers.
    fn status_steps(&self) -> Vec<(Value, Value)> {
        let status = record_status(&self.state(), INSTANCE)
            .unwrap_or_else(|error| panic!("record status: {} {:?}", error.code, error.details));
        let status = serde_json::to_value(status).expect("status JSON");
        status["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("no steps in {status}"))
            .iter()
            .map(|step| (step["index"].clone(), step["artifact_step"].clone()))
            .collect()
    }
}

fn task(entries: &BTreeMap<String, Vec<u8>>) -> Value {
    let bytes = entries
        .get(&format!("resources/operations/{TASK_ID}/task.json"))
        .expect("task.json");
    serde_json::from_slice(bytes).expect("task JSON")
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

// The `insert_before_problem` of a `record_insert_before_invalid` refusal, its outcome carrying the
// same word.
fn problem(error: LabError) -> String {
    assert_eq!(
        error.code,
        LabCode::RecordInsertBeforeInvalid.as_str(),
        "{}: {:?}",
        error.message,
        error.details
    );
    let details = error.details.expect("details");
    assert_eq!(
        details["outcome"]["values"]["insert_before_problem"], details["insert_before_problem"],
        "{details}"
    );
    details["insert_before_problem"]
        .as_str()
        .expect("a word")
        .to_owned()
}

// The operations of a task, in the package's order.
fn operations(task: &Value) -> Vec<Value> {
    task["operations"]
        .as_array()
        .unwrap_or_else(|| panic!("no operations in {task}"))
        .clone()
}

// The brief's `--maximum` item and the S4 rules: a press step of the maximum inserted before step 2
// from a PNG: status press_step_inserted, the next serial number 4, inserted before step 2, closed,
// its click declared, its mark self-tested on its frame and on step 2's one live frame (two
// frames), its frame f0004 alone kept in the recording; record status lists 1, 4, 2, 3 numbered 1 to
// 4. record stop generates the press step between the list's operation and the dialog's: package
// step 2, step_02_press, from and to the dialog's page step_03 (its expect_after too), the press's
// rectangle, presses {"maximum": true}, no retry, guarded by its own mark; the dialog's page is the
// only page between the list's and the next screen's, no page step_02; its provenance names step 2
// and its presses, and its click needs review, as lab.steps_needing_review lists it. The kernel's
// admission (the 0.12.108 declaration gate and the linear rules) takes the package.
#[test]
fn t2_a_maximum_press_inserted_before_a_step_is_generated_on_its_page_and_admitted() {
    let recording = Recording::new();
    recording.stopped();

    let marked = outcome_json(&recording.insert_maximum());

    assert_eq!(marked["status"], "press_step_inserted", "{marked}");
    assert_eq!(marked["after_stop"], json!(true), "{marked}");
    assert_eq!(marked["step"], 4, "{marked}");
    assert_eq!(marked["step_state"]["inserted_before"], 2, "{marked}");
    assert_eq!(
        marked["step_state"]["presses"],
        json!({"maximum": true}),
        "{marked}"
    );
    assert_eq!(marked["step_state"]["closed"], json!(true), "{marked}");
    assert_eq!(marked["step_state"]["effect"], "click_declared", "{marked}");
    assert_eq!(marked["step_state"]["frames"], 1, "{marked}");
    assert_eq!(marked["marks"][0]["id"], MAX_MARK, "{marked}");
    assert_eq!(
        marked["marks"][0]["self_test"]["status"], "passed",
        "{marked}"
    );
    assert_eq!(marked["marks"][0]["self_test"]["frames"], 2, "{marked}");
    let stored = recording.recording();
    let step = &stored["steps"][3];
    assert_eq!(step["index"], 4, "{stored}");
    assert_eq!(step["inserted_before"], 2, "{stored}");
    assert_eq!(step["presses"], json!({"maximum": true}), "{stored}");
    assert_eq!(step["closed_by"], "author", "{stored}");
    assert_eq!(step["frames"].as_array().map(Vec::len), Some(1), "{stored}");
    assert_eq!(step["frames"][0]["frame_id"], "f0004", "{stored}");
    assert_eq!(step["frames"][0]["role"], "primary", "{stored}");
    assert_eq!(
        step["frames"][0]["sha256"],
        hex_sha256(&dialog()),
        "{stored}"
    );
    assert_eq!(
        recording.status_steps(),
        [
            (json!(1), json!(1)),
            (json!(4), json!(2)),
            (json!(2), json!(3)),
            (json!(3), json!(4))
        ]
    );

    let lab = recording.stopped_again();

    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    let operations = operations(&task);
    assert_eq!(operations.len(), 3, "{task}");
    assert_eq!(task["max_steps"], 3, "{task}");
    assert_eq!(operations[0]["id"], "step_01_click", "{task}");
    assert_eq!(operations[0]["to"], DIALOG_PAGE, "{task}");
    let press = &operations[1];
    assert_eq!(press["id"], "step_02_press", "{press}");
    assert_eq!(press["from"], DIALOG_PAGE, "{press}");
    assert_eq!(press["to"], DIALOG_PAGE, "{press}");
    assert_eq!(press["expect_after"]["page_id"], DIALOG_PAGE, "{press}");
    assert_eq!(
        press["click"],
        json!({"kind": "rect", "x": 66, "y": 6, "width": 12, "height": 12}),
        "{press}"
    );
    assert_eq!(press["presses"], json!({"maximum": true}), "{press}");
    assert_eq!(press.get("retryable"), None, "{press}");
    assert_eq!(press["guard"]["page_id"], DIALOG_PAGE, "{press}");
    assert_eq!(press["guard"]["target_id"], MAX_MARK, "{press}");
    assert_eq!(operations[2]["id"], "step_03_click", "{task}");
    assert_eq!(operations[2]["from"], DIALOG_PAGE, "{task}");
    assert_eq!(operations[2]["to"], "step_04", "{task}");
    assert_eq!(operations[2].get("presses"), None, "{task}");
    assert_eq!(
        lab["pages"],
        json!(["step_01", DIALOG_PAGE, "step_04"]),
        "{lab}"
    );
    assert_eq!(task["page_rules"].get("step_02"), None, "{task}");
    let provenance = &task["provenance"]["steps"][1];
    assert_eq!(provenance["record_index"], 4, "{provenance}");
    assert_eq!(provenance["inserted_before"], 2, "{provenance}");
    assert_eq!(
        provenance["presses"],
        json!({"maximum": true}),
        "{provenance}"
    );
    assert_eq!(
        provenance["click"]["needs_review"],
        json!(true),
        "{provenance}"
    );
    assert_eq!(
        lab["steps_needing_review"],
        json!([{"step": 2, "record_index": 4}]),
        "{lab}"
    );
    for (name, bytes) in &entries {
        assert!(
            !String::from_utf8_lossy(bytes).contains("caller_dialog"),
            "{name} names the caller's frame file"
        );
    }
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's `--presses 3` item: a press step of three presses inserted before step 2 from the
// frame the recording stored for step 2 (frame_id f0002, read back as stored, a frame entry of its
// own, f0004, of the same bytes): record stop generates step_02_press on the dialog's page with
// presses 3, and the kernel's admission takes it.
#[test]
fn t2_presses_three_from_a_stored_frame_generates_a_press_step_of_three_presses() {
    let recording = Recording::new();
    recording.stopped();

    let marked = outcome_json(
        &recording
            .mark(json!({"insert_before": {"step": 2, "frame_id": "f0002",
                                           "add": [color(MAX_MARK, MAX_AREA)],
                                           "click": {"region": MAX_CLICK}, "presses": 3}}))
            .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details)),
    );

    assert_eq!(marked["status"], "press_step_inserted", "{marked}");
    assert_eq!(marked["step_state"]["presses"], 3, "{marked}");
    assert_eq!(marked["frame"]["frame_id"], "f0004", "{marked}");
    assert_eq!(marked["frame"]["sha256"], hex_sha256(&dialog()), "{marked}");
    let lab = recording.stopped_again();
    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    let operations = operations(&task);
    assert_eq!(operations.len(), 3, "{task}");
    assert_eq!(operations[1]["id"], "step_02_press", "{task}");
    assert_eq!(operations[1]["from"], DIALOG_PAGE, "{task}");
    assert_eq!(operations[1]["to"], DIALOG_PAGE, "{task}");
    assert_eq!(operations[1]["presses"], 3, "{task}");
    assert_eq!(task["provenance"]["steps"][1]["presses"], 3, "{task}");
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's seven refusals, each with its word and nothing written: recording_active (an
// insertion on an active recording); with_other_change (beside a step's member, naming it);
// step_unknown (a serial number no step has); step_first (step 1, which no step before it enters);
// no_marks; no_effect (no click); step_application (step 2 as an application step, its application
// operation declared in place of its click: the test has no device, so the recording's file says
// it).
#[test]
fn t2_each_insert_before_problem_is_refused_with_its_word() {
    let active = Recording::new();
    active.record_path();
    let before = active.recording_bytes();
    let error = active
        .mark(active.insert(2, json!({"maximum": true})))
        .expect_err("an active recording");
    assert_eq!(
        problem(error),
        InsertBeforeProblem::RecordingActive.as_str()
    );
    assert_eq!(active.recording_bytes(), before, "nothing written");

    let recording = Recording::new();
    recording.stopped();
    let before = recording.recording_bytes();
    let mut with_step = recording.insert(2, json!({"maximum": true}));
    with_step["step"] = json!(2);
    let error = recording
        .mark(with_step)
        .expect_err("an insertion stands alone");
    let details = error.details.clone().expect("details");
    assert_eq!(
        problem(error),
        InsertBeforeProblem::WithOtherChange.as_str()
    );
    assert_eq!(details["members"], json!(["step"]), "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");
    let mut no_marks = recording.insert(2, json!(3));
    no_marks["insert_before"]["add"] = json!([]);
    let mut no_click = recording.insert(2, json!(3));
    let removed = no_click["insert_before"]
        .as_object_mut()
        .expect("insert_before")
        .remove("click");
    assert!(removed.is_some(), "{no_click}");
    for (value, word) in [
        (
            recording.insert(9, json!({"maximum": true})),
            InsertBeforeProblem::StepUnknown,
        ),
        (
            recording.insert(1, json!({"maximum": true})),
            InsertBeforeProblem::StepFirst,
        ),
        (no_marks, InsertBeforeProblem::NoMarks),
        (no_click, InsertBeforeProblem::NoEffect),
    ] {
        let error = recording
            .mark(value)
            .expect_err("the insertion cannot hold");
        assert_eq!(problem(error), word.as_str());
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }

    // Step 2 as an application step, its application operation in place of its click.
    let path = recording_path(&recording.state(), RECORD_ID);
    let mut file = recording.recording();
    file["steps"][1]["click"] = Value::Null;
    file["steps"][1]["application"] = json!({"action": "restart", "cli_verb": "restart",
        "source": "declared", "executed": null, "attempts": [], "needs_review": false});
    fs::write(&path, serde_json::to_vec(&file).expect("recording JSON")).expect("recording file");
    let application = recording.recording_bytes();
    let error = recording
        .mark(recording.insert(2, json!({"maximum": true})))
        .expect_err("an application step");
    assert_eq!(
        problem(error),
        InsertBeforeProblem::StepApplication.as_str()
    );
    assert_eq!(recording.recording_bytes(), application, "nothing written");
}

// The brief's regeneration item: the press step stays in the recording and in the package when the
// stopped recording is marked again and record stop generates its package again: the operations of
// the second package are those of the first, the press step among them.
#[test]
fn t2_the_press_step_stays_when_the_package_is_generated_again() {
    let recording = Recording::new();
    recording.stopped();
    recording.insert_maximum();
    let first = recording.stopped_again();
    let first_operations = operations(&task(&recording.package(&first)));
    assert_eq!(first_operations[1]["id"], "step_02_press");

    recording
        .mark(json!({"step": 1, "add": [color("state/corner", rect(90, 58, 4, 4))]}))
        .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details));
    let again = recording.stopped_again();

    assert_eq!(again["lab_status"], "regenerated", "{again}");
    let stored = recording.recording();
    assert_eq!(stored["steps"][3]["inserted_before"], 2, "{stored}");
    assert_eq!(stored["steps"][3]["dropped"], json!(false), "{stored}");
    let entries = recording.package(&again);
    assert_eq!(operations(&task(&entries)), first_operations);
    assert_eq!(
        again["steps_needing_review"],
        json!([{"step": 2, "record_index": 4}]),
        "{again}"
    );
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's removal item: remove_inserted gives the press step up as R4's: status
// press_step_removed, the step dropped and kept in the file, record status listing it where it
// stood without a package number, and record stop generates the package it generated before the
// insertion byte for byte but for its generation time; the package with the press step was another.
#[test]
fn t2_giving_up_the_press_step_gives_back_the_package_generated_before() {
    let recording = Recording::new();
    let generated = recording.stopped();
    let package = without_generation_time(recording.package(&generated));
    recording.insert_maximum();
    let with_press = recording.stopped_again();
    assert_ne!(
        without_generation_time(recording.package(&with_press)),
        package
    );

    let removed = outcome_json(
        &recording
            .mark(json!({"remove_inserted": 4}))
            .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details)),
    );

    assert_eq!(removed["status"], "press_step_removed", "{removed}");
    assert_eq!(removed["step"], 4, "{removed}");
    let stored = recording.recording();
    assert_eq!(stored["steps"][3]["index"], 4, "{stored}");
    assert_eq!(stored["steps"][3]["dropped"], json!(true), "{stored}");
    assert_eq!(
        recording.status_steps(),
        [
            (json!(1), json!(1)),
            (json!(4), Value::Null),
            (json!(2), json!(2)),
            (json!(3), json!(3))
        ]
    );
    let regenerated = recording.stopped_again();
    assert_eq!(regenerated["lab_status"], "regenerated", "{regenerated}");
    assert_eq!(
        without_generation_time(recording.package(&regenerated)),
        package
    );
    assert_eq!(
        regenerated["steps_needing_review"],
        json!([]),
        "{regenerated}"
    );
}

// The brief's last item: a recording that never took a press step has neither member anywhere: not
// in recording.json, not in record status, not in the package's task; no operation presses, and no
// step needs review.
#[test]
fn t2_a_recording_without_a_press_step_is_as_before() {
    let recording = Recording::new();
    let lab = recording.stopped();

    let text = String::from_utf8(recording.recording_bytes()).expect("recording text");
    assert!(!text.contains("inserted_before"), "{text}");
    assert!(!text.contains("presses"), "{text}");
    let status = serde_json::to_value(
        record_status(&recording.state(), INSTANCE)
            .unwrap_or_else(|error| panic!("record status: {} {:?}", error.code, error.details)),
    )
    .expect("status JSON");
    assert!(!status.to_string().contains("inserted_before"), "{status}");
    assert!(!status.to_string().contains("presses"), "{status}");
    let task = task(&recording.package(&lab));
    assert!(!task.to_string().contains("inserted_before"), "{task}");
    assert!(!task.to_string().contains("presses"), "{task}");
    assert!(!task.to_string().contains("_press\""), "{task}");
    assert_eq!(lab["steps_needing_review"], json!([]), "{lab}");
}
