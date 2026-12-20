// SPDX-License-Identifier: AGPL-3.0-only

// Since 0.12.181 (the coordinator's ruling of 12-19; contracts/performance-control.md, "Slow
// judgment"): a contained run that ends on a step it did not confirm
// (`contained_task_step_unconfirmed`, `page_confirmation_failed`) names, on its terminal and on
// its receipt, the backend's span of the last input that step committed (`touch_response_us`),
// the span that input's `input.committed` records. A step that committed no input names none, and
// a run that succeeds records nothing it did not record before.
//
// A synthetic `neutral` game on 16 x 9 frames and the manual Runtime clock (every kernel wait
// moves it and returns at once). Pixel 0 names the page: the fake's red `home` until it takes an
// input, and its blue `lobby` after one where a test turns that on; `result` is never shown.
// Pixel 1 is the fake's green ready flag. The backend's span of each committed input is scripted
// in place of the kernel's measurement (`script_touch_responses_for_test`), as a backend that
// answered in that time would give it.

use super::*;
use actingcommand_contract::EventAction;
use actingcommand_contract::outcome::Outcome;
use serde_json::{Value, json};

const ALIAS: &str = "neutral.instance";
/// The value the failure names.
const SPAN: &str = "touch_response_us";
const STEP_NOT_CONFIRMED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskStepUnconfirmed.as_str();
const PAGE_NOT_CONFIRMED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed.as_str();
const GUARD_REFUSED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskGuardRefused.as_str();

const HOME: [u8; 3] = [255, 0, 0];
const LOBBY: [u8; 3] = [0, 0, 255];
const RESULT: [u8; 3] = [255, 0, 255];
const READY: [u8; 3] = [0, 255, 0];

/// How long a click step waits for its page after its input.
const CONFIRMATION_MS: u64 = 300;

/// A slow tap's span.
const SLOW_TAP_US: u64 = 1_734_512;
/// A drag's span: its declared 300 ms and the backend's own time on top.
const DRAG_US: u64 = 1_502_337;
/// The spans of a step's three attempts: the last is neither the first nor the largest.
const FIRST_US: u64 = 81_204;
const SECOND_US: u64 = 2_904_118;
const LAST_US: u64 = 643_377;

/// A page of the package, told by pixel 0.
fn colour(page: &str, expected: [u8; 3]) -> Value {
    json!({"type": "color", "id": format!("page/{page}"),
           "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
}

fn page(id: &str) -> Value {
    json!({"id": format!("neutral/{id}"), "required": [format!("page/{id}")],
           "optional": [], "forbidden": []})
}

fn tap() -> Value {
    json!({"kind": "point", "x": 1, "y": 0})
}

fn drag() -> Value {
    json!({"kind": "drag",
           "from_rect": {"x": 1, "y": 1, "width": 3, "height": 3},
           "to_rect": {"x": 10, "y": 4, "width": 4, "height": 3},
           "duration_ms": 300})
}

/// An unguarded operation from `from` whose input is `click`, confirmed on `to`, with `policy`'s
/// members (its retry policy) added.
fn operation(id: &str, (from, to): (&str, &str), click: Value, policy: Value) -> Value {
    let mut operation = json!({"id": id, "from": from, "click": click,
                               "unguarded_trusted_coordinate": true,
                               "expect_after": {"page_id": to, "timeout_ms": CONFIRMATION_MS}});
    for (member, value) in policy.as_object().expect("policy members") {
        operation[member] = value.clone();
    }
    operation
}

/// The tap from `home` to `lobby` a two-step run starts with; it decides to fail unconfirmed.
fn to_lobby() -> Value {
    operation(
        "open",
        ("home", "lobby"),
        tap(),
        json!({"retryable": false}),
    )
}

/// The package `neutral.touch.span`: one task from `home` towards `target` by `operations`.
fn package(target: &str, operations: Vec<Value>) -> Vec<u8> {
    let space = json!({"width": 16, "height": 9});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.touch.span",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": space.clone(),
        "entry_task_id": "task",
        "capture_interval_ms": 10,
        "step_timeout_ms": 600,
        "timeout_ms": 8000,
        "max_steps": 4
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space.clone(),
        "entry_page": "home",
        "target_page": target,
        "operations": operations
    });
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            colour("home", HOME),
            colour("lobby", LOBBY),
            colour("result", RESULT),
            {"type": "color", "id": "flag/ready",
             "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": READY}
        ]
    });
    let pages = json!({"schema_version": "0.3",
                       "pages": [page("home"), page("lobby"), page("result")]});
    let files: [(&str, Value); 6] = [
        ("control.json", control),
        (
            "resources/manifest.json",
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
        (
            "resources/navigation/neutral.test.navigation.json",
            json!({"navigation": []}),
        ),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, value) in files {
        zip.start_file(path, options).expect("zip entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("zip content");
    }
    zip.finish().expect("finish zip").into_inner()
}

struct Fixture {
    root: TempDir,
    host: RuntimeHost,
    device: Arc<FakeState>,
}

impl Fixture {
    /// A host on the manual Runtime clock whose emulator instance [`ALIAS`] shows `home`, and
    /// `lobby` once it took an input when `moves` is set.
    fn new(moves: bool) -> Self {
        let root = TempDir::new().expect("tempdir");
        let device = Arc::new(FakeState::default());
        // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
        device.physical_task_geometry.store(true, Ordering::Release);
        device
            .transition_capture_after_input
            .store(moves, Ordering::Release);
        let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
        let host = RuntimeHost::start(
            config(&root).with_runtime_clock(clock),
            Arc::new(FakeProvider::one(ALIAS, instance_id(), Arc::clone(&device))),
        )
        .expect("runtime host");
        Self { root, host, device }
    }

    /// Runs `package` directly, its committed inputs answering in `spans`, in order.
    fn run(&self, spans: &[u64], package: Vec<u8>) -> RuntimeReceipt {
        self.host
            .script_touch_responses_for_test(spans.iter().copied())
            .expect("the scripted spans");
        let path = self.root.path().join("touch-span.zip");
        fs::write(&path, package).expect("write the package");
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        self.host
            .process_request_for_test(
                &runtime_request(
                    &ids,
                    RuntimeOperation::run_contained_task(
                        ALIAS,
                        ids.mint_holder_id().expect("holder"),
                        ContainedTaskRequest::new(path.display().to_string())
                            .expect("task request"),
                    ),
                ),
                ConnectionId::new(1812).expect("connection"),
            )
            .expect("the run's receipt")
    }

    /// The event action and the span of every `input.committed`, in order.
    fn committed(&self) -> Vec<(EventAction, Option<u64>)> {
        self.host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::InputCommitted),
                ..EventQuery::default()
            })
            .expect("the inputs' records")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Input(InputPayload::Committed(committed)) => {
                    Some((event.payload().action(), committed.touch_response_us()))
                }
                _ => None,
            })
            .collect()
    }

    /// The outcome of the run's one failed terminal.
    fn failed_terminal(&self) -> Outcome {
        let terminals = self
            .host
            .query_persisted_events_for_test(EventQuery {
                event_type: Some(EventType::TaskFailed),
                ..EventQuery::default()
            })
            .expect("the run's terminal")
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::TerminalCommitted {
                        outcome: Some(outcome),
                        ..
                    } => Some(outcome.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        let [terminal] = terminals.as_slice() else {
            panic!("one failed terminal with its outcome: {terminals:?}");
        };
        terminal.clone()
    }

    fn close(self) {
        assert!(self.host.fatal_error().expect("runtime health").is_none());
        self.host.close().expect("close host");
    }
}

/// The run failed with `code`, and its terminal and its receipt each name `span` (`None`: no
/// span); answers the terminal's outcome.
fn assert_failure_names(
    fixture: &Fixture,
    receipt: &RuntimeReceipt,
    code: &str,
    span: Option<u64>,
) -> Outcome {
    assert_eq!(receipt.state(), RuntimeReceiptState::Failed, "{receipt:?}");
    let terminal = fixture.failed_terminal();
    let expected = span.map(|span| json!(span));
    for (carrier, outcome) in [("terminal", &terminal), ("receipt", receipt.outcome())] {
        assert_eq!(outcome.code().as_str(), code, "{carrier}: {outcome:?}");
        assert_eq!(
            outcome.value(SPAN),
            expected.as_ref(),
            "{carrier}: {outcome:?}"
        );
    }
    terminal
}

// t1: a tap whose step was not confirmed, its operation deciding to fail
// (`contained_task_step_unconfirmed`), names the tap's span, the one its `input.committed` records.
#[test]
fn s3_t1_an_unconfirmed_tap_names_its_span() {
    let fixture = Fixture::new(false);
    let receipt = fixture.run(
        &[SLOW_TAP_US],
        package(
            "result",
            vec![operation(
                "open",
                ("home", "result"),
                tap(),
                json!({"retryable": false}),
            )],
        ),
    );
    assert_eq!(
        fixture.committed(),
        [(EventAction::InputTap, Some(SLOW_TAP_US))]
    );
    assert_failure_names(&fixture, &receipt, STEP_NOT_CONFIRMED, Some(SLOW_TAP_US));
    fixture.close();
}

// t2: a tap whose operation declares no retries ends `page_confirmation_failed` and names its span
// as well.
#[test]
fn s3_t2_a_page_not_confirmed_after_a_tap_names_its_span() {
    let fixture = Fixture::new(false);
    let receipt = fixture.run(
        &[SLOW_TAP_US],
        package(
            "result",
            vec![operation("open", ("home", "result"), tap(), json!({}))],
        ),
    );
    assert_eq!(
        fixture.committed(),
        [(EventAction::InputTap, Some(SLOW_TAP_US))]
    );
    assert_failure_names(&fixture, &receipt, PAGE_NOT_CONFIRMED, Some(SLOW_TAP_US));
    fixture.close();
}

// t3: a drag (`input.swipe`) whose step was not confirmed names its span as it is, its declared
// duration included.
#[test]
fn s3_t3_an_unconfirmed_drag_names_its_span_as_it_is() {
    let fixture = Fixture::new(false);
    let receipt = fixture.run(
        &[DRAG_US],
        package(
            "result",
            vec![operation(
                "open",
                ("home", "result"),
                drag(),
                json!({"retryable": false}),
            )],
        ),
    );
    assert_eq!(
        fixture.committed(),
        [(EventAction::InputSwipe, Some(DRAG_US))]
    );
    assert_failure_names(&fixture, &receipt, STEP_NOT_CONFIRMED, Some(DRAG_US));
    fixture.close();
}

// t4: a step tried three times, a tap each time, names its third tap's span: not its first, not
// the largest.
#[test]
fn s3_t4_a_retried_step_names_its_last_inputs_span() {
    let fixture = Fixture::new(false);
    let receipt = fixture.run(
        &[FIRST_US, SECOND_US, LAST_US],
        package(
            "result",
            vec![operation(
                "open",
                ("home", "result"),
                tap(),
                json!({"retryable": true, "max_attempts": 3, "retry_interval_ms": 1}),
            )],
        ),
    );
    assert_eq!(
        fixture.committed(),
        [
            (EventAction::InputTap, Some(FIRST_US)),
            (EventAction::InputTap, Some(SECOND_US)),
            (EventAction::InputTap, Some(LAST_US)),
        ]
    );
    let terminal = assert_failure_names(&fixture, &receipt, STEP_NOT_CONFIRMED, Some(LAST_US));
    assert_eq!(terminal.value("attempts"), Some(&json!(3)), "{terminal:?}");
    fixture.close();
}

// t5: a step that committed no input names no span, though the run's step before it committed one
// whose span was slow: a wait step whose `max_ms` ran out on its own page
// (`contained_task_step_unconfirmed`), and a step whose guard refused before its input
// (`contained_task_guard_refused`).
#[test]
fn s3_t5_a_step_that_sent_no_input_names_no_span() {
    let waited = Fixture::new(true);
    let receipt = waited.run(
        &[SLOW_TAP_US],
        package(
            "result",
            vec![
                to_lobby(),
                json!({"id": "hold", "from": "lobby", "wait": {"max_ms": 400},
                       "expect_after": {"page_id": "result", "timeout_ms": 200,
                                        "interval_ms": 100}}),
            ],
        ),
    );
    assert_eq!(
        waited.committed(),
        [(EventAction::InputTap, Some(SLOW_TAP_US))]
    );
    let terminal = assert_failure_names(&waited, &receipt, STEP_NOT_CONFIRMED, None);
    assert_eq!(
        terminal.value("pack_operation_id"),
        Some(&json!("hold")),
        "{terminal:?}"
    );
    waited.close();

    let guarded = Fixture::new(true);
    guarded
        .device
        .refuse_guard_capture
        .store(true, Ordering::Release);
    let receipt = guarded.run(
        &[SLOW_TAP_US],
        package(
            "result",
            vec![
                to_lobby(),
                json!({"id": "onward", "from": "lobby", "click": tap(),
                       "guard": {"page_id": "lobby", "target_id": "flag/ready",
                                 "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                                 "color_probe": "flag/ready"},
                       "retryable": false,
                       "expect_after": {"page_id": "result", "timeout_ms": CONFIRMATION_MS}}),
            ],
        ),
    );
    assert_eq!(
        guarded.committed(),
        [(EventAction::InputTap, Some(SLOW_TAP_US))]
    );
    assert_failure_names(&guarded, &receipt, GUARD_REFUSED, None);
    guarded.close();
}

// t6: a successful run records its tap's span on its `input.committed` alone: no other record of
// the run carries the value, nor does its receipt.
#[test]
fn s3_t6_a_successful_run_records_the_span_on_its_input_alone() {
    let fixture = Fixture::new(true);
    let receipt = fixture.run(&[SLOW_TAP_US], package("lobby", vec![to_lobby()]));
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "{receipt:?}"
    );
    assert!(receipt.outcome().value(SPAN).is_none(), "{receipt:?}");
    assert_eq!(
        fixture.committed(),
        [(EventAction::InputTap, Some(SLOW_TAP_US))]
    );
    let records = fixture
        .host
        .query_persisted_events_for_test(EventQuery::default())
        .expect("the run's records");
    assert_eq!(
        records
            .iter()
            .filter(|event| event.event_type() == EventType::TaskCompleted)
            .count(),
        1
    );
    let carrying = records
        .iter()
        .filter(|event| event.event_type() != EventType::InputCommitted)
        .filter(|event| {
            serde_json::to_string(event.payload())
                .expect("payload JSON")
                .contains(&format!("\"{SPAN}\""))
        })
        .map(|event| event.event_type())
        .collect::<Vec<_>>();
    assert!(carrying.is_empty(), "{carrying:?}");
    fixture.close();
}
