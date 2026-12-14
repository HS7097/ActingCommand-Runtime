// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #482 T (0.12.110; contracts/runtime-interface.md, "The prerequisite paths of a contained
// run"; `runtime-client` 17): a direct run's request may give, by package id, the path a declared
// layer of its prerequisite chain is read at (`ContainedTaskRequest.prerequisite_paths`). That
// layer is read there in place of the standard-pack registry's entry, every other layer is the
// registry's, and a scheduled run never reads the member.
//
// The direct runs use the shared fixture EXEC-I6 (`tests/support/exec_i6.rs`): `linear_steps`
// packages of the game `neutral`, one click from `home` (a red first pixel) to `list` (blue). The
// screen is red until the first input and blue after it, so a run's own entry matches at once, its
// prerequisite layers are admitted in its preparation and none of them runs. The packages given by
// path sit in a checkout's `packs/<id>`, outside the registry.
// - `t_the_layer_given_by_path_is_read_there_and_the_next_one_from_the_registry`: `root` declares
//   `first`, which declares `second`; the registry lists `second` alone. Given `first`'s path the
//   run completes; given the path of another `first`, which declares `third`, which the registry
//   does not list, the run is Denied `contained_task_prerequisite_unbound` (`not_listed`).
// - `t_a_given_path_stands_in_for_the_registry_entry_and_must_hold_that_package`: the registry's
//   directory of `lead` holds a package that declares another id. Given the path of `lead` the run
//   completes; given a path whose package declares another id it is Denied
//   `contained_task_prerequisite_mismatch`, nothing pressed.
// - `t_three_layers_given_by_path_run_and_a_fourth_is_still_refused`: without a standard-pack root,
//   a chain of three declared layers each given by path completes; a chain of four, each given by
//   path, is Denied `contained_task_prerequisite_depth_exceeded`.
// - `t_a_path_no_declared_layer_takes_is_refused`: a path of an id the chain does not declare, an
//   id given twice, and a path given to a package that declares no prerequisite are each Denied
//   `contained_task_prerequisite_path_unused` with that `package_id`, nothing pressed.
// - `t_a_scheduled_run_never_takes_the_requests_prerequisite_paths`: a scheduled run of a page graph
//   that declares `lead`, without a standard-pack root, its request giving `lead`'s path, is
//   refused `contained_task_prerequisite_unbound` (`root_unset`) in its preparation: the path is not
//   read, the registry is; nothing pressed.

use super::gate_373_nav3a::{
    ALIAS, AWAY, DONE, LEAD, LEAD_STEPS, MAIN, MENU, OPEN, StandardRoot, route, screens, start,
};
use super::gate_e4::exec_i6::{self, I6Pack, RESOLUTION, ROOT};
use super::instance_workers::{admit_ladder_run, ladder_setup_with_package};
use super::*;
use actingcommand_contract::ContainedTaskPrerequisitePath;
use serde_json::Value;

const FIRST: &str = "neutral.i6.first";
const SECOND: &str = "neutral.i6.second";
const THIRD: &str = "neutral.i6.third";
const FOURTH: &str = "neutral.i6.fourth";
const I6_LEAD: &str = "neutral.i6.lead";
const OTHER: &str = "neutral.i6.other";
const STRAY: &str = "neutral.i6.stray";

const UNBOUND: &str = "contained_task_prerequisite_unbound";
const MISMATCH: &str = "contained_task_prerequisite_mismatch";
const DEPTH: &str = "contained_task_prerequisite_depth_exceeded";
const UNUSED: &str = "contained_task_prerequisite_path_unused";

/// Writes the EXEC-I6 package `package_id`, declaring `prerequisite`, at `directory`; its directory.
fn pack(
    directory: PathBuf,
    package_id: &'static str,
    prerequisite: Option<&'static str>,
) -> PathBuf {
    exec_i6::write_pack(
        &directory,
        &I6Pack {
            package_id,
            prerequisite,
            resolution: RESOLUTION,
        },
    );
    directory
}

/// `packs/<package_id>` of the checkout `name` below `temp`.
fn checkout(temp: &TempDir, name: &str, package_id: &str) -> PathBuf {
    temp.path().join(name).join("packs").join(package_id)
}

/// The screen is red (`home`) until the first input, blue (`list`) after it; the host's
/// standard-pack root is `root`.
fn host(temp: &TempDir, state: &Arc<FakeState>, root: Option<PathBuf>) -> RuntimeHost {
    screens(state, vec![AWAY, MENU]);
    start(temp, state, root)
}

/// One direct run of the package at `package`, its request giving `paths` (`(package_id, path)`),
/// on a connection of its own; its receipt.
fn run(host: &RuntimeHost, package: &Path, paths: &[(&str, &Path)]) -> RuntimeReceipt {
    let request = ContainedTaskRequest::new(package.display().to_string())
        .and_then(|request| {
            request.with_prerequisite_paths(
                paths
                    .iter()
                    .map(|(package_id, path)| {
                        ContainedTaskPrerequisitePath::new(*package_id, path.display().to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        })
        .expect("task request");
    let mut client = TestClient::connect(host);
    client.set_receipt_read_timeout();
    let sent = client.request(RuntimeOperation::run_contained_task(
        ALIAS,
        client.ids.mint_holder_id().expect("holder"),
        request,
    ));
    let receipt = client.send(&sent);
    drop(client);
    receipt
}

/// The run ended with its task's success.
#[track_caller]
fn completed(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ),
        "{receipt:?}"
    );
}

/// The run was Denied in its preparation with `code` and, when given, the value `value`; nothing
/// was pressed since `inputs` were counted.
#[track_caller]
fn denied(
    receipt: &RuntimeReceipt,
    code: &str,
    value: Option<(&str, &str)>,
    state: &FakeState,
    inputs: usize,
) {
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(receipt.outcome().code().as_str(), code, "{receipt:?}");
    if let Some((key, expected)) = value {
        assert_eq!(
            receipt.outcome().value(key).and_then(Value::as_str),
            Some(expected),
            "{key}: {receipt:?}"
        );
    }
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        inputs,
        "nothing pressed"
    );
}

#[test]
fn t_the_layer_given_by_path_is_read_there_and_the_next_one_from_the_registry() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut registry = StandardRoot::new(temp.path());
    pack(registry.list(SECOND), SECOND, None);
    registry.write_bundle();
    let root = pack(checkout(&temp, "checkout", ROOT), ROOT, Some(FIRST));
    let first = pack(checkout(&temp, "checkout", FIRST), FIRST, Some(SECOND));
    let other_first = pack(checkout(&temp, "other", FIRST), FIRST, Some(THIRD));
    pack(checkout(&temp, "other", THIRD), THIRD, None);
    let host = host(&temp, &state, Some(registry.root.clone()));

    // `first` from its path (the registry does not list it), `second` from the registry.
    completed(&run(&host, &root, &[(FIRST, first.as_path())]));
    let inputs = state.input_count.load(Ordering::Acquire);
    // The `first` given declares `third`, which no path names: the registry's, which lacks it.
    let refused = run(&host, &root, &[(FIRST, other_first.as_path())]);
    host.close().expect("close runtime host");
    denied(
        &refused,
        UNBOUND,
        Some(("registry_problem", "not_listed")),
        &state,
        inputs,
    );
}

#[test]
fn t_a_given_path_stands_in_for_the_registry_entry_and_must_hold_that_package() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let mut registry = StandardRoot::new(temp.path());
    // The registry's directory of `lead` holds a package that declares another id.
    pack(registry.list(I6_LEAD), OTHER, None);
    registry.write_bundle();
    let root = pack(checkout(&temp, "checkout", ROOT), ROOT, Some(I6_LEAD));
    let lead = pack(checkout(&temp, "checkout", I6_LEAD), I6_LEAD, None);
    let not_lead = pack(checkout(&temp, "checkout", OTHER), OTHER, None);
    let host = host(&temp, &state, Some(registry.root.clone()));

    completed(&run(&host, &root, &[(I6_LEAD, lead.as_path())]));
    let inputs = state.input_count.load(Ordering::Acquire);
    let refused = run(&host, &root, &[(I6_LEAD, not_lead.as_path())]);
    host.close().expect("close runtime host");
    denied(&refused, MISMATCH, None, &state, inputs);
}

#[test]
fn t_three_layers_given_by_path_run_and_a_fourth_is_still_refused() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = pack(checkout(&temp, "three", ROOT), ROOT, Some(FIRST));
    let first = pack(checkout(&temp, "three", FIRST), FIRST, Some(SECOND));
    let second = pack(checkout(&temp, "three", SECOND), SECOND, Some(THIRD));
    let third = pack(checkout(&temp, "three", THIRD), THIRD, None);
    let deep_root = pack(checkout(&temp, "four", ROOT), ROOT, Some(FIRST));
    let deep_first = pack(checkout(&temp, "four", FIRST), FIRST, Some(SECOND));
    let deep_second = pack(checkout(&temp, "four", SECOND), SECOND, Some(THIRD));
    let deep_third = pack(checkout(&temp, "four", THIRD), THIRD, Some(FOURTH));
    let deep_fourth = pack(checkout(&temp, "four", FOURTH), FOURTH, None);
    let host = host(&temp, &state, None);

    completed(&run(
        &host,
        &root,
        &[
            (FIRST, first.as_path()),
            (SECOND, second.as_path()),
            (THIRD, third.as_path()),
        ],
    ));
    let inputs = state.input_count.load(Ordering::Acquire);
    let refused = run(
        &host,
        &deep_root,
        &[
            (FIRST, deep_first.as_path()),
            (SECOND, deep_second.as_path()),
            (THIRD, deep_third.as_path()),
            (FOURTH, deep_fourth.as_path()),
        ],
    );
    host.close().expect("close runtime host");
    denied(&refused, DEPTH, None, &state, inputs);
}

#[test]
fn t_a_path_no_declared_layer_takes_is_refused() {
    let state = Arc::new(FakeState::default());
    let temp = TempDir::new().expect("tempdir");
    let root = pack(checkout(&temp, "checkout", ROOT), ROOT, Some(FIRST));
    let first = pack(checkout(&temp, "checkout", FIRST), FIRST, None);
    let stray = pack(checkout(&temp, "checkout", STRAY), STRAY, None);
    let host = host(&temp, &state, None);

    // An id the chain does not declare, beside one it does.
    let unknown = run(
        &host,
        &root,
        &[(FIRST, first.as_path()), (STRAY, stray.as_path())],
    );
    // The declared id given twice.
    let twice = run(
        &host,
        &root,
        &[(FIRST, first.as_path()), (FIRST, first.as_path())],
    );
    // A package that declares no prerequisite: its chain has no declared layer.
    let alone = run(&host, &first, &[(STRAY, stray.as_path())]);
    host.close().expect("close runtime host");
    denied(&unknown, UNUSED, Some(("package_id", STRAY)), &state, 0);
    denied(&twice, UNUSED, Some(("package_id", FIRST)), &state, 0);
    denied(&alone, UNUSED, Some(("package_id", STRAY)), &state, 0);
}

#[test]
fn t_a_scheduled_run_never_takes_the_requests_prerequisite_paths() {
    let temp = TempDir::new().expect("tempdir");
    let (host_config, request) = ladder_setup_with_package(
        temp.path(),
        &route(MAIN, "menu", "done", OPEN, Some(LEAD)).zip(),
    );
    let lead = checkout(&temp, "checkout", LEAD);
    route(LEAD, "away", "menu", LEAD_STEPS, None).write(&lead);
    let request = request
        .with_prerequisite_paths(vec![
            ContainedTaskPrerequisitePath::new(LEAD, lead.display().to_string())
                .expect("lead's path"),
        ])
        .expect("the scheduled request with a path");
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    screens(&state, vec![MENU, DONE]);
    let host = RuntimeHost::start(
        host_config,
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::clone(&state),
        )),
    )
    .expect("physical runtime host");
    let context = admit_ladder_run(&host, &request);

    let error = host
        .run_scheduled_contained_task(&context, &request)
        .expect_err("the scheduled run is refused in its preparation");
    let outcome = error.outcome();
    host.close().expect("close runtime host");

    assert!(!error.is_fatal(), "{}", error.code());
    assert_eq!(error.code(), UNBOUND, "{outcome:?}");
    assert_eq!(
        outcome.value("registry_problem").and_then(Value::as_str),
        Some("root_unset"),
        "the registry was read for lead, not the request's path: {outcome:?}"
    );
    assert_eq!(
        state.input_count.load(Ordering::Acquire),
        0,
        "nothing pressed"
    );
}
