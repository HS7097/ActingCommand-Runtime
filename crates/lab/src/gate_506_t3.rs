// SPDX-License-Identifier: AGPL-3.0-only

// #506 T3 (0.12.109; contracts/lab-recording.md, "Declaring a loop after stop";
// contracts/linear-steps.md, "A bounded loop"): a stopped recording declares a bounded loop over
// steps of its path, and record stop generates the entry task's loop with the package, the step
// after the loop's last taking the loop page; the kernel's loop rules the recording decides refuse
// a declaration by their words, nothing written; the loop stays when the package is generated
// again, and giving it up gives back the package generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60). The list (step 1) carries a square of gray
// 200 at (2, 50, 4, 4), its color mark `state/list`, and a balance square of gray 90 at (50, 30, 4,
// 4); it is left at (8, 8, 32, 32). The dialog (step 2) carries a square of gray 120 at (20, 50, 4,
// 4), its color mark `dialog/title`; it is confirmed at (16, 20, 24, 16), back to the list. The list
// again (step 3) carries the list's square, its own color mark `again/list` on it, and the balance
// square in gray 100; it is left for good at (60, 40, 20, 16). The next screen (step 4, the usual
// ending) carries a noise patch at (40, 46, 12, 12), its template `ui/next`. In the recording that
// does not come back, step 3 is another screen, a square of gray 180 at (70, 10, 4, 4), its color
// mark `else/mark`. There is no OCR model and no device; the tests sleep nowhere and read no clock.
// Every expected value comes from the brief's and the contracts' lines and the values above.

use crate::codes::{LabCode, LoopProblem};
use crate::recording::crosscheck::admit;
use crate::recording::store::{old_record_path, recording_path};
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
const RECORD_ID: &str = "record_t3";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const NEXT_SEED: u64 = 0x0506_0003;
const LIST_GRAY: u8 = 200;
const TITLE_GRAY: u8 = 120;
const OTHER_GRAY: u8 = 180;
const LIST_MARK: &str = "state/list";
const AGAIN_MARK: &str = "again/list";
// The loop page, the list's (package step 1), and the pages record stop names.
const LOOP_PAGE: &str = "step_01";
const ROUNDS: u32 = 5;
const ROUND_MS: u64 = 20_000;

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

// The list's mark and click, the balance square, the dialog's title and its confirm click, the
// click that leaves the list, the other screen's square, the next screen's noise patch.
const LIST_AREA: RecordRect = rect(2, 50, 4, 4);
const LIST_CLICK: RecordRect = rect(8, 8, 32, 32);
const BALANCE_AREA: RecordRect = rect(50, 30, 4, 4);
const TITLE_AREA: RecordRect = rect(20, 50, 4, 4);
const CONFIRM_CLICK: RecordRect = rect(16, 20, 24, 16);
const LEAVE_CLICK: RecordRect = rect(60, 40, 20, 16);
const OTHER_AREA: RecordRect = rect(70, 10, 4, 4);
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
    screen(false, &[(LIST_AREA, LIST_GRAY), (BALANCE_AREA, 90)])
}

fn dialog() -> Vec<u8> {
    screen(false, &[(TITLE_AREA, TITLE_GRAY)])
}

fn list_again() -> Vec<u8> {
    screen(false, &[(LIST_AREA, LIST_GRAY), (BALANCE_AREA, 100)])
}

fn elsewhere() -> Vec<u8> {
    screen(false, &[(OTHER_AREA, OTHER_GRAY)])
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

// The loop of the brief's item with `--continue`: steps 1 to 2, five rounds of 20 s at most, while
// the list's mark shows.
fn declared(first: u32, last: u32) -> Value {
    json!({"first": first, "last": last, "rounds_at_most": ROUNDS, "round_ms": ROUND_MS,
           "continue": LIST_MARK})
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
            RecordingLock::acquire(&state, INSTANCE, "gate_t3", "Lab-CLI").expect("recording lock");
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

    fn marked(&self, value: Value) -> Value {
        outcome_json(
            &self
                .mark(value)
                .unwrap_or_else(|error| panic!("record mark: {} {:?}", error.code, error.details)),
        )
    }

    // The path: step 1, the list with its mark and its click; step 2, the dialog with its title
    // and its confirm click; step 3, the list again with its own mark and the click that leaves it
    // (or, when `returns` is false, another screen with its own mark and that click); step 4, the
    // next screen with its template, the usual ending.
    fn record_path(&self, returns: bool) {
        let third = if returns {
            json!({"frame": self.frame("list_again", &list_again()),
                   "add": [color(AGAIN_MARK, LIST_AREA)],
                   "click": {"region": LEAVE_CLICK}})
        } else {
            json!({"frame": self.frame("elsewhere", &elsewhere()),
                   "add": [color("else/mark", OTHER_AREA)],
                   "click": {"region": LEAVE_CLICK}})
        };
        for (name, value) in [
            (
                "step 1",
                json!({"frame": self.frame("list", &list()),
                       "add": [color(LIST_MARK, LIST_AREA)],
                       "click": {"region": LIST_CLICK}}),
            ),
            (
                "step 2",
                json!({"frame": self.frame("dialog", &dialog()),
                       "add": [color("dialog/title", TITLE_AREA)],
                       "click": {"region": CONFIRM_CLICK}}),
            ),
            ("step 3", third),
            (
                "step 4",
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
    fn stopped(&self, returns: bool) -> Value {
        self.record_path(returns);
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

    // The loop of steps 1 to 2 declared on the stopped recording.
    fn declare(&self) -> Value {
        self.marked(json!({"loop": declared(1, 2)}))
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

    fn status(&self) -> Value {
        let status = record_status(&self.state(), INSTANCE)
            .unwrap_or_else(|error| panic!("record status: {} {:?}", error.code, error.details));
        serde_json::to_value(status).expect("status JSON")
    }

    // The step `record status` lists with the serial number `index`.
    fn status_step(&self, index: u32) -> Value {
        let status = self.status();
        status["steps"]
            .as_array()
            .unwrap_or_else(|| panic!("no steps in {status}"))
            .iter()
            .find(|step| step["index"] == index)
            .unwrap_or_else(|| panic!("no step {index} in {status}"))
            .clone()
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

// The operations of a task, in the package's order.
fn operations(task: &Value) -> Vec<Value> {
    task["operations"]
        .as_array()
        .unwrap_or_else(|| panic!("no operations in {task}"))
        .clone()
}

// The brief's first item with `--continue`: the loop of steps 1 to 2 declared on the stopped
// recording answers loop_declared with the loop and names no step; the recording holds it, record
// status shows it and shows that step 3 takes the page of step 1. record stop generates the entry
// task's loop from step_01_click to step_02_click, five rounds of 20000 ms while state/list is
// present; step 2's press arrives on the loop page step_01, which step 3's operation leaves, guarded
// by the loop page's mark; step 3 has no page and no rule of its own, and its own mark is generated
// nowhere; the task timeout is the one without the loop plus the four rounds after the first. The
// kernel's admission (the declaration gate and the loop rules) takes the package.
#[test]
fn t3_a_loop_with_continue_is_generated_from_its_first_step_to_its_last_and_admitted() {
    let recording = Recording::new();
    let before = recording.stopped(true);
    let timeout_before = task(&recording.package(&before))["timeout_ms"].clone();

    let marked = recording.declare();

    assert_eq!(marked["status"], "loop_declared", "{marked}");
    assert_eq!(marked["after_stop"], json!(true), "{marked}");
    assert_eq!(marked["step"], Value::Null, "{marked}");
    assert_eq!(marked["loop"], declared(1, 2), "{marked}");
    assert_eq!(recording.recording()["loop"], declared(1, 2));
    assert_eq!(recording.status()["loop"], declared(1, 2));
    assert_eq!(recording.status_step(3)["loop_page_of"], 1);
    for index in [1, 2, 4] {
        assert_eq!(
            recording.status_step(index).get("loop_page_of"),
            None,
            "step {index}"
        );
    }

    let lab = recording.stopped_again();

    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["loop"],
        json!({"first": "step_01_click", "last": "step_02_click",
               "rounds": {"at_most": ROUNDS}, "round_ms": ROUND_MS,
               "continue": {"present": LIST_MARK}}),
        "{task}"
    );
    let operations = operations(&task);
    assert_eq!(operations.len(), 3, "{task}");
    assert_eq!(task["max_steps"], 3, "{task}");
    assert_eq!(operations[0]["id"], "step_01_click", "{task}");
    assert_eq!(operations[0]["from"], LOOP_PAGE, "{task}");
    assert_eq!(operations[1]["id"], "step_02_click", "{task}");
    assert_eq!(operations[1]["to"], LOOP_PAGE, "{task}");
    assert_eq!(
        operations[1]["expect_after"]["page_id"], LOOP_PAGE,
        "{task}"
    );
    let leave = &operations[2];
    assert_eq!(leave["id"], "step_03_click", "{leave}");
    assert_eq!(leave["from"], LOOP_PAGE, "{leave}");
    assert_eq!(leave["to"], "step_04", "{leave}");
    assert_eq!(leave["guard"]["page_id"], LOOP_PAGE, "{leave}");
    assert_eq!(leave["guard"]["target_id"], LIST_MARK, "{leave}");
    assert_eq!(task["page_rules"].get("step_03"), None, "{task}");
    assert_eq!(
        lab["pages"],
        json!([LOOP_PAGE, "step_02", "step_04"]),
        "{lab}"
    );
    assert!(!task.to_string().contains(AGAIN_MARK), "{task}");
    let expected_timeout = timeout_before
        .as_u64()
        .map(|timeout| timeout + u64::from(ROUNDS - 1) * ROUND_MS);
    assert_eq!(task["timeout_ms"].as_u64(), expected_timeout, "{task}");
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's range item: a loop whose first step comes after its last, one that names a step that
// is not on the path (as its first or its last), and one whose body holds an application step (step
// 2 made one in the recording's file, its application operation in place of its click: the test has
// no device) are refused record_loop_invalid with the admission's words loop_bounds and
// loop_member, and the recording is as it was.
#[test]
fn t3_an_invalid_range_is_refused_by_the_admissions_word_and_nothing_is_written() {
    let recording = Recording::new();
    recording.stopped(true);
    let before = recording.recording_bytes();
    for (first, last) in [(2, 1), (9, 2), (1, 9)] {
        let error = recording
            .mark(json!({"loop": declared(first, last)}))
            .expect_err("the range cannot hold");
        assert_eq!(
            problem(error),
            LoopProblem::LoopBounds.as_str(),
            "{first}..{last}"
        );
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }

    let path = recording_path(&recording.state(), RECORD_ID);
    let mut file = recording.recording();
    file["steps"][1]["click"] = Value::Null;
    file["steps"][1]["application"] = json!({"action": "restart", "cli_verb": "restart",
        "source": "declared", "executed": null, "attempts": [], "needs_review": false});
    fs::write(&path, serde_json::to_vec(&file).expect("recording JSON")).expect("recording file");
    let application = recording.recording_bytes();
    let error = recording
        .mark(json!({"loop": declared(1, 2)}))
        .expect_err("an application step in the body");
    let details = error.details.clone().expect("details");
    assert_eq!(problem(error), LoopProblem::LoopMember.as_str());
    assert_eq!(details["step"], 2, "{details}");
    assert_eq!(recording.recording_bytes(), application, "nothing written");
}

// The coordinator's ruling on the step after the loop's last: a loop whose last step is the
// recording's last step (no step follows it), and one whose step after the last only recognizes
// its screen (no effect of its own), are refused at the declaration with the admission's word
// loop_last, not at record stop, and the recording is as it was.
#[test]
fn t3_a_last_step_without_a_step_that_leaves_the_loop_page_is_refused_loop_last() {
    let recording = Recording::new();
    recording.stopped(true);
    let before = recording.recording_bytes();
    for (first, last) in [(1, 4), (2, 3)] {
        let error = recording
            .mark(json!({"loop": declared(first, last)}))
            .expect_err("no step leaves the loop page");
        assert_eq!(
            problem(error),
            LoopProblem::LoopLast.as_str(),
            "{first}..{last}"
        );
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }
}

// The coordinator's ruling on the loop page: where the step after the loop's last shows another
// screen, the loop page's mark state/list fails on its live frame, and the declaration is refused
// record_mark_rejected with loop_page_mismatch, naming the frame, that step and the loop's first;
// the recording is as it was.
#[test]
fn t3_a_loop_page_that_fails_on_the_step_after_the_last_is_refused_and_nothing_is_written() {
    let recording = Recording::new();
    recording.stopped(false);
    let before = recording.recording_bytes();
    let frame_id = recording.recording()["steps"][2]["frames"][0]["frame_id"].clone();

    let error = recording
        .mark(json!({"loop": declared(1, 2)}))
        .expect_err("the loop page does not hold on step 3");

    assert_eq!(error.code, "record_mark_rejected", "{}", error.message);
    let details = error.details.expect("details");
    assert_eq!(
        details["marks"],
        json!([{"id": LIST_MARK, "reason": "loop_page_mismatch", "frame_id": frame_id,
                "step": 3, "page_of": 1, "forbidden": false}]),
        "{details}"
    );
    assert_eq!(recording.recording_bytes(), before, "nothing written");
}

// The brief's regeneration item: the loop stays in the recording and in the package when the
// stopped recording is marked again (a mark of step 1, which the list again shows too) and record
// stop generates its package again: the loop and the operations are those of the first package.
#[test]
fn t3_the_loop_stays_when_the_package_is_generated_again() {
    let recording = Recording::new();
    recording.stopped(true);
    recording.declare();
    let first = task(&recording.package(&recording.stopped_again()));

    recording.marked(json!({"step": 1, "add": [color("state/corner", rect(90, 58, 4, 4))]}));
    let again = recording.stopped_again();

    assert_eq!(again["lab_status"], "regenerated", "{again}");
    assert_eq!(recording.recording()["loop"], declared(1, 2));
    let entries = recording.package(&again);
    let task = task(&entries);
    assert_eq!(task["loop"], first["loop"], "{task}");
    assert_eq!(operations(&task), operations(&first));
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's removal item: remove_loop gives the loop up (status loop_removed, the loop it held),
// record status shows neither the loop nor the page step 3 took, and record stop generates the
// package it generated before the declaration byte for byte but for its generation time; the
// package with the loop was another.
#[test]
fn t3_giving_up_the_loop_gives_back_the_package_generated_before() {
    let recording = Recording::new();
    let generated = recording.stopped(true);
    let package = without_generation_time(recording.package(&generated));
    recording.declare();
    let with_loop = recording.stopped_again();
    assert_ne!(
        without_generation_time(recording.package(&with_loop)),
        package
    );

    let removed = recording.marked(json!({"remove_loop": true}));

    assert_eq!(removed["status"], "loop_removed", "{removed}");
    assert_eq!(removed["removed_loop"], declared(1, 2), "{removed}");
    assert_eq!(recording.recording().get("loop"), None);
    assert_eq!(recording.status().get("loop"), None);
    assert_eq!(recording.status_step(3).get("loop_page_of"), None);
    let regenerated = recording.stopped_again();
    assert_eq!(regenerated["lab_status"], "regenerated", "{regenerated}");
    assert_eq!(
        without_generation_time(recording.package(&regenerated)),
        package
    );
}

// The brief's last item: a recording that never declared a loop has none anywhere: not in
// recording.json, not in record status, not in the package's task.
#[test]
fn t3_a_recording_without_a_loop_is_as_before() {
    let recording = Recording::new();
    let lab = recording.stopped(true);

    let text = String::from_utf8(recording.recording_bytes()).expect("recording text");
    assert!(!text.contains("\"loop\""), "{text}");
    let status = recording.status();
    assert_eq!(status.get("loop"), None, "{status}");
    assert!(!status.to_string().contains("loop_page_of"), "{status}");
    let task = task(&recording.package(&lab));
    assert_eq!(task.get("loop"), None, "{task}");
}
