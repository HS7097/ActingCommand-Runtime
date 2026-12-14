// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 T (0.12.110; contracts/runtime-interface.md, "The prerequisite paths of a contained
// run"): the row `run start` takes `--prerequisite <package_id>=<path>`, repeatable, and sends each
// in the run's request (`ContainedTaskRequest.prerequisite_paths`, `runtime-client` 17), its path
// made absolute as the package's is. Each test drives the runtime client's scripted Runtime on
// loopback in a temporary state root, one connection per line as the CLI module connects, and
// writes down every frame of every connection in the order the product sends them:
// - `t_run_start_sends_each_prerequisite_by_its_resolved_path`: a line with two prerequisites sends
//   the status read and the run, whose request names both, in the order given, each with its path
//   resolved as the package's is; a line without `--prerequisite` sends a request without the
//   member, as before.
// - `t_a_repeated_id_and_a_word_without_an_id_or_a_path_are_refused_before_any_read`: an id given
//   twice is `repeated`, a word without an id or without a path `not_recognised`, each
//   `actingctl_usage_invalid` naming `--prerequisite` after the handshake and before any read: no
//   status read and no run.
// No device, no clock read, no sleep: a temporary state root and made-up package directories.

use super::*;
use crate::cli_module;
use actingcommand_contract::{
    ContainedTaskPrerequisitePath, ContainedTaskRequest, OwnerEpoch, RuntimeControlPlaneStatus,
    RuntimeErrorCode, RuntimeErrorProjection, RuntimeInstanceStatus, RuntimeOperation,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult,
};
use actingcommand_lab_ops::cli_line::Exit;
use actingcommand_lab_ops::codes::ArgumentProblem;
use actingcommand_lab_ops::initiator::ENVIRONMENT_VARIABLE;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedConnectionRecord, ScriptedRuntime,
};

/// The scripted Runtime's one instance.
const ALIAS: &str = "neutral.prerequisites";
/// The requests of every connection's handshake.
const HANDSHAKE: [&str; 2] = ["health", "bind_channel"];

fn words_of(line: &[&str]) -> Vec<String> {
    line.iter().map(|word| (*word).to_owned()).collect()
}

/// The operation of each request a connection received.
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
fn frames(then: &[&str]) -> Vec<String> {
    HANDSHAKE
        .iter()
        .chain(then)
        .map(|operation| (*operation).to_owned())
        .collect()
}

/// The scripted status: the one instance [`ALIAS`].
fn status(
    owner_epoch: OwnerEpoch,
    instance_id: InstanceId,
) -> impl FnOnce(&RuntimeRequest) -> ScriptedAnswer + Send + 'static {
    move |request| {
        let instance =
            RuntimeInstanceStatus::new(ALIAS, instance_id, false, 0, false, false, false)
                .expect("instance status");
        let status =
            RuntimeControlPlaneStatus::new(owner_epoch, vec![instance]).expect("scripted status");
        ScriptedAnswer::completed(request, RuntimeResult::Status { status })
    }
}

/// A refusal of the Runtime: denied, `lease_busy`; the run is not what these tests are about.
fn denied(request: &RuntimeRequest) -> ScriptedAnswer {
    ScriptedAnswer::failed(
        request,
        RuntimeReceiptState::Denied,
        RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false).receipt_outcome(None, None),
    )
}

/// The run's request as the connection `record` received it.
fn run_request(record: &ScriptedConnectionRecord) -> ContainedTaskRequest {
    record
        .requests
        .iter()
        .find_map(|sent| match sent.operation() {
            RuntimeOperation::RunContainedTask { request, .. } => Some(request.clone()),
            _ => None,
        })
        .expect("the run's request")
}

/// The line `exit` printed.
fn line_of(exit: &Exit) -> Value {
    exit.line.clone().expect("a JSON line")
}

/// A directory the CLI module can resolve (it reads nothing of it), `name` in `temp`; its path.
fn directory_in(temp: &TempDir, name: &str) -> String {
    let directory = temp.path().join("packs").join(name);
    fs::create_dir_all(&directory).unwrap();
    directory.to_str().expect("a UTF-8 path").to_owned()
}

/// `path` resolved as the CLI module resolves a package's path.
fn resolved(path: &str) -> String {
    fs::canonicalize(path).unwrap().display().to_string()
}

#[test]
fn t_run_start_sends_each_prerequisite_by_its_resolved_path() {
    let _guard = env_lock();
    unsafe {
        env::remove_var(ENVIRONMENT_VARIABLE);
    }
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("instance id")
        .transport();
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    let package = directory_in(&temp, "neutral.main");
    let lead = directory_in(&temp, "neutral.lead");
    let first = directory_in(&temp, "neutral.first");
    let runtime = ScriptedRuntime::start(&state, |owner_epoch| {
        vec![
            ScriptedConnection::new()
                .request(status(owner_epoch, instance_id))
                .request(denied),
            ScriptedConnection::new()
                .request(status(owner_epoch, instance_id))
                .request(denied),
        ]
    });
    let _state_root = use_runtime_state_root(&state);

    let lead_word = format!("neutral.lead={lead}");
    let first_word = format!("neutral.first={first}");
    let with = cli_module::run_line(&words_of(&[
        "run",
        "start",
        ALIAS,
        package.as_str(),
        "--prerequisite",
        lead_word.as_str(),
        "--prerequisite",
        first_word.as_str(),
    ]));
    let without = cli_module::run_line(&words_of(&["run", "start", ALIAS, package.as_str()]));
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{record:?}");
    assert_eq!(record.connections.len(), 2, "{record:?}");
    for connection in &record.connections {
        assert_eq!(
            operations(connection),
            frames(&["status", "run_contained_task"])
        );
    }

    // Both, in the order given, each by its path resolved as the package's is.
    let sent = run_request(&record.connections[0]);
    assert_eq!(sent.package_path(), resolved(&package));
    assert_eq!(
        sent.prerequisite_paths(),
        [
            ContainedTaskPrerequisitePath::new("neutral.lead", resolved(&lead)).unwrap(),
            ContainedTaskPrerequisitePath::new("neutral.first", resolved(&first)).unwrap(),
        ]
        .as_slice()
    );
    assert_eq!(line_of(&with)["outcome"]["code"], "lease_busy");
    assert_ne!(with.code, 0);

    // Without `--prerequisite` the request names no `prerequisite_paths`, as before.
    let sent = run_request(&record.connections[1]);
    assert!(sent.prerequisite_paths().is_empty());
    assert!(json!(sent).get("prerequisite_paths").is_none());
    assert_eq!(line_of(&without)["outcome"]["code"], "lease_busy");
}

#[test]
fn t_a_repeated_id_and_a_word_without_an_id_or_a_path_are_refused_before_any_read() {
    let _guard = env_lock();
    unsafe {
        env::remove_var(ENVIRONMENT_VARIABLE);
    }
    let temp = TempDir::new().unwrap();
    let state = temp.path().join("state");
    fs::create_dir_all(&state).unwrap();
    let package = directory_in(&temp, "neutral.main");
    let lead = directory_in(&temp, "neutral.lead");
    let lead_word = format!("neutral.lead={lead}");
    let without_id = format!("={lead}");
    let cases: [(Vec<&str>, ArgumentProblem); 3] = [
        (
            vec![lead_word.as_str(), lead_word.as_str()],
            ArgumentProblem::Repeated,
        ),
        (vec![without_id.as_str()], ArgumentProblem::NotRecognised),
        (vec!["neutral.lead="], ArgumentProblem::NotRecognised),
    ];
    let runtime = ScriptedRuntime::start(&state, |_| {
        vec![
            ScriptedConnection::new(),
            ScriptedConnection::new(),
            ScriptedConnection::new(),
        ]
    });
    let _state_root = use_runtime_state_root(&state);

    let mut printed = Vec::new();
    for (words, _) in &cases {
        let mut line = vec!["run", "start", ALIAS, package.as_str()];
        for word in words {
            line.extend(["--prerequisite", *word]);
        }
        printed.push(cli_module::run_line(&words_of(&line)));
    }
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "{record:?}");
    assert_eq!(record.connections.len(), cases.len(), "{record:?}");

    for ((words, problem), (exit, connection)) in
        cases.iter().zip(printed.iter().zip(&record.connections))
    {
        // Refused after the handshake, before the status read and the run.
        assert_eq!(operations(connection), frames(&[]), "{words:?}");
        let line = line_of(exit);
        assert_ne!(exit.code, 0, "{words:?}: {line}");
        assert_eq!(
            line["outcome"]["code"], "actingctl_usage_invalid",
            "{words:?}: {line}"
        );
        assert_eq!(
            line["outcome"]["values"]["argument"], "--prerequisite",
            "{words:?}: {line}"
        );
        assert_eq!(
            line["outcome"]["values"]["argument_problem"],
            problem.as_str(),
            "{words:?}: {line}"
        );
    }
}
