// SPDX-License-Identifier: AGPL-3.0-only

// #506 T1 (contracts/lab-recording.md, "record reopen" and "Marking after stop"; register
// §1.566): `record reopen --record-id <id>` also takes a stopped recording, whose session header a
// later recording replaced: it writes a header naming it with the status `stopped`, never
// `active`, so that what a stopped recording takes after its stop acts on it again. On actinglab's
// command line; the steps are recorded through the Lab's recording API as `observe --capture
// --record` and `do --capture --record` record them (no Runtime), as `gate_449_rec_arch` records
// them, and each recording is marked and stopped through the command line, its package generated.
// - `t1_a_stopped_recording_whose_header_was_replaced_is_reopened_marked_and_regenerated`: two
//   recordings stopped one after the other on the instance, the second's header in place of the
//   first's; `record reopen --record-id` of the first answers `state: "stopped"` and
//   `replaced_record_id` the second, no manifest, and writes its header `stopped` from its step
//   table, which it leaves as it was; `record status` names it stopped; a mark after the stop is
//   taken and `record stop` regenerates its package with the mark; then the second, whose header
//   this one replaced, is reopened again by its id the same way.
// - `t1_the_reopened_recording_refuses_a_new_device_step_as_a_stopped_one_does`: a new frame (the
//   step `observe --capture --record` opens) is refused on the reopened recording with the code,
//   message and details it was refused with before its header was replaced, and so is `record
//   step`; nothing of its directory changes.
// - `t1_reopen_is_refused_while_another_is_active_and_for_another_instance`: a stopped recording of
//   another instance is refused `record_instance_mismatch`; while another recording is active on
//   the instance the stopped one is refused `record_session_active` naming both; neither writes
//   anything.
// - `t1_an_archived_recording_reopens_with_the_answer_it_had`: an archived recording whose header
//   another archived one replaced is reopened as before: the header `active`, the answer's `lab`
//   exactly the nine members it had (its manifest named), no `state`.
// Temporary roots only; no Runtime, no device, no sleep.

use super::env_lock;
use super::gate_434_lab5b4::{Isolated, printed};
use actingcommand_device::{CaptureBackendName, Frame, PixelFormat};
use actingcommand_lab::{
    AttachFrameRequest, ClickEffect, CommitClickRequest, OpaqueJson, PlanClickRequest, RecordRect,
    RecordingLock, record_attach_frame, record_commit_click, record_plan_click,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const INSTANCE: &str = "neutral.a";
const OTHER_INSTANCE: &str = "neutral.b";
const TASK: &str = "neutral_task";
const RED: [u8; 3] = [230, 20, 20];
const GREEN: [u8; 3] = [20, 230, 20];
const BLUE: [u8; 3] = [20, 20, 230];
const GRAY: [u8; 3] = [60, 60, 60];
const TAP: RecordRect = RecordRect {
    x: 8,
    y: 2,
    width: 4,
    height: 4,
};

// A 16x9 frame: a 4x4 square of `color` at the top left on gray.
fn frame_png(color: [u8; 3]) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..9 {
        for x in 0..16 {
            pixels.extend(if x < 4 && y < 4 { color } else { GRAY });
        }
    }
    Frame::from_pixels(
        16,
        9,
        pixels,
        PixelFormat::Rgb8,
        CaptureBackendName::FixtureSimulation,
    )
    .expect("fixture frame")
    .encode_png_fast()
    .expect("fixture PNG")
}

// What `actinglab --json --instance <instance> record <action> --state-dir <state> <more>` prints:
// its exit code and its line.
fn record(state: &str, instance: &str, action: &str, more: &[&str]) -> (u8, Value) {
    let mut line = vec![
        "--json",
        "--instance",
        instance,
        "record",
        action,
        "--state-dir",
        state,
    ];
    line.extend(more);
    let exit = printed(&line);
    let answered = exit
        .line
        .clone()
        .unwrap_or_else(|text| panic!("{line:?} printed no line: {text}"));
    (exit.code, answered)
}

fn opaque(value: Value) -> Option<OpaqueJson> {
    Some(OpaqueJson::from_serializable(&value).expect("opaque value"))
}

// A frame showing `color` as `observe --capture --record` attaches it; with `request`, then a tap
// of `TAP` at its centre as `do --capture --record --tap-rect` records a Performed one.
fn step(state: &str, instance: &str, color: [u8; 3], request: Option<&str>) {
    let lock = RecordingLock::acquire(Path::new(state), instance, "gate_506", "Lab-CLI")
        .expect("recording lock");
    record_attach_frame(
        &lock,
        AttachFrameRequest {
            png: frame_png(color),
            source: "runtime_observation".to_owned(),
            runtime_artifact: None,
            capture_backend: None,
            freshness: None,
        },
    )
    .unwrap_or_else(|error| panic!("frame: {}: {}", error.code, error.message));
    let Some(request) = request else {
        return;
    };
    let plan = record_plan_click(
        &lock,
        &PlanClickRequest {
            tap_rect: Some(TAP),
            ..PlanClickRequest::default()
        },
    )
    .unwrap_or_else(|error| panic!("plan: {}: {}", error.code, error.message));
    record_commit_click(
        &lock,
        &plan,
        &CommitClickRequest {
            effect: ClickEffect::Performed,
            has_failure: false,
            carrier_package: opaque(json!({"package_label": "neutral.package"})),
            req_id: opaque(json!(request)),
            correlation_id: opaque(json!(format!("{request}-correlation"))),
            action_id: opaque(json!(format!("{request}-action"))),
            lease_id: opaque(json!("lease-0506")),
            failure: None,
            before: opaque(
                json!({"frame_id": format!("{request}-before"), "page": "neutral_page"}),
            ),
            after: opaque(json!({"frame_id": format!("{request}-after"), "page": null})),
        },
    )
    .unwrap_or_else(|error| panic!("tap: {}: {}", error.code, error.message));
}

// The recording `record_id` of `instance`, started, recorded (two taps and the screen after
// them), marked and stopped on the command line, its package generated: the instance as its
// session header names it, and `record stop`'s answer.
fn stopped(state: &str, instance: &str, record_id: &str) -> (String, Value) {
    let (code, started) = record(
        state,
        instance,
        "start",
        &["--task-id", TASK, "--record-id", record_id],
    );
    assert_eq!(code, 0, "{started}");
    assert_eq!(started["lab_recording"]["status"], "active", "{started}");
    let named = started["record"]["instance"]
        .as_str()
        .expect("the instance")
        .to_owned();
    step(state, &named, RED, Some("request-1"));
    step(state, &named, GREEN, Some("request-2"));
    step(state, &named, BLUE, None);
    for (number, id) in [("1", "red"), ("2", "green"), ("3", "blue")] {
        let color = format!("{id}_color=0,0,4,4");
        let (code, marked) = record(
            state,
            instance,
            "mark",
            &["--step", number, "--color", color.as_str()],
        );
        assert_eq!(code, 0, "{marked}");
    }
    let (code, ended) = record(
        state,
        instance,
        "stop",
        &["--game", "neutral", "--server", "test", "--locale", "en-US"],
    );
    assert_eq!(code, 0, "{ended}");
    assert_eq!(ended["lab"]["status"], "generated", "{ended}");
    assert_eq!(ended["record"]["record_id"], record_id, "{ended}");
    assert_eq!(ended["record"]["status"], "stopped", "{ended}");
    (named, ended)
}

// The recording's own directory.
fn lab_dir(state: &str, record_id: &str) -> PathBuf {
    Path::new(state)
        .join("record-artifacts")
        .join(record_id)
        .join("lab")
}

// Every file under `dir`, by its `/`-separated path relative to it, with its bytes, in name order.
fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut pending = vec![(dir.to_path_buf(), String::new())];
    while let Some((path, prefix)) = pending.pop() {
        for entry in fs::read_dir(&path).expect("directory") {
            let entry = entry.expect("entry");
            let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().expect("file type").is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            } else {
                files.push((name, fs::read(entry.path()).expect("file")));
            }
        }
    }
    files.sort();
    files
}

// Every file of the session directory `state`, as `files_under` gives them, but the recording
// lock's own files (`record-<instance>.lock` and its holder file), which every state-writing
// record command takes and rewrites, a refused one too.
fn session_files(state: &str) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(state).expect("session directory") {
        let entry = entry.expect("entry");
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().expect("file type").is_dir() {
            files.extend(
                files_under(&entry.path())
                    .into_iter()
                    .map(|(file, bytes)| (format!("{name}/{file}"), bytes)),
            );
        } else if !name.contains(".lock") {
            files.push((name, fs::read(entry.path()).expect("file")));
        }
    }
    files.sort();
    files
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("file")).expect("JSON")
}

// The text of the package file a `record stop` answer names.
fn package_text(ended: &Value) -> String {
    fs::read_to_string(ended["lab"]["path"].as_str().expect("the package's path"))
        .expect("the package file")
}

// What the Lab answers a new frame on the instance's recording, as `observe --capture --record`
// sends it: the refusal's code, message and details.
fn refused_frame(state: &str, instance: &str) -> (String, String, Option<Value>) {
    let lock = RecordingLock::acquire(Path::new(state), instance, "gate_506", "Lab-CLI")
        .expect("recording lock");
    let Err(refused) = record_attach_frame(
        &lock,
        AttachFrameRequest {
            png: frame_png(GRAY),
            source: "runtime_observation".to_owned(),
            runtime_artifact: None,
            capture_backend: None,
            freshness: None,
        },
    ) else {
        panic!("a stopped recording took a new frame");
    };
    (refused.code, refused.message, refused.details)
}

// Tests 1 and 5 of the work order: the stopped recording whose header was replaced, reopened,
// marked after its stop and regenerated; then the one whose header it replaced, again by its id.
#[test]
fn t1_a_stopped_recording_whose_header_was_replaced_is_reopened_marked_and_regenerated() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let state = isolated.path("session");
    let (_, first) = stopped(&state, INSTANCE, "rec_a");
    let generated = package_text(&first);
    assert!(!generated.contains("green_inner"), "{generated}");
    stopped(&state, INSTANCE, "rec_b");
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["record_id"], "rec_b", "{status}");

    let dir = lab_dir(&state, "rec_a");
    let before = files_under(&dir);
    let table = read_json(&dir.join("recording.json"));
    assert_eq!(table["status"], "stopped", "{table}");
    let (code, reopened) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_a"]);
    assert_eq!(code, 0, "{reopened}");
    assert_eq!(reopened["status"], "reopened", "{reopened}");
    let lab = &reopened["lab"];
    assert_eq!(lab["record_id"], "rec_a", "{reopened}");
    assert_eq!(lab["state"], "stopped", "{reopened}");
    assert_eq!(lab["replaced_record_id"], "rec_b", "{reopened}");
    assert_eq!(lab["steps"], 3, "{reopened}");
    assert!(
        lab.get("manifest").is_none(),
        "a stopped recording names no manifest: {reopened}"
    );
    // The header, written from the step table: stopped, never active.
    let header = &reopened["record"];
    assert_eq!(header["record_id"], "rec_a", "{reopened}");
    assert_eq!(header["status"], "stopped", "{reopened}");
    assert_eq!(header["task_id"], TASK, "{reopened}");
    assert_eq!(header["instance"], table["instance"], "{reopened}");
    assert_eq!(
        header["started_at_unix_ms"], table["record_started_at_unix_ms"],
        "{reopened}"
    );
    assert_eq!(header["holder"], Value::Null, "{reopened}");
    assert_eq!(header["lease_id"], Value::Null, "{reopened}");
    assert_eq!(header["steps"], json!([]), "{reopened}");
    assert_eq!(
        files_under(&dir),
        before,
        "the reopen wrote nothing of the recording"
    );
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["record_id"], "rec_a", "{status}");
    assert_eq!(status["record"]["status"], "stopped", "{status}");
    assert_eq!(status["lab"]["status"], "stopped", "{status}");

    // A mark after the stop is taken, and `record stop` generates the package again with it.
    let (code, marked) = record(
        &state,
        INSTANCE,
        "mark",
        &["--step", "2", "--color", "green_inner=1,1,2,2"],
    );
    assert_eq!(code, 0, "{marked}");
    assert_eq!(marked["record_id"], "rec_a", "{marked}");
    assert_eq!(marked["after_stop"], true, "{marked}");
    let (code, regenerated) = record(&state, INSTANCE, "stop", &[]);
    assert_eq!(code, 0, "{regenerated}");
    assert_eq!(regenerated["lab"]["status"], "regenerated", "{regenerated}");
    assert_eq!(
        regenerated["lab"]["path"], first["lab"]["path"],
        "{regenerated}"
    );
    assert_eq!(regenerated["record"]["record_id"], "rec_a", "{regenerated}");
    assert_eq!(regenerated["record"]["status"], "stopped", "{regenerated}");
    assert!(
        package_text(&regenerated).contains("green_inner"),
        "the regenerated package holds the mark"
    );

    // The recording whose header this one replaced: reopened again by its id, the same way.
    let other = lab_dir(&state, "rec_b");
    let other_before = files_under(&other);
    let (code, again) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_b"]);
    assert_eq!(code, 0, "{again}");
    assert_eq!(again["lab"]["record_id"], "rec_b", "{again}");
    assert_eq!(again["lab"]["state"], "stopped", "{again}");
    assert_eq!(again["lab"]["replaced_record_id"], "rec_a", "{again}");
    assert_eq!(again["record"]["record_id"], "rec_b", "{again}");
    assert_eq!(again["record"]["status"], "stopped", "{again}");
    assert_eq!(
        files_under(&other),
        other_before,
        "nothing of it was written"
    );
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["record_id"], "rec_b", "{status}");
    assert_eq!(status["lab"]["status"], "stopped", "{status}");
}

// Test 2 of the work order: the reopened recording takes no new device step, as a stopped one.
#[test]
fn t1_the_reopened_recording_refuses_a_new_device_step_as_a_stopped_one_does() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let state = isolated.path("session");
    let (named, _) = stopped(&state, INSTANCE, "rec_a");
    let (code, before_stepped) = record(&state, INSTANCE, "step", &[]);
    assert_ne!(code, 0, "{before_stepped}");
    assert_eq!(
        before_stepped["outcome"]["code"], "record_session_not_active",
        "{before_stepped}"
    );
    let as_stopped = refused_frame(&state, &named);
    assert_eq!(as_stopped.0, "record_session_not_active", "{as_stopped:?}");
    stopped(&state, INSTANCE, "rec_b");
    let (code, reopened) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_a"]);
    assert_eq!(code, 0, "{reopened}");
    assert_eq!(reopened["record"]["status"], "stopped", "{reopened}");

    let dir = lab_dir(&state, "rec_a");
    let before = files_under(&dir);
    assert_eq!(refused_frame(&state, &named), as_stopped);
    let (code, stepped) = record(&state, INSTANCE, "step", &[]);
    assert_ne!(code, 0, "{stepped}");
    assert_eq!(
        stepped["outcome"]["code"], "record_session_not_active",
        "{stepped}"
    );
    assert_eq!(
        files_under(&dir),
        before,
        "nothing of the recording was written"
    );
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["status"], "stopped", "{status}");
    assert_eq!(status["lab"]["status"], "stopped", "{status}");
}

// Tests 3 and 4 of the work order: the refusals of the existing codes, nothing written.
#[test]
fn t1_reopen_is_refused_while_another_is_active_and_for_another_instance() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let state = isolated.path("session");
    stopped(&state, INSTANCE, "rec_a");
    stopped(&state, OTHER_INSTANCE, "rec_o");

    // A stopped recording of another instance.
    let before = session_files(&state);
    let (code, other) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_o"]);
    assert_ne!(code, 0, "{other}");
    assert_eq!(
        other["outcome"]["code"], "record_instance_mismatch",
        "{other}"
    );
    assert_eq!(session_files(&state), before, "nothing was written");

    // While another recording is active on the instance.
    let (code, started) = record(
        &state,
        INSTANCE,
        "start",
        &["--task-id", TASK, "--record-id", "rec_c"],
    );
    assert_eq!(code, 0, "{started}");
    let before = session_files(&state);
    let (code, busy) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_a"]);
    assert_ne!(code, 0, "{busy}");
    assert_eq!(busy["outcome"]["code"], "record_session_active", "{busy}");
    assert_eq!(busy["details"]["active_record_id"], "rec_c", "{busy}");
    assert_eq!(busy["details"]["record_id"], "rec_a", "{busy}");
    assert_eq!(session_files(&state), before, "nothing was written");
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["record_id"], "rec_c", "{status}");
    assert_eq!(status["record"]["status"], "active", "{status}");
}

// Test 6 of the work order: an archived recording whose header another one replaced reopens as it
// did, its answer's members those of the build before (the existing gates of archiving pin the
// rest, unchanged).
#[test]
fn t1_an_archived_recording_reopens_with_the_answer_it_had() {
    let _guard = env_lock();
    let isolated = Isolated::new();
    let state = isolated.path("session");
    let (code, started) = record(
        &state,
        INSTANCE,
        "start",
        &["--task-id", TASK, "--record-id", "rec_x"],
    );
    assert_eq!(code, 0, "{started}");
    let named = started["record"]["instance"]
        .as_str()
        .expect("the instance")
        .to_owned();
    step(&state, &named, RED, Some("request-x"));
    step(&state, &named, BLUE, None);
    let (code, archived) = record(&state, INSTANCE, "archive", &[]);
    assert_eq!(code, 0, "{archived}");
    let (code, started) = record(
        &state,
        INSTANCE,
        "start",
        &["--task-id", TASK, "--record-id", "rec_y"],
    );
    assert_eq!(code, 0, "{started}");
    let (code, other) = record(&state, INSTANCE, "archive", &[]);
    assert_eq!(code, 0, "{other}");

    let (code, reopened) = record(&state, INSTANCE, "reopen", &["--record-id", "rec_x"]);
    assert_eq!(code, 0, "{reopened}");
    assert_eq!(reopened["status"], "reopened", "{reopened}");
    assert_eq!(reopened["record"]["record_id"], "rec_x", "{reopened}");
    assert_eq!(reopened["record"]["status"], "active", "{reopened}");
    let lab = reopened["lab"].as_object().expect("lab");
    assert_eq!(
        lab.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "status",
            "record_id",
            "task_id",
            "instance",
            "record_started_at_unix_ms",
            "path",
            "manifest",
            "steps",
            "replaced_record_id",
        ]),
        "{reopened}"
    );
    assert_eq!(lab["manifest"], "archive-manifest-1.json", "{reopened}");
    assert_eq!(lab["replaced_record_id"], "rec_y", "{reopened}");
    assert_eq!(lab["steps"], 2, "{reopened}");
    let (_, status) = record(&state, INSTANCE, "status", &[]);
    assert_eq!(status["record"]["record_id"], "rec_x", "{status}");
    assert_eq!(status["lab"]["status"], "active", "{status}");
}
