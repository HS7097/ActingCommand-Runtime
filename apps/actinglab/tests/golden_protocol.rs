// SPDX-License-Identifier: AGPL-3.0-only

use actingcommand_contract::{IdentifierIssuer, InstanceId, ProjectedArtifactReference};
use actingcommand_device::{
    CaptureBackend, CaptureBackendName, DeviceError, DeviceResult, Frame, InputBackend, PixelFormat,
};
use actingcommand_runtime_host::{
    ExecutionBackendProvider, ResolvedExecutionInstance, RuntimeHost, RuntimeHostConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use tempfile::TempDir;
use zip::ZipWriter;
use zip::write::FileOptions;

const GOLDEN_PATH: &str = "tests/golden/expected.json";
const RECORD_ENV: &str = "ACTINGLAB_RECORD_GOLDENS";

#[derive(Debug, Clone, Copy)]
struct CaseSpec {
    name: &'static str,
    command: &'static str,
    expected_kind: ExpectedKind,
    preparation: Preparation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpectedKind {
    Success,
    Failure,
}

#[derive(Debug, Clone, Copy)]
enum Preparation {
    None,
    Detect,
    DetectThenStale,
}

/// One golden: the case, its exit code and its stdout line. Workflow #434 LAB-2b: every case runs
/// without `--via`, so the line is the CLI module's (`cli_module::own_line`: the result's members
/// beside `outcome`, or `{outcome, message, details}`, exit 0 or 1), no longer the envelope;
/// `expected.json` was rewritten from that rule, not recorded from a binary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct GoldenCase {
    name: String,
    command: String,
    exit_code: i32,
    line: Value,
}

const CASES: &[CaseSpec] = &[
    case("recognize_success", "recognize", ExpectedKind::Success),
    case("recognize_failure", "recognize", ExpectedKind::Failure),
    case("detect_page_success", "detect-page", ExpectedKind::Success),
    case("detect_page_failure", "detect-page", ExpectedKind::Failure),
    case(
        "current_page_success",
        "current-page",
        ExpectedKind::Success,
    ),
    case(
        "current_page_failure",
        "current-page",
        ExpectedKind::Failure,
    ),
    case("is_visible_success", "is-visible", ExpectedKind::Success),
    case("is_visible_failure", "is-visible", ExpectedKind::Failure),
    case("tap_target_success", "tap-target", ExpectedKind::Success),
    case("tap_target_failure", "tap-target", ExpectedKind::Failure),
    case("navigate_success", "navigate", ExpectedKind::Success),
    case("navigate_failure", "navigate", ExpectedKind::Failure),
    case(
        "package_validate_success",
        "package validate",
        ExpectedKind::Success,
    ),
    case(
        "package_validate_failure",
        "package validate",
        ExpectedKind::Failure,
    ),
    case(
        "package_build_task_retired",
        "package build-task",
        ExpectedKind::Failure,
    ),
    case(
        "package_build_pack_retired",
        "package build-pack",
        ExpectedKind::Failure,
    ),
    case(
        "lab_validate_success",
        "lab validate",
        ExpectedKind::Success,
    ),
    case(
        "lab_validate_failure",
        "lab validate",
        ExpectedKind::Failure,
    ),
    case("lab_run_success", "lab run", ExpectedKind::Success),
    case("lab_run_failure", "lab run", ExpectedKind::Failure),
    case("detect_success", "detect", ExpectedKind::Success),
    case("detect_failure", "detect", ExpectedKind::Failure),
    prepared_case(
        "env_resolve_success",
        "env resolve",
        ExpectedKind::Success,
        Preparation::Detect,
    ),
    case("env_resolve_failure", "env resolve", ExpectedKind::Failure),
    prepared_case(
        "env_status_success",
        "env status",
        ExpectedKind::Success,
        Preparation::Detect,
    ),
    prepared_case(
        "env_status_failure",
        "env status",
        ExpectedKind::Failure,
        Preparation::DetectThenStale,
    ),
    case("observe_success", "observe", ExpectedKind::Success),
    case("observe_failure", "observe", ExpectedKind::Failure),
    case("do_success", "do", ExpectedKind::Success),
    case("do_failure", "do", ExpectedKind::Failure),
];

const fn case(name: &'static str, command: &'static str, expected_kind: ExpectedKind) -> CaseSpec {
    prepared_case(name, command, expected_kind, Preparation::None)
}

const fn prepared_case(
    name: &'static str,
    command: &'static str,
    expected_kind: ExpectedKind,
    preparation: Preparation,
) -> CaseSpec {
    CaseSpec {
        name,
        command,
        expected_kind,
        preparation,
    }
}

#[test]
fn protocol_goldens_match_current_cli() {
    let actual = capture_cases();
    if env::var_os(RECORD_ENV).is_some() {
        write_goldens(&actual);
        return;
    }

    let expected = read_goldens();
    assert_eq!(
        expected.len(),
        CASES.len(),
        "golden case count must cover the complete A1 matrix"
    );
    assert_eq!(actual, expected);
}

#[test]
fn observe_success_projection_is_invariant_to_fixture_root_length() {
    let parent = TempDir::new().expect("projection roots");
    let short_parent = parent.path().join("s");
    let long_parent = parent
        .path()
        .join("observe-success-long-fixture-root-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx");
    fs::create_dir_all(&short_parent).expect("short projection root");
    fs::create_dir_all(&long_parent).expect("long projection root");
    assert!(
        long_parent.as_os_str().len() >= short_parent.as_os_str().len() + 48,
        "projection roots must exercise materially different absolute path lengths"
    );

    let case = CASES
        .iter()
        .find(|case| case.name == "observe_success")
        .expect("observe_success case");
    let short = capture_case(case, Fixture::new_in(case.name, &short_parent));
    let long = capture_case(case, Fixture::new_in(case.name, &long_parent));

    assert_eq!(short, long);
    assert_eq!(
        short.line.pointer("/frame_path"),
        Some(&json!("observe.png"))
    );
    let expected = read_goldens()
        .into_iter()
        .find(|case| case.name == "observe_success")
        .expect("observe success golden");
    assert_eq!(
        short.line.pointer("/observation"),
        expected.line.pointer("/observation")
    );
    assert_eq!(
        short.line.pointer("/actions"),
        Some(&json!([{
            "id": "home_to_target"
        }]))
    );
    assert_eq!(
        short.line.pointer("/targets"),
        Some(&json!([{
            "id": "home_button",
            "passed": true,
            "score": 1.0
        }]))
    );
}

#[test]
fn matrix_covers_active_success_failure_and_retired_refusal_paths() {
    let active = [
        "recognize",
        "detect-page",
        "current-page",
        "is-visible",
        "tap-target",
        "navigate",
        "package validate",
        "lab validate",
        "lab run",
        "detect",
        "env resolve",
        "env status",
        "observe",
        "do",
    ];
    let retired = ["package build-task", "package build-pack"];
    let mut commands = BTreeMap::<&str, Vec<ExpectedKind>>::new();
    for case in CASES {
        commands
            .entry(case.command)
            .or_default()
            .push(case.expected_kind);
    }

    for command in active {
        let kinds = commands
            .remove(command)
            .unwrap_or_else(|| panic!("{command} is missing from the active inventory"));
        assert!(
            kinds.contains(&ExpectedKind::Success),
            "{command} is missing a success path"
        );
        assert!(
            kinds.contains(&ExpectedKind::Failure),
            "{command} is missing a failure path"
        );
    }
    for command in retired {
        assert_eq!(
            commands.remove(command),
            Some(vec![ExpectedKind::Failure]),
            "{command} must have its explicit refusal path"
        );
    }
    assert!(
        commands.is_empty(),
        "unclassified matrix commands: {commands:?}"
    );
}

#[test]
fn normalizer_replaces_only_dynamic_protocol_fields() {
    let temp = TempDir::new().expect("temp");
    let mut value = json!({
        "req_id": "req_123",
        "reco_id": "reco_456",
        "detector_id": "detect_resolution",
        "generated_at_unix_ms": 123,
        "instance_id": "envinst_abcdef",
        "correlation_id": "correlation_abcdef",
        "artifact_id": "artifact_0123456789abcdef0123456789abcdef",
        "object_key": "artifacts/ab/artifact_0123456789abcdef0123456789abcdef.png",
        "source_result": "detect_resolution@123",
        "task_request_id": "request_18c92f12756e42b00000000000000005",
        "response_deadline_monotonic_ms": 60071,
        "lease_expires_at_monotonic_ms": 65071,
        "input_sha256": "0123456789abcdef",
        "message": "hash mismatch: expected 0000000000000000000000000000000000000000000000000000000000000000, actual ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
        "path": temp.path().join("result.json").display().to_string(),
        "ledger_path": "runtime-global-ledger/correlation_abcdef",
        "schema_version": "0.2",
        "confidence": 0.9876543,
        "elapsed_us": {"state": "measured", "value": 23},
        "remaining_us": 100,
        "total_us": 23,
        "max_us": 23,
        "attempts": 1,
        "expired": false,
        "evaluations": [{
            "evaluation_duration_ms": 27,
            "matched": true
        }]
    });

    normalize_value(&mut value, temp.path(), None, false);

    assert_eq!(value["req_id"], "<REQ_ID>");
    assert_eq!(value["reco_id"], "<RECO_ID>");
    assert_eq!(value["generated_at_unix_ms"], "<TIME>");
    assert_eq!(value["instance_id"], "<IID>");
    assert_eq!(value["correlation_id"], "<CORRELATION_ID>");
    assert_eq!(value["artifact_id"], "<ARTIFACT_ID>");
    assert_eq!(value["object_key"], "artifacts/ab/<ARTIFACT_ID>.png");
    assert_eq!(value["source_result"], "detect_resolution@<TIME>");
    assert_eq!(value["task_request_id"], "<REQUEST_ID>");
    assert_eq!(value["response_deadline_monotonic_ms"], "<TIME>");
    assert_eq!(value["lease_expires_at_monotonic_ms"], "<TIME>");
    assert_eq!(value["input_sha256"], "<INPUT_SHA256>");
    assert_eq!(
        value["message"],
        "hash mismatch: expected <SHA256>, actual <SHA256>"
    );
    assert_eq!(value["path"], "<PATH>");
    assert_eq!(
        value["ledger_path"],
        "runtime-global-ledger/<CORRELATION_ID>"
    );
    assert_eq!(value["detector_id"], "detect_resolution");
    assert_eq!(value["schema_version"], "0.2");
    assert_eq!(value["confidence"], 0.9876543);
    assert_eq!(
        value["elapsed_us"],
        json!({"state": "measured", "value": "<MICROSECONDS>"})
    );
    assert_eq!(value["remaining_us"], "<MICROSECONDS>");
    assert_eq!(value["total_us"], "<MICROSECONDS>");
    assert_eq!(value["max_us"], "<MICROSECONDS>");
    assert_eq!(value["attempts"], 1);
    assert_eq!(value["expired"], false);
    assert!(
        value["evaluations"][0]
            .get("evaluation_duration_ms")
            .is_none()
    );
    assert_eq!(value["evaluations"][0]["matched"], true);

    let configuration = json!({
        "artifact_id": "artifact_0123456789abcdef0123456789abcdef",
        "byte_count": 941,
        "correlation_id": "correlation_0123456789abcdef0123456789abcdef",
        "created_at_unix_ms": 123,
        "frame_id": "frame_0123456789abcdef0123456789abcdef",
        "kind": "diagnostic.json",
        "media_type": "application/json",
        "object_key": "artifacts/aa/artifact_0123456789abcdef0123456789abcdef.json",
        "producer": "artifact_store",
        "redaction_state": "not_required",
        "retention_class": "debug_full",
        "run_id": "run_0123456789abcdef0123456789abcdef",
        "sha256": format!("sha256:{}", "aa".repeat(32))
    });
    let mut another_configuration = configuration.clone();
    another_configuration["sha256"] = json!(format!("sha256:{}", "bc".repeat(32)));
    another_configuration["object_key"] =
        json!("artifacts/bc/artifact_0123456789abcdef0123456789abcdef.json");
    another_configuration["byte_count"] = json!(1024);
    let mut png = configuration.clone();
    png["kind"] = json!("capture.frame");
    png["media_type"] = json!("image/png");
    png["producer"] = json!("capture_store");
    png["sha256"] =
        json!("sha256:0f7765869d223939f02d7dd514fb591face3ce6f938e944d95762ed6c2184979");
    png["object_key"] = json!("artifacts/0f/artifact_0123456789abcdef0123456789abcdef.png");
    png["byte_count"] = json!(82);
    let mut other_producer = configuration.clone();
    other_producer["producer"] = json!("capture_pipeline");
    let mut protocol = json!({
        "artifacts": [configuration, another_configuration, png, other_producer],
        "event_type": "artifact.verified",
        "sequence": 17,
        "links": {
            "request_id": "request_0123456789abcdef0123456789abcdef",
            "run_id": "run_0123456789abcdef0123456789abcdef",
            "frame_id": "frame_0123456789abcdef0123456789abcdef"
        },
        "payload": {"outcome": "success", "executed_steps": 0, "timeout_ms": 480000},
        "sha256": format!("sha256:{}", "aa".repeat(32)),
        "byte_count": 941
    });
    let mut ordinary_case = protocol.clone();
    normalize_value(&mut ordinary_case, temp.path(), None, false);
    normalize_value(&mut protocol, temp.path(), None, true);
    assert_eq!(protocol["artifacts"][0], protocol["artifacts"][1]);
    assert_eq!(protocol["artifacts"][0]["sha256"], "<SHA256>");
    assert_eq!(protocol["artifacts"][0]["byte_count"], "<BYTES>");
    assert_eq!(
        protocol["artifacts"][0]["object_key"],
        "artifacts/<SHARD>/<ARTIFACT_ID>.json"
    );
    assert_eq!(
        ordinary_case["artifacts"][0]["sha256"],
        configuration["sha256"]
    );
    assert_eq!(ordinary_case["artifacts"][0]["byte_count"], 941);
    assert_eq!(
        ordinary_case["artifacts"][0]["object_key"],
        "artifacts/aa/<ARTIFACT_ID>.json"
    );
    for index in 0..2 {
        ordinary_case["artifacts"][index]["sha256"] = json!("<SHA256>");
        ordinary_case["artifacts"][index]["byte_count"] = json!("<BYTES>");
        ordinary_case["artifacts"][index]["object_key"] =
            json!("artifacts/<SHARD>/<ARTIFACT_ID>.json");
    }
    assert_eq!(protocol, ordinary_case);
}

#[test]
fn normalizer_stabilizes_localized_os_error_text() {
    let temp = TempDir::new().expect("temp");
    let missing = temp.path().join("missing.png");
    let mut chinese = json!({
        "error": {
            "code": "device_error",
            "message": format!(
                "failed to read {}: 系统找不到指定的文件。 (os error 2)",
                missing.display()
            )
        }
    });
    let mut english = json!({
        "error": {
            "code": "device_error",
            "message": format!(
                "failed to read {}: The system cannot find the file specified. (os error 2)",
                missing.display()
            )
        }
    });

    normalize_value(&mut chinese, temp.path(), None, false);
    normalize_value(&mut english, temp.path(), None, false);

    assert_eq!(chinese, english);
    assert_eq!(chinese["error"]["code"], "device_error");
    assert_eq!(
        chinese["error"]["message"],
        format!(
            "failed to read {}: <OS_ERROR_TEXT> (os error 2)",
            Path::new("<PATH>").join("missing.png").display()
        )
    );

    let mut context_only = "operation failed: localized text (os error 5)".to_string();
    normalize_string(&mut context_only, temp.path(), Some("message"));
    assert_eq!(
        context_only,
        "operation failed: <OS_ERROR_TEXT> (os error 5)"
    );
}

#[test]
fn os_error_normalizer_preserves_semantic_differences() {
    let temp = TempDir::new().expect("temp");
    let normalize = |message: String| {
        let mut message = message;
        normalize_string(&mut message, temp.path(), Some("message"));
        message
    };
    let missing = temp.path().join("missing.png");
    let other = temp.path().join("other.png");
    let baseline = normalize(format!(
        "failed to read {}: localized text (os error 2)",
        missing.display()
    ));

    assert_eq!(
        baseline,
        normalize(format!(
            "failed to read {}: localized: text (os error 2)",
            missing.display()
        ))
    );
    assert_ne!(
        baseline,
        normalize(format!(
            "failed to read {}: localized text (os error 3)",
            missing.display()
        ))
    );
    assert_ne!(
        baseline,
        normalize(format!(
            "failed to read {}: localized text (os error 2)",
            other.display()
        ))
    );
    assert_ne!(
        baseline,
        normalize(format!(
            "failed to open {}: localized text (os error 2)",
            missing.display()
        ))
    );
}

#[test]
fn os_error_normalizer_leaves_non_matching_text_unchanged() {
    let temp = TempDir::new().expect("temp");
    let samples = [
        "failed to read <PATH>\\missing.png: localized text (os error 2) trailing",
        "failed to read <PATH>\\missing.png: localized text (os error two)",
        "localized text (os error 2)",
        "failed to read <PATH>\\missing.png:  (os error 2)",
    ];

    for sample in samples {
        let mut message = sample.to_string();
        normalize_string(&mut message, temp.path(), Some("message"));
        assert_eq!(message, sample);
    }

    let mut non_message =
        "failed to read <PATH>\\missing.png: localized text (os error 2)".to_string();
    let original = non_message.clone();
    normalize_string(&mut non_message, temp.path(), Some("diagnostic"));
    assert_eq!(non_message, original);
}

fn capture_cases() -> Vec<GoldenCase> {
    CASES
        .iter()
        .map(|case| capture_case(case, Fixture::new(case.name)))
        .collect()
}

fn capture_case(case: &CaseSpec, fixture: Fixture) -> GoldenCase {
    fixture.prepare(case.preparation);
    let output = fixture.run(&fixture.args(case.name));
    assert_protocol_channels(case, &output);
    let mut line = parse_single_envelope(&output.stdout, case.name);
    assert_expected_kind(case, &output, &line);
    normalize_value(
        &mut line,
        fixture.root(),
        None,
        case.name == "lab_run_success",
    );
    GoldenCase {
        name: case.name.to_string(),
        command: case.command.to_string(),
        exit_code: output.status.code().unwrap_or(-1),
        line: canonicalize(line),
    }
}

fn assert_expected_kind(case: &CaseSpec, output: &Output, line: &Value) {
    // Workflow #434 LAB-2b: the line's own outcome says whether it succeeded.
    let ok = line.pointer("/outcome/category").and_then(Value::as_str) == Some("success");
    match case.expected_kind {
        ExpectedKind::Success => assert!(
            output.status.success() && ok,
            "{} was expected to succeed: {}",
            case.name,
            String::from_utf8_lossy(&output.stdout)
        ),
        ExpectedKind::Failure => {
            let semantic_failure = line
                .pointer("/status")
                .and_then(Value::as_str)
                .is_some_and(|status| matches!(status, "stale" | "needs_detection"));
            assert!(
                !output.status.success() || !ok || semantic_failure,
                "{} was expected to exercise a failure path: {}",
                case.name,
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }
}

fn assert_protocol_channels(case: &CaseSpec, output: &Output) {
    assert!(
        !output.stdout.is_empty(),
        "{} produced empty stdout",
        case.name
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("\"schema_version\"")
            && !stderr.contains("\"runtime_version\"")
            && !stderr.contains("\"command\""),
        "{} leaked protocol data to stderr: {stderr}",
        case.name
    );
}

fn parse_single_envelope(stdout: &[u8], case: &str) -> Value {
    let mut stream = serde_json::Deserializer::from_slice(stdout).into_iter::<Value>();
    let value = stream
        .next()
        .unwrap_or_else(|| panic!("{case} produced no JSON envelope"))
        .unwrap_or_else(|err| panic!("{case} produced partial or invalid JSON: {err}"));
    assert!(
        stream.next().is_none(),
        "{case} produced more than one JSON value on stdout"
    );
    value
}

fn normalize_value(
    value: &mut Value,
    root: &Path,
    key: Option<&str>,
    configuration_artifacts: bool,
) {
    match value {
        Value::Object(object) => {
            // Writer endpoints and the immediately preceding command depend on thread
            // scheduling. Keep missing/incomplete states and original results visible.
            if matches!(
                key,
                Some("send_returned" | "writer_received" | "started" | "finished")
            ) && let Ok(endpoint) = serde_json::from_value::<
                actingcommand_contract::TaskTimingWriterEndpoint,
            >(Value::Object(object.clone()))
                && matches!(
                    endpoint,
                    actingcommand_contract::TaskTimingWriterEndpoint::AtSendStart
                        | actingcommand_contract::TaskTimingWriterEndpoint::BeforeSendStart {
                            distance_us: actingcommand_contract::ObservedMicroseconds::Measured { .. }
                        }
                        | actingcommand_contract::TaskTimingWriterEndpoint::AfterSendStart {
                            distance_us: actingcommand_contract::ObservedMicroseconds::Measured { .. }
                        }
                )
            {
                *value = json!("<PROCESS_INSTANT>");
                return;
            }
            if key == Some("writer") {
                if matches!(
                    object.get("receive_order").and_then(Value::as_str),
                    Some("before_send_returned" | "at_send_return" | "after_send_returned")
                ) {
                    object.insert("receive_order".to_owned(), json!("<WRITER_RECEIVE_ORDER>"));
                }
                if matches!(
                    object.get("previous_work_relation").and_then(Value::as_str),
                    Some(
                        "completed_by_send_start"
                            | "overlaps_send"
                            | "started_at_or_after_send_return"
                    )
                ) {
                    object.insert(
                        "previous_work_relation".to_owned(),
                        json!("<PREVIOUS_WORK_RELATION>"),
                    );
                }
                if object.get("previous_command").is_some_and(|command| {
                    serde_json::from_value::<actingcommand_contract::TaskTimingWriterCommand>(
                        command.clone(),
                    )
                    .is_ok()
                }) {
                    object.insert("previous_command".to_owned(), json!("<WRITER_COMMAND>"));
                }
            }
            if matches!(key, Some("elapsed_us" | "limit_us"))
                && object.get("state").and_then(Value::as_str) == Some("measured")
                && object.get("value").is_some_and(Value::is_u64)
            {
                object.insert("value".to_owned(), json!("<MICROSECONDS>"));
            }
            if configuration_artifacts
                && key == Some("artifacts")
                && object.get("kind").and_then(Value::as_str) == Some("diagnostic.json")
                && object.get("producer").and_then(Value::as_str) == Some("artifact_store")
                && object.get("media_type").and_then(Value::as_str) == Some("application/json")
                && let Ok(reference) = serde_json::from_value::<ProjectedArtifactReference>(
                    Value::Object(object.clone()),
                )
                && reference.sha256.len() == 71
                && reference.sha256.is_ascii()
                && reference.object_key.is_some()
                && reference.validate().is_ok()
            {
                object.insert("sha256".to_string(), json!("<SHA256>"));
                object.insert("byte_count".to_string(), json!("<BYTES>"));
                object.insert(
                    "object_key".to_string(),
                    json!("artifacts/<SHARD>/<ARTIFACT_ID>.json"),
                );
            }
            // Geometry observation clocks are wall-clock SystemTime values.
            if matches!(key, Some("captured_at" | "sampled_at"))
                && object.get("secs_since_epoch").is_some_and(Value::is_u64)
                && object.get("nanos_since_epoch").is_some_and(Value::is_u64)
            {
                *value = json!("<TIME>");
                return;
            }
            object.remove("evaluation_duration_ms");
            // Host-measured backend spans vary per run like evaluation_duration_ms.
            object.remove("capture_acquire_us");
            object.remove("touch_response_us");
            // Workflow #385 MEM-1: a run's package load time varies per run; the golden keeps
            // neither member of the measurement.
            object.remove("package_load_ms");
            object.remove("package_load_bytes");
            for (field, child) in object {
                normalize_value(child, root, Some(field), configuration_artifacts);
            }
        }
        Value::Array(values) => {
            for child in values {
                normalize_value(child, root, key, configuration_artifacts);
            }
        }
        Value::String(text) => normalize_string(text, root, key),
        Value::Number(_) if matches!(key, Some("remaining_us" | "total_us" | "max_us")) => {
            *value = json!("<MICROSECONDS>");
        }
        Value::Number(_)
            if key.is_some_and(|field| {
                field.ends_with("_unix_ms")
                    || matches!(
                        field,
                        "response_deadline_monotonic_ms" | "lease_expires_at_monotonic_ms"
                    )
            }) =>
        {
            *value = Value::String("<TIME>".to_string());
        }
        Value::Number(_)
            if key.is_some_and(|field| {
                field.ends_with("_at_ms") || matches!(field, "holder_pid")
            }) =>
        {
            *value = Value::String(
                if key == Some("holder_pid") {
                    "<PID>"
                } else {
                    "<TIME>"
                }
                .to_string(),
            );
        }
        Value::Number(_)
            if key.is_some_and(|field| {
                matches!(field, "total_before_bytes" | "total_after_bytes")
            }) =>
        {
            *value = Value::String("<BYTES>".to_string());
        }
        _ => {}
    }
}

fn normalize_string(text: &mut String, root: &Path, key: Option<&str>) {
    match key {
        Some("req_id") => {
            *text = "<REQ_ID>".to_string();
            return;
        }
        Some("reco_id") => {
            *text = "<RECO_ID>".to_string();
            return;
        }
        Some("event_id") => {
            *text = "<EVENT_ID>".to_string();
            return;
        }
        Some("owner_epoch") => {
            *text = "<OWNER_EPOCH>".to_string();
            return;
        }
        Some("request_id" | "task_request_id" | "admission_request_id") => {
            *text = "<REQUEST_ID>".to_string();
            return;
        }
        Some("task_id") => {
            *text = "<TASK_ID>".to_string();
            return;
        }
        Some("frame_id") => {
            *text = "<FRAME_ID>".to_string();
            return;
        }
        Some("recognition_id") => {
            *text = "<RECOGNITION_ID>".to_string();
            return;
        }
        Some("run_id") => {
            *text = "<RUN_ID>".to_string();
            return;
        }
        Some("action_id") => {
            *text = "<ACTION_ID>".to_string();
            return;
        }
        Some("lease_id") => {
            *text = "<LEASE_ID>".to_string();
            return;
        }
        Some("correlation_id") => {
            *text = "<CORRELATION_ID>".to_string();
            return;
        }
        Some("artifact_id") => {
            *text = "<ARTIFACT_ID>".to_string();
            return;
        }
        Some("output_zip_sha256") => {
            *text = "<OUTPUT_SHA256>".to_string();
            return;
        }
        Some("input_sha256") => {
            *text = "<INPUT_SHA256>".to_string();
            return;
        }
        // Workflow #463 CH-1 (ledger revision 9): the content hash a run's admission records,
        // the SHA-256 of the package file the case writes; the gate tests of the Runtime pin its
        // value against containment's measure.
        Some("content_hash") => {
            *text = "<CONTENT_HASH>".to_string();
            return;
        }
        Some("instance_id") if text.starts_with("envinst_") => {
            *text = "<IID>".to_string();
            return;
        }
        Some("instance_id") if text.starts_with("instance_") => {
            *text = "<INSTANCE_ID>".to_string();
            return;
        }
        Some(field)
            if path_field(field)
                && (text.starts_with("runtime-global-ledger/correlation_")
                    || text.starts_with("runtime-global-ledger\\correlation_")) =>
        {
            *text = "runtime-global-ledger/<CORRELATION_ID>".to_string();
            return;
        }
        Some(field) if path_field(field) && Path::new(text).is_absolute() => {
            *text = "<PATH>".to_string();
            return;
        }
        _ => {}
    }

    if text.starts_with("envinst_") {
        *text = "<IID>".to_string();
        return;
    }
    if key == Some("source_result")
        && let Some((prefix, timestamp)) = text.rsplit_once('@')
        && timestamp
            .chars()
            .all(|character| character.is_ascii_digit())
    {
        *text = format!("{prefix}@<TIME>");
        return;
    }
    let root_text = root.display().to_string();
    let slash_root = root_text.replace('\\', "/");
    *text = text
        .replace(&root_text, "<PATH>")
        .replace(&slash_root, "<PATH>");
    if key == Some("message") {
        replace_embedded_sha256(text);
        normalize_localized_os_error(text);
    }
    replace_embedded_instance_id(text);
    replace_embedded_artifact_id(text);
}

fn normalize_localized_os_error(text: &mut String) {
    const SUFFIX_PREFIX: &str = " (os error ";

    let Some(suffix_start) = text.rfind(SUFFIX_PREFIX) else {
        return;
    };
    if !text.ends_with(')') {
        return;
    }

    let code_start = suffix_start + SUFFIX_PREFIX.len();
    let code = &text[code_start..text.len() - 1];
    if code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return;
    }

    let prefix = &text[..suffix_start];
    let delimiter_start = if let Some(path_start) = prefix.find("<PATH>") {
        let search_start = path_start + "<PATH>".len();
        prefix[search_start..]
            .find(": ")
            .map(|offset| search_start + offset)
    } else {
        prefix.rfind(": ")
    };
    let Some(delimiter_start) = delimiter_start else {
        return;
    };
    let context = &prefix[..delimiter_start];
    let localized_text = &prefix[delimiter_start + 2..];
    if localized_text.is_empty() {
        return;
    }

    *text = format!("{context}: <OS_ERROR_TEXT> (os error {code})");
}

fn replace_embedded_sha256(text: &mut String) {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_hexdigit() {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - start == 64 {
            ranges.push(start..end);
        }
        start = end;
    }
    for range in ranges.into_iter().rev() {
        text.replace_range(range, "<SHA256>");
    }
}

fn replace_embedded_instance_id(text: &mut String) {
    let Some(start) = text.find("envinst_") else {
        return;
    };
    let suffix = &text[start + "envinst_".len()..];
    let id_len = suffix
        .chars()
        .take_while(|character| character.is_ascii_lowercase() || ('2'..='7').contains(character))
        .count();
    if id_len == 0 {
        return;
    }
    text.replace_range(start..start + "envinst_".len() + id_len, "<IID>");
}

fn replace_embedded_artifact_id(text: &mut String) {
    let Some(start) = text.find("artifact_") else {
        return;
    };
    let suffix = &text[start + "artifact_".len()..];
    let id_len = suffix.chars().take_while(char::is_ascii_hexdigit).count();
    if id_len != 32 {
        return;
    }
    text.replace_range(start..start + "artifact_".len() + id_len, "<ARTIFACT_ID>");
}

fn path_field(field: &str) -> bool {
    matches!(
        field,
        "path"
            | "zip"
            | "out"
            | "repo"
            | "resource_root"
            | "result_zip"
            | "run_dir"
            | "result_path"
            | "ledger_path"
            | "manifest"
            | "operation"
            | "pack"
            | "pages"
            | "navigation"
            | "source_result"
    ) || field.ends_with("_path")
}

fn canonicalize(value: Value) -> Value {
    match value {
        Value::Object(object) => {
            let sorted = object
                .into_iter()
                .map(|(key, value)| (key, canonicalize(value)))
                .collect::<BTreeMap<_, _>>();
            Value::Object(sorted.into_iter().collect::<Map<_, _>>())
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonicalize).collect()),
        other => other,
    }
}

fn read_goldens() -> Vec<GoldenCase> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_PATH);
    let bytes = fs::read(&path).unwrap_or_else(|err| {
        panic!(
            "failed to read {}: {err}; run scripts/actinglab/record-goldens.ps1 explicitly",
            path.display()
        )
    });
    serde_json::from_slice(&bytes).expect("static golden expectations must be valid JSON")
}

fn write_goldens(cases: &[GoldenCase]) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN_PATH);
    let mut bytes = serde_json::to_vec_pretty(cases).expect("serialize goldens");
    bytes.push(b'\n');
    fs::write(&path, bytes).unwrap_or_else(|err| panic!("write {}: {err}", path.display()));
}

struct Fixture {
    temp: TempDir,
    resource_root: PathBuf,
    package_repo: PathBuf,
    state_root: PathBuf,
    runtime_root: PathBuf,
    run_root: PathBuf,
    red_scene: PathBuf,
    blue_scene: PathBuf,
    missing_scene: PathBuf,
    safe_package: PathBuf,
    bad_hash_package: PathBuf,
    lab_package: PathBuf,
    semantic_package: PathBuf,
    fake_adb: PathBuf,
    _runtime_host: Option<RuntimeHost>,
}

impl Fixture {
    fn new(case: &str) -> Self {
        let temp = TempDir::new().expect("temp");
        Self::with_temp(case, temp)
    }

    fn new_in(case: &str, parent: &Path) -> Self {
        let temp = TempDir::new_in(parent).expect("temp in projection root");
        Self::with_temp(case, temp)
    }

    fn with_temp(case: &str, temp: TempDir) -> Self {
        let root = temp.path();
        let resource_root = root.join("resources");
        let package_repo = root.join("package-repo");
        let state_root = root.join("state");
        let runtime_root = state_root.join("runtime");
        let run_root = root.join("runs");
        let red_scene = root.join("red.png");
        let blue_scene = root.join("blue.png");
        let lab_scene = root.join("lab-scene.png");
        let missing_scene = root.join("missing.png");
        let safe_package = root.join("safe.zip");
        let bad_hash_package = root.join("bad-hash.zip");
        let lab_package = root.join("lab.zip");
        let semantic_package = root.join("semantic.zip");

        fs::create_dir_all(&state_root).expect("state root");
        fs::create_dir_all(&run_root).expect("run root");
        fs::write(&red_scene, encode_png(1, 1, [255, 0, 0])).expect("red scene");
        fs::write(&blue_scene, encode_png(1, 1, [0, 0, 255])).expect("blue scene");
        fs::write(&lab_scene, encode_png(2, 2, [255, 0, 0])).expect("lab scene");
        write_semantic_resources(&resource_root);
        write_semantic_package(&semantic_package, &resource_root);
        write_package_repo(&package_repo);
        write_safe_packages(&safe_package, &bad_hash_package);
        write_lab_package(&lab_package, &encode_png(2, 2, [255, 0, 0]));
        let fake_adb = write_fake_adb(root, &lab_scene, case);
        let runtime_host = (case == "lab_run_success").then(|| {
            let instance_id = *IdentifierIssuer::new()
                .expect("identifier issuer")
                .mint_instance_id()
                .expect("instance id")
                .transport();
            RuntimeHost::start(
                RuntimeHostConfig::new(&runtime_root, b"actinglab-golden-runtime"),
                Arc::new(GoldenRuntimeProvider { instance_id }),
            )
            .expect("golden Runtime host")
        });

        Self {
            temp,
            resource_root,
            package_repo,
            state_root,
            runtime_root,
            run_root,
            red_scene,
            blue_scene,
            missing_scene,
            safe_package,
            bad_hash_package,
            lab_package,
            semantic_package,
            fake_adb,
            _runtime_host: runtime_host,
        }
    }

    fn root(&self) -> &Path {
        self.temp.path()
    }

    fn prepare(&self, preparation: Preparation) {
        match preparation {
            Preparation::None => {}
            Preparation::Detect | Preparation::DetectThenStale => {
                let output = self.run(&self.detect_args("detect_resolution"));
                assert_eq!(
                    output.status.code(),
                    Some(0),
                    "env preparation failed: {}",
                    String::from_utf8_lossy(&output.stdout)
                );
                if matches!(preparation, Preparation::DetectThenStale) {
                    let catalog = self.resource_root.join("env-detection/detections.json");
                    let mut value: Value =
                        serde_json::from_slice(&fs::read(&catalog).expect("catalog"))
                            .expect("catalog JSON");
                    value["detections"][0]["version"] = json!("2");
                    fs::write(
                        catalog,
                        serde_json::to_vec_pretty(&value).expect("stale catalog"),
                    )
                    .expect("write stale catalog");
                }
            }
        }
    }

    fn run(&self, args: &[OsString]) -> Output {
        let binary = env!("CARGO_BIN_EXE_actinglab");
        Command::new(binary)
            .args(args)
            .current_dir(self.root())
            .env(
                "ACTINGLAB_CONFIG_PATH",
                self.root().join("missing-config.json"),
            )
            .env("LOCALAPPDATA", &self.state_root)
            .env("APPDATA", &self.state_root)
            .env(
                "ACTINGLAB_SESSION_STATE_DIR",
                self.state_root.join("session"),
            )
            .env("ACTINGCOMMAND_ADB_PATH", &self.fake_adb)
            .env("ACTINGCOMMAND_RUNTIME_STATE_ROOT", &self.runtime_root)
            .env_remove("ACTINGLAB_REQUIRE_SESSION_DAEMON")
            // Workflow #434 LAB-6S2-B1 fix 1: the receipt `lab_run_success` pins carries the
            // process's word, `Lab-CLI` only without the initiator's variable.
            .env_remove("ACTINGCOMMAND_INITIATOR")
            .output()
            .expect("run actinglab")
    }

    fn args(&self, name: &str) -> Vec<OsString> {
        let common = || {
            vec![
                os("--json"),
                os("--resource-root"),
                self.resource_root.clone().into_os_string(),
                os("--run-root"),
                self.run_root.clone().into_os_string(),
                os("--game"),
                os("fixture-game-a"),
                os("--server"),
                os("s1"),
            ]
        };
        let scene = |base: &mut Vec<OsString>, path: &Path| {
            base.push(os("--scene"));
            base.push(path.as_os_str().to_os_string());
        };
        let mut args = common();
        if name == "lab_run_success" {
            args = vec![
                os("--json"),
                os("--resource-root"),
                self.resource_root.clone().into_os_string(),
                os("--game"),
                os("fixture-game-a"),
                os("--server"),
                os("s1"),
            ];
        }

        match name {
            "recognize_success" => {
                args.extend([os("recognize"), os("--target"), os("home_anchor")]);
                scene(&mut args, &self.red_scene);
            }
            "recognize_failure" => args.push(os("recognize")),
            "detect_page_success" => {
                args.push(os("detect-page"));
                scene(&mut args, &self.red_scene);
            }
            // Workflow #434 LAB-5B4: the case passed `--pack`, `--pack-root` and `--pages`, which
            // `detect-page` never read and now refuses; its failure is the package that is not
            // there (below), so its line is the same without them.
            "detect_page_failure" => {
                args.push(os("detect-page"));
                scene(&mut args, &self.red_scene);
            }
            "current_page_success" => {
                args.push(os("current-page"));
                scene(&mut args, &self.red_scene);
            }
            "current_page_failure" => {
                args.push(os("current-page"));
                scene(&mut args, &self.missing_scene);
            }
            "is_visible_success" => {
                args.extend([os("is-visible"), os("home_button")]);
                scene(&mut args, &self.red_scene);
            }
            "is_visible_failure" => args.push(os("is-visible")),
            "tap_target_success" => {
                args.extend([os("--dry-run"), os("tap-target"), os("home_button")]);
                scene(&mut args, &self.red_scene);
            }
            "tap_target_failure" => {
                args.extend([os("--dry-run"), os("tap-target"), os("home_button")]);
                scene(&mut args, &self.blue_scene);
            }
            "navigate_success" => {
                args.extend([os("--dry-run"), os("navigate"), os("--to"), os("target")]);
                scene(&mut args, &self.red_scene);
            }
            "navigate_failure" => {
                args.extend([os("--dry-run"), os("navigate"), os("--to"), os("missing")]);
                scene(&mut args, &self.red_scene);
            }
            "package_validate_success" => {
                args.extend([os("package"), os("validate"), os("--zip")]);
                args.push(self.safe_package.clone().into_os_string());
            }
            "package_validate_failure" => {
                args.extend([os("package"), os("validate"), os("--zip")]);
                args.push(self.bad_hash_package.clone().into_os_string());
            }
            "package_build_task_retired" => {
                args.extend([os("--dry-run"), os("package"), os("build-task")]);
                args.extend([os("--repo"), self.package_repo.clone().into_os_string()]);
                args.extend([os("--task"), os("operator_task")]);
                args.extend([os("--out"), self.root().join("task.zip").into_os_string()]);
            }
            "package_build_pack_retired" => {
                args.extend([os("--dry-run"), os("package"), os("build-pack")]);
                args.extend([os("--repo"), self.package_repo.clone().into_os_string()]);
                args.extend([os("--task"), os("missing_task")]);
                args.extend([os("--out"), self.root().join("task.zip").into_os_string()]);
            }
            "lab_validate_success" => {
                args.extend([os("lab"), os("validate"), os("--zip")]);
                args.push(self.lab_package.clone().into_os_string());
            }
            "lab_validate_failure" => {
                args.extend([os("lab"), os("validate"), os("--zip")]);
                args.push(self.safe_package.clone().into_os_string());
            }
            "lab_run_success" => {
                args.extend([
                    os("--instance"),
                    os("fixture:5555"),
                    os("lab"),
                    os("run"),
                    os("--zip"),
                    self.lab_package.clone().into_os_string(),
                    os("--out"),
                    self.root().join("lab-result.zip").into_os_string(),
                ]);
            }
            "lab_run_failure" => args.extend([os("lab"), os("run")]),
            "detect_success" => return self.detect_args("detect_resolution"),
            "detect_failure" => return self.detect_args("missing_detector"),
            "env_resolve_success" => {
                args.extend([
                    os("--instance"),
                    os("fixture:5555"),
                    os("env"),
                    os("resolve"),
                    os("--task"),
                    os("detect_resolution"),
                    os("--key"),
                    os("resolution"),
                ]);
            }
            "env_resolve_failure" => {
                args.extend([
                    os("--instance"),
                    os("fixture:5555"),
                    os("env"),
                    os("resolve"),
                    os("--task"),
                    os("detect_resolution"),
                    os("--key"),
                    os("resolution"),
                ]);
            }
            "env_status_success" | "env_status_failure" => {
                args.extend([
                    os("--instance"),
                    os("fixture:5555"),
                    os("env"),
                    os("status"),
                    os("--task"),
                    os("detect_resolution"),
                ]);
            }
            "observe_success" => {
                args.extend([
                    os("observe"),
                    os("--targets"),
                    os("home_button"),
                    os("--with-frame"),
                    os("observe.png"),
                ]);
                args.extend([os("--scene"), os("red.png")]);
            }
            "observe_failure" => {
                args.push(os("observe"));
                scene(&mut args, &self.missing_scene);
            }
            "do_success" => {
                args.extend([os("--dry-run"), os("do"), os("home_button")]);
                scene(&mut args, &self.red_scene);
            }
            "do_failure" => {
                args.extend([os("--dry-run"), os("do"), os("home_button")]);
                scene(&mut args, &self.blue_scene);
            }
            other => panic!("unknown golden case {other}"),
        }
        if matches!(
            name,
            "recognize_success"
                | "recognize_failure"
                | "detect_page_success"
                | "detect_page_failure"
                | "current_page_success"
                | "current_page_failure"
                | "is_visible_success"
                | "is_visible_failure"
                | "tap_target_success"
                | "tap_target_failure"
                | "navigate_success"
                | "navigate_failure"
                | "observe_success"
                | "observe_failure"
                | "do_success"
                | "do_failure"
        ) {
            // Workflow #336 PKG-S4 (option 丙): the package by its path only, so the failure case
            // names a package that is not there.
            let package = if name == "detect_page_failure" {
                self.root().join("missing-semantic.zip")
            } else {
                self.semantic_package.clone()
            };
            args.extend([os("--zip"), package.into_os_string()]);
        }
        args
    }

    fn detect_args(&self, detector: &str) -> Vec<OsString> {
        vec![
            os("--json"),
            os("--resource-root"),
            self.resource_root.clone().into_os_string(),
            os("--run-root"),
            self.run_root.clone().into_os_string(),
            os("--game"),
            os("fixture-game-a"),
            os("--server"),
            os("s1"),
            os("--instance"),
            os("fixture:5555"),
            os("detect"),
            os("--task"),
            os(detector),
            os("--scene"),
            self.red_scene.clone().into_os_string(),
        ]
    }
}

struct GoldenRuntimeProvider {
    instance_id: InstanceId,
}

struct GoldenCapture;

impl CaptureBackend for GoldenCapture {
    fn capture(&mut self) -> DeviceResult<Frame> {
        Frame::from_pixels(
            16,
            9,
            (0..16 * 9).flat_map(|_| [255, 0, 0]).collect(),
            PixelFormat::Rgb8,
            CaptureBackendName::AdbScreencap,
        )
    }
    fn observe_geometry(
        &mut self,
        _deadline: std::time::Instant,
    ) -> DeviceResult<actingcommand_contract::CaptureGeometryObservation> {
        use actingcommand_contract::{
            CaptureExtent, CaptureGeometry, CaptureGeometryObservation, CaptureGeometrySource,
            CaptureRotation, CaptureRotationObservation, CaptureRotationSource, CaptureWmSizeKind,
        };
        // The same 16x9 extent this sealed capture serves; no device is queried.
        let extent = CaptureExtent::new(16, 9).expect("positive sealed extent");
        Ok(CaptureGeometryObservation::Observed(CaptureGeometry {
            backend: CaptureBackendName::AdbScreencap,
            source: CaptureGeometrySource::AdbDefaultDisplay {
                serial: "<sealed-golden>".to_string(),
                wm_extent: extent,
                wm_size_kind: CaptureWmSizeKind::Physical,
            },
            logical_display_extent: extent,
            rotation: CaptureRotationObservation::Observed {
                rotation: CaptureRotation::R0,
                source: CaptureRotationSource::DumpsysDisplayOrientation,
            },
            sampled_at: std::time::SystemTime::now(),
            frame_transform: None,
            safe_insets: None,
        }))
    }
    fn close_once(
        &mut self,
        _authority: actingcommand_device::DeviceCloseAuthority,
    ) -> DeviceResult<actingcommand_device::DeviceResourceCloseOutcome> {
        Ok(actingcommand_device::DeviceResourceCloseOutcome::confirmed(
            0,
        ))
    }
}

impl ExecutionBackendProvider for GoldenRuntimeProvider {
    fn instance_aliases(&self) -> Vec<String> {
        vec!["fixture:5555".to_string()]
    }

    fn resolve(&self, instance_alias: &str) -> Option<ResolvedExecutionInstance> {
        (instance_alias == "fixture:5555")
            .then(|| ResolvedExecutionInstance::new(self.instance_id, "<sealed-golden>"))
    }

    fn open_input(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn InputBackend>>> {
        let open = || -> DeviceResult<Box<dyn InputBackend>> {
            Err(DeviceError::fatal(
                "recognize-only golden run must not open input",
            ))
        };
        let result: DeviceResult<Box<dyn InputBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Input,
            )
        })
    }

    fn open_capture(
        &self,
        instance_alias: &str,
        _memory: Option<&actingcommand_device::FrameMemoryBudget>,
    ) -> DeviceResult<actingcommand_device::OpenedBackend<Box<dyn CaptureBackend>>> {
        let open = || -> DeviceResult<Box<dyn CaptureBackend>> {
            if instance_alias != "fixture:5555" {
                return Err(DeviceError::fatal("unexpected golden instance"));
            }
            Ok(Box::new(GoldenCapture))
        };
        let result: DeviceResult<Box<dyn CaptureBackend>> = open();
        result.map(|backend| {
            actingcommand_device::OpenedBackend::unobserved(
                backend,
                actingcommand_contract::BackendOpenEntry::Capture,
            )
        })
    }

    // Slice #316-B3: the fake device always reports its assigned application in the
    // foreground, so the foreground gate passes exactly as before the gate existed.
    fn observe_foreground_application(
        &self,
        _instance_alias: &str,
    ) -> DeviceResult<actingcommand_runtime_host::ForegroundApplicationObservation> {
        Ok(
            actingcommand_runtime_host::ForegroundApplicationObservation {
                foreground: Some("neutral.application".to_owned()),
                foreground_user: None,
                assigned: "neutral.application".to_owned(),
                assigned_user: None,
            },
        )
    }

    fn control_application(
        &self,
        _witness: &actingcommand_contract::FencedWrite,
        _instance_alias: &str,
        _action: actingcommand_contract::ApplicationLifecycleAction,
    ) -> DeviceResult<()> {
        Err(DeviceError::fatal(
            "recognize-only golden run must not control applications",
        ))
    }
}

fn os(value: &str) -> OsString {
    OsString::from(value)
}

fn write_semantic_resources(root: &Path) {
    let recognition = root.join("recognition");
    let navigation = root.join("navigation");
    let env_detection = root.join("env-detection");
    fs::create_dir_all(&recognition).expect("recognition");
    fs::create_dir_all(&navigation).expect("navigation");
    fs::create_dir_all(&env_detection).expect("env detection");
    fs::write(
        recognition.join("fixture-game-a.s1.pack.json"),
        r#"{
            "schema_version":"0.3",
            "coordinate_space":{"width":1,"height":1},
            "targets":[
                {"type":"color","id":"home_anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0]},
                {"type":"color","id":"target_anchor","region":{"x":0,"y":0,"width":1,"height":1},"expected":[0,0,255]},
                {"type":"color","id":"home_button","region":{"x":0,"y":0,"width":1,"height":1},"expected":[255,0,0],"click":{"x":10,"y":20,"width":4,"height":6}}
            ]
        }"#,
    )
    .expect("pack");
    fs::write(
        recognition.join("fixture-game-a.s1.pages.json"),
        r#"{
            "schema_version":"0.3",
            "pages":[
                {"id":"fixture-game-a/home","required":["home_anchor"]},
                {"id":"fixture-game-a/target","required":["target_anchor"]}
            ]
        }"#,
    )
    .expect("pages");
    fs::write(
        navigation.join("fixture-game-a.s1.navigation.json"),
        r#"{
            "schema_version":"0.3",
            "game":"fixture-game-a",
            "server":"s1",
            "navigation":[{
                "id":"home_to_target",
                "from_page":"fixture-game-a/home",
                "to_page":"fixture-game-a/target",
                "click":{"kind":"rect","x":10,"y":20,"width":4,"height":6}
            }],
            "destructive_actions":[]
        }"#,
    )
    .expect("navigation");
    fs::write(
        env_detection.join("detections.json"),
        r#"{
            "schema_version":"env-detections.v1",
            "detections":[{
                "id":"detect_resolution",
                "version":"1",
                "game_id":"fixture-game-a",
                "server_id":"s1",
                "resource_pack_id":"golden-pack",
                "keys":[{
                    "key":"resolution",
                    "min_confidence":1.0,
                    "stale_below_confidence":1.0,
                    "ttl_ms":null,
                    "allowed_values":["1x1"],
                    "candidates":[{"value":"1x1","width":1,"height":1,"source":"golden-scene"}]
                }]
            }]
        }"#,
    )
    .expect("detections");
}

fn write_semantic_package(path: &Path, root: &Path) {
    let pack =
        fs::read(root.join("recognition/fixture-game-a.s1.pack.json")).expect("semantic pack");
    let pages =
        fs::read(root.join("recognition/fixture-game-a.s1.pages.json")).expect("semantic pages");
    let navigation = fs::read(root.join("navigation/fixture-game-a.s1.navigation.json"))
        .expect("semantic navigation");
    write_zip(
        path,
        &[
            (
                "control.json",
                br#"{"game":"fixture-game-a","server":"s1","entry_task_id":"task"}"#,
            ),
            (
                "resources/manifest.json",
                br#"{"schema_version":"0.3","entry_task_id":"task"}"#,
            ),
            ("resources/operations/task/task.json", br#"{}"#),
            ("resources/recognition/fixture-game-a.s1.pack.json", &pack),
            ("resources/recognition/fixture-game-a.s1.pages.json", &pages),
            (
                "resources/navigation/fixture-game-a.s1.navigation.json",
                &navigation,
            ),
        ],
    );
}

fn write_package_repo(root: &Path) {
    let assets = root.join("operations/operator_task/assets");
    fs::create_dir_all(&assets).expect("package assets");
    fs::create_dir_all(root.join("navigation")).expect("package navigation");
    fs::write(
        root.join("operations/resources.json"),
        r#"{"schema_version":"1.0","resources":[],"resource_count":0}"#,
    )
    .expect("package resources");
    fs::write(assets.join("HOME.png"), encode_png(1, 1, [255, 0, 0])).expect("package asset");
    fs::write(
        root.join("operations/operator_task/task.json"),
        r#"{
            "schema_version":"0.3",
            "task_id":"operator_task",
            "game":"fixture-game-a",
            "server_scope":["s1"],
            "locale":"zh-CN",
            "goal":"golden fixture",
            "coordinate_space":{"width":1280,"height":720},
            "defaults":{"template_threshold":0.9,"color_max_distance":20.0},
            "anchors":[{"id":"home","template":"assets/HOME.png","region":{"mode":"rect","rect":{"x":0,"y":0,"width":1,"height":1}},"threshold":0.8,"color_check":null}],
            "entry_page":"home",
            "target_page":"home",
            "operations":[{
                "id":"noop",
                "purpose":"golden fixture",
                "from":"home",
                "to":null,
                "click":{"kind":"rect","x":1,"y":1,"width":1,"height":1},
                "verify_template":null,
                "unguarded_trusted_coordinate":true,
                "consumes":[],
                "produces":[]
            }]
        }"#,
    )
    .expect("package task");
    fs::write(
        root.join("navigation/fixture-game-a.s1.navigation.json"),
        r#"{"schema_version":"0.3","control_points":[{"name":"home","point":[1,1]}]}"#,
    )
    .expect("package navigation file");
}

fn write_safe_packages(safe: &Path, bad_hash: &Path) {
    write_zip(
        safe,
        &[
            ("module/manifest.json", br#"{"schema_version":"0.2"}"#),
            ("module/operations/task/task.json", br#"{"id":"task"}"#),
            ("module/operations/resources.json", br#"{}"#),
        ],
    );
    // Workflow #336 PKG-S1: a manifest hash's text is no longer read, so the failure case
    // gives a `hashes` value that is not text, refused by the manifest declaration grammar.
    write_zip(
        bad_hash,
        &[
            (
                "module/manifest.json",
                br#"{"hashes":{"operations/resources.json":0}}"#,
            ),
            ("module/operations/task/task.json", br#"{}"#),
            ("module/operations/resources.json", br#"{}"#),
        ],
    );
}

fn write_lab_package(path: &Path, scene: &[u8]) {
    write_zip(
        path,
        &[
            (
                "control.json",
                br#"{
                    "schema_version":"Lab-1y.control.v1",
                    "package_id":"golden.task",
                    "execution_mode":"recognize_only",
                    "game":"fixture-game-a",
                    "server":"s1",
                    "resolution":{"width":16,"height":9},
                    "entry_task_id":"task"
                }"#,
            ),
            (
                "resources/manifest.json",
                br#"{"schema_version":"0.3","entry_task_id":"task"}"#,
            ),
            (
                "resources/operations/task/task.json",
                br#"{
                    "schema_version":"0.3",
                    "task_id":"task",
                    "game":"fixture-game-a",
                    "server_scope":["s1"],
                    "goal":"golden fixture",
                    "coordinate_space":{"width":16,"height":9},
                    "defaults":{"template_threshold":0.9,"color_max_distance":20.0},
                    "anchors":[{"id":"home","template":"assets/HOME.png"}],
                    "entry_page":"home",
                    "target_page":"home",
                    "operations":[{
                        "id":"noop",
                        "purpose":"golden fixture",
                        "from":"home",
                        "to":null,
                        "click":{"kind":"point","x":1,"y":1},
                        "verify_template":null,
                        "unguarded_trusted_coordinate":true,
                        "consumes":[],
                        "produces":[]
                    }]
                }"#,
            ),
            ("resources/operations/task/assets/HOME.png", scene),
            // Workflow #396 REC-7: the one-color template is flat (its flat-field score is 1000
            // milli), so only a threshold of 0, a target that always passes, is admitted.
            (
                "resources/recognition/fixture-game-a.s1.pack.json",
                br#"{
                    "schema_version":"0.3",
                    "game":"fixture-game-a",
                    "server":"s1",
                    "coordinate_space":{"width":16,"height":9},
                    "defaults":{"template_threshold":0.9,"color_max_distance":20.0},
                    "targets":[{
                        "type":"template",
                        "id":"page/home",
                        "template_path":"operations/task/assets/HOME.png",
                        "region":{"x":0,"y":0,"width":2,"height":2},
                        "threshold":0.0
                    }]
                }"#,
            ),
            (
                "resources/recognition/fixture-game-a.s1.pages.json",
                br#"{"schema_version":"0.3","pages":[{"id":"fixture-game-a/home","required":["page/home"],"optional":[],"forbidden":[]}]}"#,
            ),
        ],
    );
}

fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
    let file = File::create(path).expect("zip file");
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, content) in files {
        zip.start_file(*name, options).expect("zip entry");
        zip.write_all(content).expect("zip content");
    }
    zip.finish().expect("finish zip");
}

fn write_fake_adb(root: &Path, scene: &Path, case: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let path = root.join(format!("fake-adb-{case}.cmd"));
        let scene = scene.display().to_string();
        let script = format!(
            "@echo off\r\nset args=%*\r\necho %args% | findstr /C:\"connect \" >nul && (echo connected& exit /b 0)\r\necho %args% | findstr /C:\"get-state\" >nul && (echo device& exit /b 0)\r\necho %args% | findstr /C:\"exec-out screencap -p\" >nul && (type \"{scene}\"& exit /b 0)\r\necho %args% | findstr /C:\"shell wm size\" >nul && (echo Physical size: 1x1& exit /b 0)\r\nexit /b 1\r\n"
        );
        fs::write(&path, script).expect("fake adb");
        path
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = root.join(format!("fake-adb-{case}"));
        let scene = scene.display().to_string();
        let script = format!(
            "#!/bin/sh\ncase \"$*\" in\n  *\"connect \"*) echo connected ;;\n  *\"get-state\"*) echo device ;;\n  *\"exec-out screencap -p\"*) cat \"{scene}\" ;;\n  *\"shell wm size\"*) echo 'Physical size: 1x1' ;;\n  *) exit 1 ;;\nesac\n"
        );
        fs::write(&path, script).expect("fake adb");
        let mut permissions = fs::metadata(&path)
            .expect("fake adb metadata")
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&path, permissions).expect("fake adb permissions");
        path
    }
}

fn encode_png(width: u32, height: u32, color: [u8; 3]) -> Vec<u8> {
    let mut scanlines = Vec::with_capacity((width * height * 3 + height) as usize);
    for _ in 0..height {
        scanlines.extend_from_slice(&[0]);
        for _ in 0..width {
            scanlines.extend_from_slice(&color);
        }
    }

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    write_chunk(&mut png, b"IHDR", &ihdr);

    let mut zlib = vec![0x78, 0x01];
    write_uncompressed_deflate(&mut zlib, &scanlines);
    zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());
    write_chunk(&mut png, b"IDAT", &zlib);
    write_chunk(&mut png, b"IEND", &[]);
    png
}

fn write_uncompressed_deflate(out: &mut Vec<u8>, data: &[u8]) {
    for (index, chunk) in data.chunks(65_535).enumerate() {
        let is_last = index == data.len().div_ceil(65_535) - 1;
        out.push(u8::from(is_last));
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(kind.len() + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut a = 1_u32;
    let mut b = 0_u32;
    for byte in data {
        a = (a + u32::from(*byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
