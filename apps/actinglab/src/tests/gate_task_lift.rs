// SPDX-License-Identifier: AGPL-3.0-only

// A pause lifted by hand (0.12.183; the coordinator's rulings of 12-20 on lifting a pause by hand,
// items 2 to 5 and 10; contracts/lab-two-entries.md §9.3, "Lifting a pause by hand"): the core row
// `task lift`, served by the CLI module's code (`lab_ops::core_ops`) on the runtime client's
// scripted Runtime (loopback, a temporary state root), from a made-up install root whose
// `runtime\BUILD-MANIFEST.json` declares the Runtime's `runtime-client` revisions. Every request
// frame of every connection is written down in order. No device, no clock read, no sleep; a
// made-up alias and task.
// - t1: from a root declaring 36, `task lift <instance> <task>` sends one status read, then one
//   `LiftTaskPause` naming the alias, the task, no dispatch and the word `checked`, and answers the
//   Runtime's lift beside `request_lift_task_pause_completed`; `--decision` and `--reason` are sent
//   as given.
// - t2: a word of no list or no text is refused before the Runtime is reached (no connection), and
//   the command line refuses a word of no list; the row's tool is `ac_task_lift`.
// - t3: from a root whose manifest declares 35, one with no manifest, one whose manifest is no JSON
//   and no root at all, the row is refused `runtime_operation_unsupported` (`task_pause_lift`)
//   before any connection.
// - t4: the Runtime's refusal (`policy_task_pause_not_held`) fails the row with its code, exit 1,
//   after the one request.

use super::*;
use crate::cli_module::{self, words};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    OwnerEpoch, RuntimeControlPlaneStatus, RuntimeErrorCode, RuntimeErrorProjection,
    RuntimeInstanceStatus, RuntimeOperation, RuntimeReceiptState, RuntimeRequest, RuntimeResult,
    RuntimeStateSource, TaskPauseLift, TaskPauseLiftReason,
};
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{Connection, Front};
use actingcommand_lab_ops::initiator::Initiator;
use actingcommand_lab_ops::table::Operation;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};
use serde_json::{Map, Value, json};

const A: &str = "neutral.a";
const TASK: &str = "neutral.task";
const DECISION: &str = "decision-neutral-1";
const NOW: u64 = 1_700_000_000_000;
/// The requests of every connection's handshake, and the others as the wire spells them.
const HANDSHAKE: [&str; 2] = ["health", "bind_channel"];
const STATUS: &str = "status";
const LIFT: &str = "lift_task_pause";
/// The schema of a component interface declaration.
const SCHEMA: &str = "actingcommand.component-interfaces.v1";

/// The application's status, with a made-up registry id.
fn status_of_a() -> RuntimeInstanceStatus {
    let id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    RuntimeInstanceStatus::new(A, id, false, 0, false, false, false).expect("instance status")
}

/// The answer to a `Status`: the application in `owner_epoch`.
fn status_at(
    owner_epoch: OwnerEpoch,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let status = RuntimeControlPlaneStatus::new(owner_epoch, vec![status_of_a()])
            .expect("scripted status")
            .with_source(RuntimeStateSource {
                instance_facts: None,
                runtime_facts: None,
                ledger_committed_head: 1,
                sampled_started_at_unix_ms: NOW,
                sampled_completed_at_unix_ms: NOW,
            })
            .expect("the status's sample");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// The Runtime's lift of the pause by `DECISION`, with `reason`.
fn the_lift(reason: TaskPauseLiftReason) -> TaskPauseLift {
    TaskPauseLift {
        instance_alias: A.to_owned(),
        task_id: TASK.to_owned(),
        decision_id: DECISION.to_owned(),
        pause_cause: "unrecorded_screen".to_owned(),
        failure_code: None,
        lift_reason: reason,
        recorded: true,
    }
}

/// A completed `LiftTaskPause` answered `lifted`.
fn lift_completed(
    lifted: TaskPauseLift,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        assert!(
            matches!(request.operation(), RuntimeOperation::LiftTaskPause { .. }),
            "a LiftTaskPause: {:?}",
            request.operation()
        );
        ScriptedAnswer::completed(request, RuntimeResult::TaskPauseLifted { lifted })
    }
}

/// The Runtime's refusal of a request with its own `code` (Denied, `invalid_request`).
fn denied(code: &'static str) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        ScriptedAnswer::failed(
            request,
            RuntimeReceiptState::Denied,
            RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false)
                .with_receipt_values(Outcome::relayed(code)),
        )
    }
}

/// A program root below `base` whose `runtime\BUILD-MANIFEST.json` is `manifest` (none when
/// `None`).
fn program_root(base: &Path, name: &str, manifest: Option<&[u8]>) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("runtime")).expect("the runtime folder");
    if let Some(bytes) = manifest {
        fs::write(root.join("runtime").join("BUILD-MANIFEST.json"), bytes).expect("a manifest");
    }
    root
}

/// A manifest that declares `runtime-client` [18, `max`].
fn declaring(max: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "interfaces": {
            "schema_version": SCHEMA,
            "speaks": {"runtime-client": [18, max]},
        },
    }))
    .expect("a manifest")
}

/// A temporary state root the CLI module's code reaches, and the guard of its variable.
fn state_root() -> (TempDir, PathBuf, RuntimeStateEnvGuard) {
    let temp = TempDir::new().expect("tempdir");
    let state = temp.path().join("state");
    fs::create_dir_all(&state).expect("the state root");
    let guard = use_runtime_state_root(&state);
    (temp, state, guard)
}

/// The line the row `operation` answers for `params`, served as the CLI module serves it on a
/// connection of its own, from the install root `root` and the state root `state`; and its exit
/// code.
fn served_from(
    root: Option<&Path>,
    state: &Path,
    operation: &Operation,
    params: &Map<String, Value>,
) -> (u8, Value) {
    let place = || Place {
        state_root: Ok(state.to_path_buf()),
        root: root.map(Path::to_path_buf),
    };
    let exit = core_ops::answer(
        operation,
        params,
        &Caller {
            place: &place,
            unlocated: "no state root",
            connection: Connection::Connect(Front::Actinglab(Initiator::LabCli)),
            budget: None,
            cursor: CursorBinding::fresh(),
        },
    );
    let line = exit.line.expect("the row's line");
    (exit.code, line)
}

/// The line the command line `line_words` answers from `root` and `state`, and its exit code.
fn answered_from(root: Option<&Path>, state: &Path, line_words: &[&str]) -> (u8, Value) {
    let table = cli_module::table().expect("the operation table");
    let line = line_words
        .iter()
        .map(|word| (*word).to_owned())
        .collect::<Vec<_>>();
    let call = words::parse(table, &line)
        .unwrap_or_else(|outcome| panic!("{line:?} is read: {outcome:?}"));
    let operation = table.operation(&call.name).expect("the call's row");
    served_from(root, state, operation, &call.params)
}

/// The row `task lift` of the operation table.
fn row() -> &'static Operation {
    cli_module::table()
        .expect("the operation table")
        .operation("task lift")
        .expect("the row task lift")
}

/// The operation of each request a connection received, as the wire spells it.
fn operations(record: &ScriptedConnectionRecord) -> Vec<String> {
    record
        .requests
        .iter()
        .map(|request| {
            json!(request.operation())["operation"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The handshake, then `then`.
fn wire(then: &[&str]) -> Vec<String> {
    HANDSHAKE
        .iter()
        .chain(then)
        .map(|operation| (*operation).to_owned())
        .collect()
}

/// Every `LiftTaskPause` a connection received: its application, task, dispatch and word.
fn lifts_asked(
    record: &ScriptedConnectionRecord,
) -> Vec<(String, String, Option<String>, TaskPauseLiftReason)> {
    record
        .requests
        .iter()
        .filter_map(|request| match request.operation() {
            RuntimeOperation::LiftTaskPause {
                instance_alias,
                task_id,
                decision_id,
                reason,
            } => Some((
                instance_alias.clone(),
                task_id.clone(),
                decision_id.clone(),
                *reason,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn task_lift_t1_the_row_sends_one_lift_and_answers_the_runtimes() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(36)));
    let runtime = ScriptedRuntime::start(&state, |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch))
                .request(lift_completed(the_lift(TaskPauseLiftReason::Checked))),
            ScriptedConnection::new()
                .request(status_at(epoch))
                .request(lift_completed(the_lift(
                    TaskPauseLiftReason::PersonDealtWith,
                ))),
        ]
    });

    let (code, lifted) = answered_from(Some(&root), &state, &["task", "lift", A, TASK]);
    let (named_code, named) = answered_from(
        Some(&root),
        &state,
        &[
            "task",
            "lift",
            A,
            TASK,
            "--decision",
            DECISION,
            "--reason",
            "person_dealt_with",
        ],
    );
    let record = runtime.finish();

    assert_eq!(code, 0, "{lifted}");
    assert_eq!(
        lifted["outcome"]["code"], "request_lift_task_pause_completed",
        "{lifted}"
    );
    assert_eq!(lifted["instance_alias"], A, "{lifted}");
    assert_eq!(lifted["task_id"], TASK, "{lifted}");
    assert_eq!(lifted["decision_id"], DECISION, "{lifted}");
    assert_eq!(lifted["pause_cause"], "unrecorded_screen", "{lifted}");
    assert_eq!(lifted["lift_reason"], "checked", "{lifted}");
    assert_eq!(lifted["recorded"], true, "{lifted}");
    assert_eq!(named_code, 0, "{named}");
    assert_eq!(named["lift_reason"], "person_dealt_with", "{named}");

    assert!(record.unscripted.is_empty(), "a connection beyond the two");
    let [plain, given] = &record.connections[..] else {
        panic!("two connections");
    };
    for connection in [plain, given] {
        assert_eq!(operations(connection), wire(&[STATUS, LIFT]));
    }
    assert_eq!(
        lifts_asked(plain),
        [(
            A.to_owned(),
            TASK.to_owned(),
            None,
            TaskPauseLiftReason::Checked
        )],
        "the word is checked when none is given"
    );
    assert_eq!(
        lifts_asked(given),
        [(
            A.to_owned(),
            TASK.to_owned(),
            Some(DECISION.to_owned()),
            TaskPauseLiftReason::PersonDealtWith
        )]
    );
}

#[test]
fn task_lift_t2_a_word_of_no_list_is_refused_before_the_runtime() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(36)));
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    for (reason, problem) in [
        (json!("looked"), "not_recognised"),
        (json!(""), "not_recognised"),
        (json!(5), "wrong_type"),
    ] {
        let Value::Object(params) = json!({"instance": A, "task": TASK, "reason": reason.clone()})
        else {
            panic!("an object");
        };
        let (code, refused) = served_from(Some(&root), &state, row(), &params);
        assert_eq!(code, 1, "{reason}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "actingctl_usage_invalid",
            "{reason}: {refused}"
        );
        assert_eq!(outcome["values"]["argument"], "--reason", "{refused}");
        assert_eq!(
            outcome["values"]["argument_problem"], problem,
            "{reason}: {refused}"
        );
    }
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "refused before the Runtime is reached"
    );

    let table = cli_module::table().expect("the operation table");
    let line = ["task", "lift", A, TASK, "--reason", "looked"]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    assert!(words::parse(table, &line).is_err(), "{line:?}");
    assert_eq!(row().mcp_tool(), "ac_task_lift");
}

#[test]
fn task_lift_t3_a_runtime_that_does_not_serve_it_is_refused_before_anything_is_sent() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let old = program_root(temp.path(), "declares-35", Some(&declaring(35)));
    let bare = program_root(temp.path(), "no-manifest", None);
    let unreadable = program_root(temp.path(), "no-json", Some(b"{not json"));
    // A Runtime that expects no connection: one made is recorded as unscripted.
    let runtime = ScriptedRuntime::start(&state, |_| Vec::new());
    let cases = [
        ("a manifest declaring 35", Some(old.as_path()), None),
        ("no manifest", Some(bare.as_path()), None),
        (
            "a manifest that is no JSON",
            Some(unreadable.as_path()),
            Some("install_build_manifest_unreadable"),
        ),
        ("no install root", None, Some("install_root_unresolved")),
    ];
    for (case, root, cause) in cases {
        let (code, refused) = answered_from(root, &state, &["task", "lift", A, TASK]);
        assert_eq!(code, 1, "{case}: {refused}");
        let outcome = &refused["outcome"];
        assert_eq!(
            outcome["code"], "runtime_operation_unsupported",
            "{case}: {refused}"
        );
        assert_eq!(
            outcome["values"]["operation"], "task_pause_lift",
            "{case}: {refused}"
        );
        match cause {
            Some(cause) => assert_eq!(outcome["causes"][0]["code"], cause, "{case}: {refused}"),
            None => assert!(outcome.get("causes").is_none(), "{case}: {refused}"),
        }
    }
    let record = runtime.finish();
    assert!(
        record.connections.is_empty() && record.unscripted.is_empty(),
        "refused before anything is sent"
    );
}

#[test]
fn task_lift_t4_the_runtimes_refusal_fails_the_row_with_its_code() {
    let _guard = env_lock();
    let (temp, state, _state_root) = state_root();
    let root = program_root(temp.path(), "install", Some(&declaring(36)));
    let runtime = ScriptedRuntime::start(&state, |epoch| {
        vec![
            ScriptedConnection::new()
                .request(status_at(epoch))
                .request(denied("policy_task_pause_not_held")),
        ]
    });

    let (code, refused) = answered_from(Some(&root), &state, &["task", "lift", A, TASK]);
    let record = runtime.finish();

    assert_eq!(code, 1, "{refused}");
    assert_eq!(
        refused["outcome"]["code"], "policy_task_pause_not_held",
        "the Runtime's code: {refused}"
    );
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    let [connection] = &record.connections[..] else {
        panic!("one connection");
    };
    assert_eq!(operations(connection), wire(&[STATUS, LIFT]));
}
