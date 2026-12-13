// SPDX-License-Identifier: AGPL-3.0-only

// MARK-LOUD ML8 (the coordinator's ruling of 12-13; `contracts/package-reference.md`, "Consumers",
// in Workflow #411 A39's form), test T5: a task declaration whose `max_steps` or `timeout_ms` does
// not agree with its control declaration is refused at admission with
// `contained_task_program_invalid` naming its rule (`program_problem`), the task declaration's path
// inside the package (`path`) and the refused member (`json_pointer`), as the refusal of a task
// without operations does:
//
// - `max_steps` 3 against the control's 2, and `max_steps` 3 where the control declares none:
//   `max_steps_mismatch` at `/max_steps`;
// - `timeout_ms` 20000 against the control's 30000: `timeout_mismatch` at `/timeout_ms`.
//
// The same package with the two agreeing is admitted. Each package is a synthetic `neutral` package
// admitted through `PreparedContainedTask::load`: one trusted tap from `home` to `done` on a 2 x 1
// frame whose left pixel names the page.

use super::*;
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use zip::{ZipWriter, write::FileOptions};

const PROGRAM_INVALID: &str = "contained_task_program_invalid";
const TASK_FILE: &str = "resources/operations/task/task.json";
// The control declaration's `timeout_ms`.
const CONTROL_TIMEOUT_MS: u64 = 30_000;

fn bytes(value: &Value) -> Vec<u8> {
    serde_json::to_vec(value).expect("JSON bytes")
}

// The package of a task of schema 0.9 with the members `task_members` set, its control declaration
// with the members `control_members` set.
fn package(task_members: &Value, control_members: &Value) -> Vec<u8> {
    let mut task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "done",
        "operations": [{
            "id": "op_tap", "from": "home", "to": "done",
            "click": {"kind": "point", "x": 1, "y": 0},
            "unguarded_trusted_coordinate": true, "retryable": false
        }]
    });
    for (member, value) in task_members.as_object().expect("task members") {
        task[member] = value.clone();
    }
    let mut control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.steps.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1_000,
        "step_timeout_ms": 3_000,
        "timeout_ms": CONTROL_TIMEOUT_MS
    });
    for (member, value) in control_members.as_object().expect("control members") {
        control[member] = value.clone();
    }
    let colour = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [colour("page/home", [255, 0, 0]), colour("page/done", [0, 0, 255])]
    });
    let pages = json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/done", "required": ["page/done"], "optional": [], "forbidden": []}
        ]
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, content) in [
        ("control.json", bytes(&control)),
        (
            "resources/manifest.json",
            bytes(&json!({"schema_version": "0.3", "entry_task_id": "task"})),
        ),
        (TASK_FILE, bytes(&task)),
        ("resources/recognition/neutral.test.pack.json", bytes(&pack)),
        (
            "resources/recognition/neutral.test.pages.json",
            bytes(&pages),
        ),
    ] {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&content).expect("zip bytes");
    }
    zip.finish().expect("finish zip").into_inner()
}

fn value(error: &ContainedTaskError, key: &str) -> Value {
    error.outcome().value(key).cloned().unwrap_or(Value::Null)
}

#[test]
fn ml8_t5_a_task_whose_steps_or_timeout_disagree_with_its_control_names_its_rule() {
    for (case, task_members, control_members, problem, pointer) in [
        (
            "max_steps against the control's",
            json!({"max_steps": 3}),
            json!({"max_steps": 2}),
            "max_steps_mismatch",
            "/max_steps",
        ),
        (
            "max_steps where the control declares none",
            json!({"max_steps": 3}),
            json!({}),
            "max_steps_mismatch",
            "/max_steps",
        ),
        (
            "timeout_ms against the control's",
            json!({"timeout_ms": 20_000}),
            json!({}),
            "timeout_mismatch",
            "/timeout_ms",
        ),
    ] {
        let error = match PreparedContainedTask::load(
            "neutral.instance",
            &package(&task_members, &control_members),
        ) {
            Ok(_) => panic!("{case}: the package was admitted"),
            Err(error) => error,
        };
        assert_eq!(error.code().as_str(), PROGRAM_INVALID, "{case}: {error}");
        assert_eq!(value(&error, "program_problem"), json!(problem), "{case}");
        assert_eq!(value(&error, "path"), json!(TASK_FILE), "{case}");
        assert_eq!(value(&error, "json_pointer"), json!(pointer), "{case}");
    }
    for (case, task_members, control_members) in [
        (
            "max_steps agreeing",
            json!({"max_steps": 3}),
            json!({"max_steps": 3}),
        ),
        (
            "timeout_ms agreeing",
            json!({"timeout_ms": CONTROL_TIMEOUT_MS}),
            json!({}),
        ),
    ] {
        if let Err(error) = PreparedContainedTask::load(
            "neutral.instance",
            &package(&task_members, &control_members),
        ) {
            panic!("{case}: admission refused the package: {error}");
        }
    }
}
