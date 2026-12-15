// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #434 LAB-7: what actingctl's retired gates held of the request a core row sends, held
//! here on the row the Lab's command line and its MCP server both answer (`core_ops::answer`), on
//! a kept connection to the runtime client's scripted Runtime (`test_support`) in a temporary state
//! root. No device, no clock, no sleep.
//!
//! - `lab7_a_pause_out_of_its_bounds_or_of_an_empty_instance_sends_no_pause` (what
//!   `cli_grammar::gate_a_usage_error_of_these_subcommands_is_reported_before_any_connection` and
//!   `gate_an_empty_instance_alias_is_a_usage_error_not_a_global_scope` held): a drain below
//!   1000 ms or above 3 600 000 ms is `actingctl_usage_invalid` naming `--drain`, `out_of_range`,
//!   with both bounds, and a reason that is no pause reason (a capital, 65 bytes) the same naming
//!   `--reason`, `not_recognised`, each with nothing sent; an empty instance is read as a selector
//!   and refused `instance_unknown` after one status read, never a pause of every instance; the one
//!   pause sent is the one whose drain is the upper bound itself.
//! - `lab7_run_start_sends_the_longest_deadline_and_the_recovery_package_by_its_path` (what
//!   `task_run_request_uses_maximum_bounded_response_deadline` and
//!   `task_run_request_preserves_the_typed_recovery_identity` held): `run start` without
//!   `--deadline` sends the contained run with the longest response deadline the contract takes,
//!   its package and its recovery package by their paths as the file system makes them absolute.
//! - `lab7_an_emulator_wait_that_ends_first_is_command_wait_expired_and_the_control_goes_on`
//!   (what actingctl's `emulator_wait` gate of an emulator wait that ends first held): `emu start`
//!   with a wait of 0 ms, whose control the scripted Runtime answers
//!   only once the line is out, answers `command_wait_expired` with exit 1, `state` `in_progress`
//!   and the control's correlation id; the control was sent once and is answered afterwards.

use crate::core_ops::{self, Caller, Place};
use crate::events::CursorBinding;
use crate::front::{self, Connection};
use crate::table::operation_table;
use actingcommand_contract::{
    ContainedTaskRecoveryBinding, ContainedTaskRequest, IdentifierIssuer,
    MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, OwnerEpoch,
    RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection, RuntimeInstanceStatus,
    RuntimeOperation, RuntimeReceiptState, RuntimeRequest, RuntimeResult,
};
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedGate, ScriptedRuntime,
};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// The one instance the scripted status lists.
const ALIAS: &str = "neutral.instance";

/// The Runtime's status in `owner_epoch`, listing [`ALIAS`] alone.
fn status_of_one(owner_epoch: OwnerEpoch) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send {
    move |request| {
        assert!(
            matches!(request.operation(), RuntimeOperation::Status { .. }),
            "a status read, not {:?}",
            request.operation()
        );
        let instance_id = *IdentifierIssuer::new()
            .expect("identifier issuer")
            .mint_instance_id()
            .expect("an instance id")
            .transport();
        let instance =
            RuntimeInstanceStatus::new(ALIAS, instance_id, false, 0, false, false, false)
                .expect("an instance's status");
        let status = RuntimeControlPlaneStatus::new(owner_epoch, vec![instance])
            .expect("the scripted status");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// A refusal of the Runtime: denied, `lease_busy`.
fn denied(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false).receipt_outcome(None, None),
    )
}

/// The line and the exit code of the row `name` with `params`, served on the kept connection
/// `client` to the Runtime of `state_root`, as the command line's code serves it (no budget).
fn row_line(client: &RuntimeClient, state_root: &Path, name: &str, params: Value) -> (Value, u8) {
    let table = operation_table().unwrap_or_else(|outcome| panic!("the table reads: {outcome}"));
    let operation = table
        .operation(name)
        .unwrap_or_else(|| panic!("the table has the row {name}"));
    let Value::Object(params) = params else {
        panic!("parameters are an object");
    };
    let place = || Place {
        state_root: Ok(state_root.to_path_buf()),
        root: None,
    };
    let caller = Caller {
        place: &place,
        unlocated: "the state root is not located",
        connection: Connection::Kept(client),
        budget: None,
        cursor: CursorBinding::fresh(),
    };
    let exit = core_ops::answer(operation, &params, &caller);
    let line = exit
        .line
        .unwrap_or_else(|error| panic!("{name}: the line does not encode: {error}"));
    (line, exit.code)
}

/// The code, `argument` and `argument_problem` of a refused line, which exits 1.
#[track_caller]
fn refusal(answered: &(Value, u8)) -> (Value, Value, Value) {
    let (line, code) = answered;
    assert_eq!(*code, 1, "{line}");
    let outcome = &line["outcome"];
    (
        outcome["code"].clone(),
        outcome["values"]["argument"].clone(),
        outcome["values"]["argument_problem"].clone(),
    )
}

#[test]
fn lab7_a_pause_out_of_its_bounds_or_of_an_empty_instance_sends_no_pause() {
    let root = TempDir::new().expect("tempdir");
    let runtime = ScriptedRuntime::start(root.path(), |owner_epoch| {
        vec![
            ScriptedConnection::new()
                // The empty instance: one status read, and no pause.
                .request(status_of_one(owner_epoch))
                // The one pause sent: its drain the upper bound itself.
                .request(|request| {
                    assert!(
                        matches!(
                            request.operation(),
                            RuntimeOperation::PauseScheduling { drain_timeout_ms, .. }
                                if *drain_timeout_ms == MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS
                        ),
                        "the one pause sent is the one at the upper bound: {:?}",
                        request.operation()
                    );
                    denied(request)
                }),
        ]
    });
    let client = RuntimeClient::connect(front::client_config(root.path()))
        .expect("connect to the scripted Runtime");
    let pause = |params: Value| row_line(&client, root.path(), "pause", params);

    // The drain: 1000 ms to 3 600 000 ms, both bounds named.
    for drain in ["999ms", "0s", "3600001ms", "61m"] {
        let answered = pause(json!({"reason": "maintenance", "drain": drain}));
        assert_eq!(
            refusal(&answered),
            (
                json!("actingctl_usage_invalid"),
                json!("--drain"),
                json!("out_of_range")
            ),
            "{drain}"
        );
        let values = &answered.0["outcome"]["values"];
        assert_eq!(
            (&values["range_min"], &values["range_max"]),
            (
                &json!(MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS),
                &json!(MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS)
            ),
            "{drain}: {}",
            answered.0
        );
    }
    // The reason: a pause reason, 1 to 64 bytes of [a-z0-9_.-].
    let long = "r".repeat(65);
    for reason in ["Operator", long.as_str()] {
        assert_eq!(
            refusal(&pause(json!({"reason": reason, "drain": "60s"}))),
            (
                json!("actingctl_usage_invalid"),
                json!("--reason"),
                json!("not_recognised")
            ),
            "{reason}"
        );
    }
    // An empty instance names no instance: refused, never the global scope.
    let (line, code) = pause(json!({"instance": "", "reason": "maintenance", "drain": "60s"}));
    assert_eq!(code, 1, "{line}");
    assert_eq!(line["outcome"]["code"], json!("instance_unknown"), "{line}");
    // The upper bound itself is taken: the pause is sent (and the scripted Runtime refuses it).
    let (line, code) = pause(json!({"reason": "maintenance", "drain": "3600000ms"}));
    assert_ne!(code, 0, "{line}");
    assert_ne!(
        line["outcome"]["code"],
        json!("actingctl_usage_invalid"),
        "{line}"
    );

    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let operations = record.connections[0]
        .requests
        .iter()
        .map(|request| match request.operation() {
            RuntimeOperation::Status { .. } => "status",
            RuntimeOperation::PauseScheduling { .. } => "pause",
            _ => "other",
        })
        .collect::<Vec<_>>();
    assert_eq!(
        operations,
        ["other", "other", "status", "pause"],
        "the handshake's Health and BindChannel, the empty instance's status read and the one \
         pause at the bound; nothing for the refused ones"
    );
}

#[test]
fn lab7_run_start_sends_the_longest_deadline_and_the_recovery_package_by_its_path() {
    let root = TempDir::new().expect("tempdir");
    let files = TempDir::new().expect("tempdir");
    let package = files.path().join("neutral-package.zip");
    let recovery = files.path().join("neutral-recovery.zip");
    for path in [&package, &recovery] {
        fs::write(path, b"{}").expect("write a made-up package");
    }
    // The paths as the row sends them: made absolute by the file system.
    let absolute = |path: &Path| {
        fs::canonicalize(path)
            .expect("the made-up package's path")
            .display()
            .to_string()
    };
    let (sent_package, sent_recovery) = (absolute(package.as_path()), absolute(recovery.as_path()));
    let runtime = ScriptedRuntime::start(root.path(), move |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_of_one(owner_epoch))
                .request(move |request| {
                    let RuntimeOperation::RunContainedTask {
                        instance_alias,
                        request: run,
                        ..
                    } = request.operation()
                    else {
                        panic!("the run, not {:?}", request.operation());
                    };
                    assert_eq!(instance_alias.as_str(), ALIAS);
                    assert_eq!(
                        run.response_deadline_ms(),
                        ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS,
                        "without --deadline, the longest the contract takes"
                    );
                    assert_eq!(run.package_path(), sent_package);
                    assert_eq!(
                        run.recovery()
                            .map(ContainedTaskRecoveryBinding::package_path),
                        Some(sent_recovery.as_str()),
                        "the recovery package, typed, by its path"
                    );
                    denied(request)
                })
                .ledger(Vec::new()),
        ]
    });
    let client = RuntimeClient::connect(front::client_config(root.path()))
        .expect("connect to the scripted Runtime");
    let (line, code) = row_line(
        &client,
        root.path(),
        "run start",
        json!({
            "instance": ALIAS,
            "package": package.display().to_string(),
            "recovery": recovery.display().to_string(),
        }),
    );
    assert_ne!(code, 0, "the scripted Runtime refuses the run: {line}");
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(
        record.connections[0]
            .count(|operation| matches!(operation, RuntimeOperation::RunContainedTask { .. })),
        1,
        "the run sent once"
    );
}

#[test]
fn lab7_an_emulator_wait_that_ends_first_is_command_wait_expired_and_the_control_goes_on() {
    let root = TempDir::new().expect("tempdir");
    // The control's answer comes only once the line is out.
    let answer = ScriptedGate::new();
    let runtime = ScriptedRuntime::start(root.path(), |owner_epoch| {
        let answer = answer.clone();
        vec![
            ScriptedConnection::new()
                .request(status_of_one(owner_epoch))
                .request(move |request| {
                    assert!(
                        matches!(
                            request.operation(),
                            RuntimeOperation::ControlEmulatorInstance { .. }
                        ),
                        "the emulator's control, not {:?}",
                        request.operation()
                    );
                    denied(request).after(&answer)
                }),
        ]
    });
    let client = RuntimeClient::connect(front::client_config(root.path()))
        .expect("connect to the scripted Runtime");
    let (line, code) = row_line(
        &client,
        root.path(),
        "emu start",
        json!({"instance": ALIAS, "wait": "0ms"}),
    );
    assert_eq!(code, 1, "{line}");
    assert_eq!(
        line["outcome"]["code"],
        json!("command_wait_expired"),
        "{line}"
    );
    assert_eq!(line["state"], json!("in_progress"), "{line}");
    assert!(line["correlation_id"].is_string(), "{line}");
    assert_eq!(line.get("request_id"), None, "{line}");

    // The control goes on: answered now, on the connection it was sent on.
    answer.open();
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(
        record.connections[0].count(|operation| matches!(
            operation,
            RuntimeOperation::ControlEmulatorInstance { .. }
        )),
        1,
        "the control sent once"
    );
}
