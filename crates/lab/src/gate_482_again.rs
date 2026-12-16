// SPDX-License-Identifier: AGPL-3.0-only

// LINEAR-AGAIN (contracts/lab-recording.md, "Going again after stop"; contracts/linear-steps.md,
// "Going again"): a stopped recording declares the block of its path a run goes through again when
// a round of it comes back to the page it starts on without taking, and record stop generates the
// entry task's again, which the kernel's admission takes; the kernel's rules the recording decides
// refuse a declaration by their words, nothing written; record stop's cross-check judges the
// block's page on the frames given with the again and on the frames recorded after each press of
// the block; giving the again up gives back the package generated before.
//
// Frames are synthetic: 96x64 pixels of flat gray (60). The list (step 1) carries a square of gray
// 200 at (2, 50, 4, 4), its color mark `state/list`; it is left at (8, 8, 32, 32). The dialog
// (step 2) carries a square of gray 120 at (20, 50, 4, 4), its color mark `dialog/title`, and, in
// the recording whose dialog shows the list, the list's square too; it is confirmed at (16, 20, 24,
// 16). The next screen (step 3, the usual ending) carries a noise patch at (40, 46, 12, 12), its
// template `ui/next`. The screens given with the again are the list with a notice of gray 150:
// clear of the list's square at (30, 4, 40, 10), or over it at (0, 46, 40, 12). There is no OCR
// model and no device; the tests sleep nowhere and read no clock. Every expected value comes from
// the brief's and the contracts' lines and the values above.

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
const RECORD_ID: &str = "record_again";
const TASK_ID: &str = "neutral_task";
const WIDTH: u32 = 96;
const HEIGHT: u32 = 64;
const BACKGROUND: u8 = 60;
const NEXT_SEED: u64 = 0x0482_00a9;
const LIST_GRAY: u8 = 200;
const TITLE_GRAY: u8 = 120;
const NOTICE_GRAY: u8 = 150;
const LIST_MARK: &str = "state/list";
// The block's page, the list's (package step 1).
const BLOCK_PAGE: &str = "step_01";
const AT_MOST: u64 = 3;
const SETTLE_MS: u64 = 2_000;

const fn rect(x: i32, y: i32, width: i32, height: i32) -> RecordRect {
    RecordRect {
        x,
        y,
        width,
        height,
    }
}

// The list's mark and click, the dialog's title and its confirm click, the next screen's noise
// patch, and the notice clear of the list's mark and over it.
const LIST_AREA: RecordRect = rect(2, 50, 4, 4);
const LIST_CLICK: RecordRect = rect(8, 8, 32, 32);
const TITLE_AREA: RecordRect = rect(20, 50, 4, 4);
const CONFIRM_CLICK: RecordRect = rect(16, 20, 24, 16);
const PATCH: RecordRect = rect(40, 46, 12, 12);
const NOTICE_CLEAR: RecordRect = rect(30, 4, 40, 10);
const NOTICE_OVER: RecordRect = rect(0, 46, 40, 12);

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
    screen(false, &[(LIST_AREA, LIST_GRAY)])
}

fn dialog(shows_list: bool) -> Vec<u8> {
    if shows_list {
        screen(false, &[(LIST_AREA, LIST_GRAY), (TITLE_AREA, TITLE_GRAY)])
    } else {
        screen(false, &[(TITLE_AREA, TITLE_GRAY)])
    }
}

fn next() -> Vec<u8> {
    screen(true, &[])
}

// The list with a notice over it, drawn after the list's square.
fn list_with_notice(notice: RecordRect) -> Vec<u8> {
    screen(false, &[(LIST_AREA, LIST_GRAY), (notice, NOTICE_GRAY)])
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

// The again of steps `first` to `last`, `at_most` rounds, the settle of the brief's item, and the
// frames `frames`.
fn declared(first: u32, last: u32, at_most: u64, frames: &[String]) -> Value {
    let mut again = json!({"first": first, "last": last, "at_most": at_most,
                           "settle_ms": SETTLE_MS});
    if !frames.is_empty() {
        again["frames"] = json!(frames);
    }
    again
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
        let lock = RecordingLock::acquire(&state, INSTANCE, "gate_again", "Lab-CLI")
            .expect("recording lock");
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
    // (and, when `shows_list`, the list's square) and its confirm click; step 3, the next screen
    // with its template, the usual ending.
    fn record_path(&self, shows_list: bool) {
        for (name, value) in [
            (
                "step 1",
                json!({"frame": self.frame("list", &list()),
                       "add": [color(LIST_MARK, LIST_AREA)],
                       "click": {"region": LIST_CLICK}}),
            ),
            (
                "step 2",
                json!({"frame": self.frame("dialog", &dialog(shows_list)),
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
    fn stopped(&self, shows_list: bool) -> Value {
        self.record_path(shows_list);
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

// The `again_problem` of a `validation_failed` refusal of an again.
fn problem(error: LabError) -> String {
    assert_eq!(
        error.code, "validation_failed",
        "{}: {:?}",
        error.message, error.details
    );
    let details = error.details.expect("details");
    details["again_problem"]
        .as_str()
        .unwrap_or_else(|| panic!("no again_problem in {details}"))
        .to_owned()
}

// The details of a `record_step_self_mismatch` refusal.
fn self_mismatch(error: LabError) -> Value {
    assert_eq!(
        error.code, "record_step_self_mismatch",
        "{}: {:?}",
        error.message, error.details
    );
    error.details.expect("details")
}

// The brief's first item: the again of steps 1 to 2, three rounds, a settle of 2000 ms and the list
// with a notice clear of its mark, declared on the stopped recording, answers again_declared with
// the again, its frame stored with the role again, and names no step; the recording and record
// status hold it. record stop generates the entry task's again from step_01_click to step_02_click
// with the rounds and the settle declared, and nothing else of the task's operations and mappings
// changes; the default task timeout is the one without the again plus, for each round after the
// first, the default time of the block's steps alone (here the whole path's) and the settle. The
// block's page matches the given frame and passes on no frame after a press of the block (the
// self-checks that pass). The kernel's admission takes the package.
#[test]
fn again_a_declared_block_is_generated_as_the_tasks_again_and_admitted() {
    let recording = Recording::new();
    let before = recording.stopped(false);
    let task_before = task(&recording.package(&before));
    let timeout_before = task_before["timeout_ms"].as_u64().expect("a timeout");
    let notice = recording.frame("notice_clear", &list_with_notice(NOTICE_CLEAR));

    let marked = recording.marked(json!({"again": declared(1, 2, AT_MOST, &[notice])}));

    assert_eq!(marked["status"], "again_declared", "{marked}");
    assert_eq!(marked["after_stop"], json!(true), "{marked}");
    assert_eq!(marked["step"], Value::Null, "{marked}");
    let again = &marked["again"];
    for (member, value) in [
        ("first", json!(1)),
        ("last", json!(2)),
        ("at_most", json!(AT_MOST)),
        ("settle_ms", json!(SETTLE_MS)),
    ] {
        assert_eq!(again[member], value, "{member}: {again}");
    }
    let frames = again["frames"].as_array().expect("the given frames");
    assert_eq!(frames.len(), 1, "{again}");
    assert_eq!(frames[0]["role"], "again", "{again}");
    assert_eq!(recording.recording()["again"], *again);
    assert_eq!(recording.status()["again"], *again);

    let lab = recording.stopped_again();

    assert_eq!(lab["lab_status"], "regenerated", "{lab}");
    let entries = recording.package(&lab);
    let task = task(&entries);
    assert_eq!(
        task["again"],
        json!({"first": "step_01_click", "last": "step_02_click",
               "at_most": AT_MOST, "settle_ms": SETTLE_MS}),
        "{task}"
    );
    assert_eq!(task["operations"], task_before["operations"], "{task}");
    assert_eq!(task["max_steps"], 2, "{task}");
    assert_eq!(
        task["scheduling_outcome"], task_before["scheduling_outcome"],
        "{task}"
    );
    assert_eq!(
        task["timeout_ms"].as_u64(),
        Some(timeout_before + (AT_MOST - 1) * (timeout_before + SETTLE_MS)),
        "{task}"
    );
    let checked = &lab["cross_check"]["again"];
    assert_eq!(checked["page"], BLOCK_PAGE, "{lab}");
    assert_eq!(
        checked["frames"],
        json!([{"frame_id": frames[0]["frame_id"], "result": "match"}]),
        "{lab}"
    );
    assert_eq!(
        checked["after_press"],
        json!([
            {"step": 1, "frame_step": 2, "frame_transition": false, "result": "distinct"},
            {"step": 2, "frame_step": 3, "frame_transition": false, "result": "distinct"}
        ]),
        "{lab}"
    );
    admit(&entries, &recording.ocr)
        .unwrap_or_else(|error| panic!("admission: {} {:?}", error.code, error.details));
}

// The brief's self-check on the given frames, the failing side: a notice over the list's mark makes
// the block's page fail on the given frame; the declaration takes it (the frames are judged where
// the package is generated), and record stop refuses record_step_self_mismatch with the reason
// again_page_mismatch, naming the frame, the page, the block's first step and the mark that fails;
// the refused stop leaves the recording as it was.
#[test]
fn again_a_given_frame_on_which_the_blocks_page_fails_is_refused_at_record_stop() {
    let recording = Recording::new();
    recording.stopped(false);
    let notice = recording.frame("notice_over", &list_with_notice(NOTICE_OVER));
    recording.marked(json!({"again": declared(1, 2, AT_MOST, &[notice])}));
    let held = recording.recording_bytes();
    let frame_id = recording.recording()["again"]["frames"][0]["frame_id"].clone();

    let error = recording
        .stop()
        .expect_err("the page fails on the given frame");

    let details = self_mismatch(error);
    assert_eq!(details["reason"], "again_page_mismatch", "{details}");
    assert_eq!(details["frame_id"], frame_id, "{details}");
    assert_eq!(details["page"], BLOCK_PAGE, "{details}");
    assert_eq!(details["step"], 1, "{details}");
    assert_eq!(details["record_index"], 1, "{details}");
    assert_eq!(details["failed"], json!([LIST_MARK]), "{details}");
    assert_eq!(recording.recording_bytes(), held, "nothing written");
}

// The brief's self-check after the presses of the block, the failing side: where the dialog shows
// the list's square, the block's page passes on step 2's frame, recorded after the press of step 1,
// and record stop refuses record_step_self_mismatch with the reason again_page_passes_after_press,
// naming the pressed step, the frame, whose frame it is and the page; the refused stop leaves the
// recording as it was. (The passing side is the first test's after_press.)
#[test]
fn again_the_blocks_page_passing_after_a_press_of_the_block_is_refused_at_record_stop() {
    let recording = Recording::new();
    recording.stopped(true);
    recording.marked(json!({"again": declared(1, 2, AT_MOST, &[])}));
    let held = recording.recording_bytes();
    let dialog_frame = recording.recording()["steps"][1]["frames"][0]["frame_id"].clone();

    let error = recording
        .stop()
        .expect_err("the page passes after the press of step 1");

    let details = self_mismatch(error);
    assert_eq!(
        details["reason"], "again_page_passes_after_press",
        "{details}"
    );
    assert_eq!(details["step"], 1, "{details}");
    assert_eq!(details["frame_step"], 2, "{details}");
    assert_eq!(details["frame_record_index"], 2, "{details}");
    assert_eq!(details["frame_transition"], json!(false), "{details}");
    assert_eq!(details["frames"], json!([dialog_frame]), "{details}");
    assert_eq!(details["page"], BLOCK_PAGE, "{details}");
    assert_eq!(recording.recording_bytes(), held, "nothing written");
}

// The brief's bounds item: a block whose first step comes after its last, one that names a step that
// is not on the path (as its first or its last), and one whose last is the last step (which has no
// operation) are refused again_bounds; at_most 1 and 11 again_rounds; a settle of 60001 ms
// again_settle; an again beside a step's member with_other_change, naming it; and a block that holds
// an application step (step 2 made one in the recording's file, its application operation in place
// of its click: the test has no device) again_member, naming it. Each is validation_failed and the
// recording is as it was. At the bounds of the range, at_most 10 and 2 are declared.
#[test]
fn again_the_bounds_and_the_ranges_are_refused_by_their_words_and_nothing_is_written() {
    let recording = Recording::new();
    recording.stopped(false);
    let before = recording.recording_bytes();
    for (first, last, at_most, word) in [
        (2, 1, AT_MOST, "again_bounds"),
        (9, 2, AT_MOST, "again_bounds"),
        (1, 9, AT_MOST, "again_bounds"),
        (1, 3, AT_MOST, "again_bounds"),
        (1, 2, 1, "again_rounds"),
        (1, 2, 11, "again_rounds"),
    ] {
        let error = recording
            .mark(json!({"again": declared(first, last, at_most, &[])}))
            .expect_err("the again cannot hold");
        assert_eq!(problem(error), word, "{first}..{last} x{at_most}");
        assert_eq!(recording.recording_bytes(), before, "nothing written");
    }
    let mut long_settle = declared(1, 2, AT_MOST, &[]);
    long_settle["settle_ms"] = json!(60_001);
    let error = recording
        .mark(json!({"again": long_settle}))
        .expect_err("the settle is too long");
    assert_eq!(problem(error), "again_settle");
    let error = recording
        .mark(json!({"again": declared(1, 2, AT_MOST, &[]), "step": 1}))
        .expect_err("an again stands alone");
    let details = error.details.clone().expect("details");
    assert_eq!(problem(error), "with_other_change");
    assert_eq!(details["members"], json!(["step"]), "{details}");
    assert_eq!(recording.recording_bytes(), before, "nothing written");

    for at_most in [10, 2] {
        let marked = recording.marked(json!({"again": declared(1, 2, at_most, &[])}));
        assert_eq!(marked["again"]["at_most"], at_most, "{marked}");
        assert_eq!(recording.recording()["again"]["at_most"], at_most);
    }

    let path = recording_path(&recording.state(), RECORD_ID);
    let mut file = recording.recording();
    file["steps"][1]["click"] = Value::Null;
    file["steps"][1]["application"] = json!({"action": "restart", "cli_verb": "restart",
        "source": "declared", "executed": null, "attempts": [], "needs_review": false});
    fs::write(&path, serde_json::to_vec(&file).expect("recording JSON")).expect("recording file");
    let application = recording.recording_bytes();
    let error = recording
        .mark(json!({"again": declared(1, 2, AT_MOST, &[])}))
        .expect_err("an application step in the block");
    let details = error.details.clone().expect("details");
    assert_eq!(problem(error), "again_member");
    assert_eq!(details["step"], 2, "{details}");
    assert_eq!(recording.recording_bytes(), application, "nothing written");
}

// The coordinator's rule of every declaration after stop: an again declared on the active
// recording is refused recording_active, and nothing is written.
#[test]
fn again_on_an_active_recording_is_refused_recording_active() {
    let recording = Recording::new();
    recording.record_path(false);
    let before = recording.recording_bytes();

    let error = recording
        .mark(json!({"again": declared(1, 2, AT_MOST, &[])}))
        .expect_err("the recording is active");

    assert_eq!(problem(error), "recording_active");
    assert_eq!(recording.recording_bytes(), before, "nothing written");
}

// The brief's unchanged-bytes item, by giving the again up: remove_again answers again_removed with
// the again it held, record status shows none, and record stop generates the package it generated
// before the declaration byte for byte but for its generation time (the package with the again was
// another); a second remove_again is refused not_declared.
#[test]
fn again_giving_it_up_gives_back_the_package_generated_before() {
    let recording = Recording::new();
    let generated = recording.stopped(false);
    let package = without_generation_time(recording.package(&generated));
    let declared_again =
        recording.marked(json!({"again": declared(1, 2, AT_MOST, &[])}))["again"].clone();
    let with_again = recording.stopped_again();
    assert_ne!(
        without_generation_time(recording.package(&with_again)),
        package
    );

    let removed = recording.marked(json!({"remove_again": true}));

    assert_eq!(removed["status"], "again_removed", "{removed}");
    assert_eq!(removed["removed_again"], declared_again, "{removed}");
    assert_eq!(recording.recording().get("again"), None);
    assert_eq!(recording.status().get("again"), None);
    let regenerated = recording.stopped_again();
    assert_eq!(regenerated["lab_status"], "regenerated", "{regenerated}");
    assert_eq!(
        without_generation_time(recording.package(&regenerated)),
        package
    );
    let error = recording
        .mark(json!({"remove_again": true}))
        .expect_err("no again to give up");
    assert_eq!(problem(error), "not_declared");
}

// The brief's last item: a recording that never declared an again has none anywhere: not in
// recording.json, not in record status, not in the package's task, not in the cross-check.
#[test]
fn again_a_recording_without_one_is_as_before() {
    let recording = Recording::new();
    let lab = recording.stopped(false);

    let text = String::from_utf8(recording.recording_bytes()).expect("recording text");
    assert!(!text.contains("\"again\""), "{text}");
    let status = recording.status();
    assert_eq!(status.get("again"), None, "{status}");
    let task = task(&recording.package(&lab));
    assert_eq!(task.get("again"), None, "{task}");
    assert_eq!(lab["cross_check"].get("again"), None, "{lab}");
}
