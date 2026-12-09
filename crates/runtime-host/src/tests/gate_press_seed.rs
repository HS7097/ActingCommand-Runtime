// SPDX-License-Identifier: AGPL-3.0-only

// One seed per press step, through the host (`contracts/linear-steps.md`, "Pressing on one page",
// "One seed per step"; `contracts/resource-declarations.md`, "One seed per step"). The host hands a
// run's step its action seed once and refuses a seed of the run asked for again. A press step of
// four presses asks for its seed once, at its first press, and its later presses draw from it with
// their numbers mixed in: its direct run presses four times and completes, the Runtime going on. A
// seed asked for again ends only its own run, before the input it was asked for: the run fails with
// `contained_task_sampling_seed_reused`, not fatal, its one failure terminal written; the Runtime is
// not halted, and a run of the same instance started after it on the same host completes.
//
// The package is a `linear_steps` zip of game `neutral`, server `test`, 2 x 1, in the fixture of the
// host's maximum package (`gate_506_loop`): `shop` is a red first pixel (as the fake device shows it
// before any input), `reward` a blue one and `done` a white one. `open` taps from `shop` into
// `reward`, `plus` presses four times on `reward` (a trusted box over the whole frame, so each press
// draws its point from a seed), `leave` taps from `reward` to `done`.

use super::*;
use serde_json::json;

pub(super) const ALIAS: &str = "neutral.instance";
const REUSED: &str = "contained_task_sampling_seed_reused";
const PRESSES: usize = 4;

// The press package.
pub(super) fn press_package() -> Vec<u8> {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.press.seed",
        "execution_mode": "linear_steps",
        "game": "neutral",
        "server": "test",
        "resolution": space,
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 2_000,
        "timeout_ms": 20_000,
        "max_steps": 3
    });
    let tap = |id: &str, from: &str, to: &str| {
        json!({"id": id, "from": from, "to": to,
               "click": {"kind": "point", "x": 1, "y": 0},
               "unguarded_trusted_coordinate": true,
               "expect_after": {"page_id": to, "timeout_ms": 1_000}})
    };
    let plus = json!({"id": "plus", "from": "reward", "to": "reward",
                      "click": {"kind": "rect", "x": 0, "y": 0, "width": 2, "height": 1},
                      "unguarded_trusted_coordinate": true,
                      "expect_after": {"page_id": "reward", "timeout_ms": 1_000},
                      "presses": PRESSES});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": 3,
        "operations": [tap("open", "shop", "reward"), plus, tap("leave", "reward", "done")]
    });
    let color = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", [255, 0, 0]),
            color("page/reward", [0, 0, 255]),
            color("page/done", [255, 255, 255])
        ]
    });
    let page = |id: &str| {
        json!({"id": format!("neutral/{id}"), "required": [format!("page/{id}")],
               "optional": [], "forbidden": []})
    };
    let pages = json!({
        "schema_version": "0.3",
        "pages": [page("shop"), page("reward"), page("done")]
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, value) in [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The pixels the device shows over its own frame (`shop`) after `inputs` inputs of a run: `reward`
// after `open` and after each press of `plus`, `done` after `leave`.
fn screens(inputs: usize) -> Vec<(usize, [u8; 3])> {
    match inputs {
        0 => Vec::new(),
        inputs if inputs <= 1 + PRESSES => vec![(0, [0, 0, 255])],
        _ => vec![(0, [255, 255, 255])],
    }
}

// The device shows a run's `screens` counted from its `inputs_before`-th input on.
pub(super) fn show_from(state: &FakeState, inputs_before: usize) {
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_capture: usize, inputs: usize| {
            screens(inputs.saturating_sub(inputs_before))
        }));
}

// A host with the one instance `ALIAS` on `state`, a device instance whose display is observed (a
// direct run needs one, Workflow #392 DA-A), showing a run's screens from its first input on.
fn press_host(root: &TempDir, state: &Arc<FakeState>) -> RuntimeHost {
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    show_from(state, 0);
    RuntimeHost::start(
        config(root),
        Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(state))),
    )
    .expect("runtime host")
}

// A direct run of the package at `package` on `ALIAS`, sent by `client`: its receipt and the records
// of its correlation.
fn direct_run(
    client: &mut TestClient,
    package: &Path,
) -> (RuntimeReceipt, Vec<actingcommand_contract::ProjectedEvent>) {
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let correlation_id = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    let receipt = client.send(&request);
    let events = projected_events(
        client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    );
    (receipt, events)
}

// The run is Completed on `done` after its three steps.
pub(super) fn assert_completed(receipt: &RuntimeReceipt) {
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        receipt.outcome()
    );
    assert!(
        matches!(
            receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                final_page: Some(page),
                executed_steps: 3,
                ..
            }) if page == "neutral/done"
        ),
        "{:?}",
        receipt.result()
    );
}

// Each effect intent of `operation` among `events`, in order: the seed the host derives for the
// intent's action (`xorshift64_uniform_rect_v1/action` of the run's seed and the action id), the
// seed the intent drew from and its input.
fn intents_of(
    events: &[actingcommand_contract::ProjectedEvent],
    operation: &str,
) -> Vec<(u64, u64, InputAction)> {
    events
        .iter()
        .filter(|event| event.event_type == EventType::TaskEffectIntent)
        .filter_map(|event| {
            let ProjectionPayload::Full(payload) = &event.payload else {
                panic!("an effect intent keeps its full payload")
            };
            let EventPayload::Task(TaskPayload::Semantic(payload)) = payload.as_ref() else {
                panic!("an effect intent keeps its typed task payload")
            };
            let TaskSemanticFact::EffectIntent {
                operation_label,
                action,
                ..
            } = payload.fact()
            else {
                panic!("an effect intent's fact")
            };
            (operation_label == operation).then(|| {
                let run_id = event.links.run_id().expect("the intent's run");
                let action_id = event.links.action_id().expect("the intent's action");
                let run_seed = expected_contained_task_sampling_seed(&(
                    "xorshift64_uniform_rect_v1/run",
                    run_id,
                ));
                let step_seed = expected_contained_task_sampling_seed(&(
                    "xorshift64_uniform_rect_v1/action",
                    run_seed,
                    action_id,
                ));
                let sampling = payload
                    .sampling()
                    .expect("a press of a box draws from a seed");
                (step_seed, sampling.action_seed(), action.clone())
            })
        })
        .collect()
}

// A direct run of the press package: Completed on `done` after three steps and six inputs, and the
// Runtime not halted. `plus`'s four effect intents are of its one step: the host derives one seed
// for their action, and the first drew from that seed itself; the four drew from pairwise different
// seeds, and the device received the four inputs they intend, between `open`'s and `leave`'s.
#[test]
fn press_seed_h1_a_press_step_of_four_runs_to_its_end_on_one_seed_of_the_hosts() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press-seed.zip");
    fs::write(&package, press_package()).expect("write the package");
    let state = Arc::new(FakeState::default());
    let host = press_host(&root, &state);
    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();

    let (receipt, events) = direct_run(&mut client, &package);

    assert_completed(&receipt);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        host.fatal_error()
    );
    let presses = intents_of(&events, "plus");
    assert_eq!(presses.len(), PRESSES, "{presses:?}");
    let step_seed = presses[0].0;
    assert!(
        presses.iter().all(|(seed, _, _)| *seed == step_seed),
        "one action of the step: {presses:?}"
    );
    assert_eq!(presses[0].1, step_seed, "{presses:?}");
    let drawn = presses
        .iter()
        .map(|(_, drawn, _)| *drawn)
        .collect::<BTreeSet<_>>();
    assert_eq!(drawn.len(), PRESSES, "{presses:?}");
    let inputs = state
        .input_actions
        .lock()
        .expect("fake input actions lock")
        .clone();
    assert_eq!(inputs.len(), 2 + PRESSES, "{inputs:?}");
    assert_eq!(
        inputs[1..=PRESSES].to_vec(),
        presses
            .iter()
            .map(|(_, _, action)| action.clone())
            .collect::<Vec<_>>()
    );
    drop(client);
    host.close().expect("close the host");
}

// The second seed asked for after the injection, `plus`'s at its first press, counts as handed out
// already in its run, as a kernel that asked for it twice would leave it. That run fails, `Failed`
// with `contained_task_sampling_seed_reused`, its projection not fatal; its one `task.failed`
// terminal carries that code, a failed terminal not severe (no `failure_severe`); `open`'s input
// went out and `plus`'s did not, so the device received one input and the run recorded one effect
// intent. The Runtime is not halted, and the next direct run of the same instance on the same host,
// the device showing its screens again, completes after its six inputs.
#[test]
fn press_seed_h2_a_seed_asked_for_again_fails_only_its_run_and_the_next_run_completes() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("press-seed.zip");
    fs::write(&package, press_package()).expect("write the package");
    let state = Arc::new(FakeState::default());
    let host = press_host(&root, &state);
    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();
    host.inject_action_seed_reuse_for_test(2)
        .expect("inject a seed asked for again");

    let (failed, events) = direct_run(&mut client, &package);

    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_eq!(failed.outcome().code().as_str(), REUSED, "{failed:?}");
    let projection = failed.error_projection().expect("the run's failure");
    assert!(!projection.fatal, "{failed:?}");
    let terminals = events
        .iter()
        .filter(|event| event.event_type == EventType::TaskFailed)
        .collect::<Vec<_>>();
    let [terminal] = terminals.as_slice() else {
        panic!("one task.failed of the run: {terminals:#?}");
    };
    let ProjectionPayload::Full(payload) = &terminal.payload else {
        panic!("the terminal keeps its full payload")
    };
    assert_eq!(
        payload.outcome().map(|outcome| outcome.code().as_str()),
        Some(REUSED)
    );
    let EventPayload::Task(TaskPayload::Semantic(semantic)) = payload.as_ref() else {
        panic!("the terminal keeps its typed task payload")
    };
    let TaskSemanticFact::TerminalCommitted {
        task_result,
        failure_severe,
        ..
    } = semantic.fact()
    else {
        panic!("the terminal's fact")
    };
    assert_eq!(*task_result, TaskOutcome::Failure, "{terminal:#?}");
    assert!(!*failure_severe, "a terminal not severe: {terminal:#?}");
    assert_eq!(state.input_count.load(Ordering::Acquire), 1);
    let intents = events
        .iter()
        .filter(|event| event.event_type == EventType::TaskEffectIntent)
        .count();
    assert_eq!(intents, 1);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        host.fatal_error()
    );

    show_from(&state, 1);
    let (next, _) = direct_run(&mut client, &package);

    assert_completed(&next);
    assert_eq!(state.input_count.load(Ordering::Acquire), 1 + 2 + PRESSES);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        host.fatal_error()
    );
    drop(client);
    host.close().expect("close the host");
}
