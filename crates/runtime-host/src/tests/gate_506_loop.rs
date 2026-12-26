// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S1 (0.12.106; register §1.564; contracts/linear-steps.md, "A bounded loop"; the
// coordinator's rulings 2, 4, 5 and 6 in the work order of board #506), the host's half: a
// `linear_steps` package whose loop buys on `shop` round after round runs directly through the host.
// A run without a dispatch makes the rounds its loop asks for (`requested`); each round is judged on
// its own frame of `shop`, every operation of every round is dispatched as any operation is, the
// reading mark on `shop` is handed off on each arrival there and joined at the run's end, and the
// adjustment of `buy` is confirmed in each round and planned in the order of its confirmations. The
// loop's end is a row of the run's task diagnostic of the phase `loop`, on the frame it was decided
// on; no ledger record is added.
//
// The package is a `linear_steps` zip of game `neutral`, server `test`, 2 x 1, in the fixture of
// K2's adjusted package (`gate_463_k2`): `shop` is a red first pixel (as the fake device shows it
// before any input), `reward` a blue one and `done` a white one; a green second pixel (the fake
// device's own) is the mark the loop's `continue` names. `buy` taps from `shop` to `reward`, `close`
// from `reward` back to `shop` (the loop's first and last), `leave` from `shop` to `done`. `buy`
// declares the adjustment `spent`, which consumes the amount read on its confirmation frame
// (`count/spent`) from `resource.loop_spent`; the mark `stock` reads `resource.loop_stock` on
// `shop` (`count/stock`). Every OCR region reads "20".
//
// Fix round 1 (the coordinator's rulings 2 and 7 on the review): the same mark on `reward` instead,
// read on each round's arrival there, reads a number of its own in each round (the red level of the
// frame's second pixel), and the last round's reading is the one the instance holds after the run.
// And a policy dispatch, run through the host's own path of a scheduled contained task, is told
// apart from a direct run: without `run_cap` it makes one round (`one_run`), with `run_cap` the
// lesser of it and `at_most` (`run_cap`), and neither reports `requested`. That run is the policy
// instance's (game `fixture-game-a`, server `fixture-server-a`, as `gate_411_b8` runs its), its
// package the loop without the mark and the adjustment.
//
// Fix round 2 (the coordinator's ruling on the first build of that gate): the dispatch's values are
// the ones its evaluation records, as admission takes no other reason chain; the run without
// `run_cap` is that of a task not opted in to the schedule values of its dispatch, and the run
// with it that of a task SS-6 hands its turns (`gate_477_lf1`'s).
//
// Workflow #506 S2 (0.12.108; register §1.570; contracts/linear-steps.md, "What a round reads"),
// at the end of this file: the loop's first step is a select over one priced card of `shop`, whose
// policy compares the card's price (its region reads "20") with the balance the mark `balance`
// reads on `shop` (the red level of the second pixel), the loop's `reads`; the instance's record of
// the balance before the run says 100.

use super::*;
use actingcommand_contract::FactScalar;
use actingcommand_policy::{PolicyCode, PolicyEvaluation};
use serde_json::json;

const ALIAS: &str = "neutral.instance";
const SPENT_KEY: &str = "resource.loop_spent";
const STOCK_KEY: &str = "resource.loop_stock";
// Workflow #506 S2: the balance a round reads on `shop`.
const BALANCE_KEY: &str = "resource.loop_balance";
const NOT_MET: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLoopConditionNotMet.as_str();
// Workflow #506 S2, fix round 1: the row of what a round judged by.
const ROUND_READ: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLoopRoundRead.as_str();

// Every OCR region reads "20" at confidence 0.99, with the execution evidence a reading and an
// adjustment's amount ask for (K2's reader). Fix round 1: with `stock_from_frame`, the mark's
// region, two pixels wide (the adjustment's is one), reads the red level of the frame's second
// pixel instead. Workflow #506 S2: with `targets_read`, a target evaluated without evidence (a
// candidate's feature) reads the same text.
#[derive(Debug, Default)]
struct ReadsTwenty {
    stock_from_frame: bool,
    targets_read: bool,
}

impl ReadsTwenty {
    // The text `request`'s region reads.
    fn text(&self, request: &OcrProviderRequest<'_>) -> String {
        if self.stock_from_frame && request.region.width == 2 {
            request.frame.rgb8_pixels[3].to_string()
        } else {
            "20".to_owned()
        }
    }
}

impl VisionProvider for ReadsTwenty {
    fn require_ocr_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Ok(())
    }

    fn require_nn_model(
        &self,
        _model_ref: &str,
        _model_sha256: &str,
    ) -> Result<(), VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }

    fn read_text(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        if !self.targets_read {
            return Err(VisionProviderError::new(
                VisionProviderErrorCode::Unavailable,
                "readings request execution evidence",
            ));
        }
        let text = self.text(&request);
        Ok(OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.clone(),
            blocks: vec![actingcommand_recognition_pack::OcrProviderTextBlock {
                text,
                rect: request.region,
                confidence: Some(0.99),
            }],
            confidence: Some(0.99),
            detection: None,
        })
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<actingcommand_recognition_pack::OcrProviderObservation, VisionProviderError> {
        use actingcommand_recognition_pack::{
            OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
            OcrProviderTextBlock,
        };
        let text = self.text(&request);
        Ok(OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.clone(),
                blocks: vec![OcrProviderTextBlock {
                    text,
                    rect: request.region,
                    confidence: Some(0.99),
                }],
                confidence: Some(0.99),
                detection: None,
            },
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "loop-ocr".to_owned(),
                session_id: "loop-session".to_owned(),
                session_generation: 1,
                requested_provider: OcrExecutionProviderKind::Cpu,
                resolved_provider: OcrExecutionProviderKind::Cpu,
                requested_cuda_ordinal: None,
                requested_cuda_identity: None,
                resolved_cuda_ordinal: None,
                resolved_cuda_identity: None,
                provider_implementation: "fixture-ocr".to_owned(),
                provider_binary_sha256: "b".repeat(64),
                runtime_version: "fixture-runtime".to_owned(),
                model_ref: request.model_ref.to_owned(),
                model_sha256: request.model_sha256.to_owned(),
                cpu_ep_registered: true,
                cpu_fallback_disabled: false,
                fallback_forbidden: true,
                fallback_observed: None,
                complete: true,
            }),
        })
    }

    fn classify(
        &self,
        _request: NnProviderRequest<'_>,
    ) -> Result<NnProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "no NN model in this fixture",
        ))
    }
}

// Writes the loop package as a zip at `path`: `buy`, `close` and `leave`, each a trusted tap at the
// second pixel expected within 1 000 ms, no retry; the loop from `buy` to `close`, at most three
// rounds of a second, while the mark is present; the mark `stock` on `stock_page` (`shop`, or, fix
// round 1, `reward`), the adjustment `spent` of `buy`, and the mapping of `done`.
fn write_package(path: &Path, stock_page: &str) {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.loop.buy",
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
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": 3,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "task_bought", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "loop": {"first": "buy", "last": "close", "rounds": {"at_most": 3}, "round_ms": 1_000,
                 "continue": {"present": "mark/can_buy"}},
        "operations": [
            tap("buy", "shop", "reward"),
            tap("close", "reward", "shop"),
            tap("leave", "shop", "done")
        ],
        "resource_readings": [{
            "id": "stock", "fact_key": STOCK_KEY, "page_id": stock_page,
            "target_id": "count/stock", "trim": "whitespace_v1",
            "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
            "minimum_confidence_milli": 900, "valid_for_ms": 60000
        }],
        "resource_adjustments": [
            {"id": "spent", "fact_key": SPENT_KEY, "operation_id": "buy",
             "amount": {"target_id": "count/spent", "direction": "consume"}}
        ]
    });
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let ocr = |id: &str, width: u32| {
        json!({"type": "ocr", "id": id, "region": {"x": 0, "y": 0, "width": width, "height": 1},
               "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["0"],
               "case_sensitive": false, "minimum_confidence": 0.9,
               "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", 0, [255, 0, 0]),
            color("page/reward", 0, [0, 0, 255]),
            color("page/done", 0, [255, 255, 255]),
            color("mark/can_buy", 1, [0, 255, 0]),
            ocr("count/spent", 1),
            ocr("count/stock", 2)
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
    fs::write(path, zip.finish().expect("finish package").into_inner()).expect("write the package");
}

// `resource.loop_spent`'s record before the run: 100, observed a second ago, valid for an hour.
fn spent_before_the_run() -> FactRecord {
    let observed_at_unix_ms = unix_ms_now().expect("the clock") - 1_000;
    FactRecord {
        scope: FactScope::Instance {
            instance_id: ALIAS.to_owned(),
        },
        key: SPENT_KEY.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(100),
        },
        observed_at_unix_ms,
        expires_at_unix_ms: Some(observed_at_unix_ms + 3_600_000),
        ttl_policy: Some(FactTtlPolicy {
            minimum_ms: 3_600_000,
            maximum_ms: 3_600_000,
            source: FactTtlSource::DetectorContract,
        }),
        confidence_milli: 1_000,
        source_detector: "fixture.before".to_owned(),
        source_snapshot_id: format!("snapshot:before:{SPENT_KEY}"),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "c".repeat(64),
        invalidate_on: Vec::new(),
    }
}

// The instance's current record of `key`, if any.
fn record_of(host: &RuntimeHost, key: &str) -> Option<FactRecord> {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
    .into_iter()
    .find(|record| record.key == key)
}

fn integer_of(record: &FactRecord) -> Option<i64> {
    match record.content {
        FactContent::Inline {
            value: ContractFactValue::Integer(value),
        } => Some(value),
        _ => None,
    }
}

// The task diagnostic rows of the phase `loop` of the run whose records `query` selects (a direct
// run's by its correlation, a scheduled run's by its run).
fn loop_rows(root: &TempDir, host: &RuntimeHost, query: EventQuery) -> Vec<serde_json::Value> {
    let mut client = TestClient::connect(host);
    let events = projected_events(&mut client, query);
    let stream = events
        .iter()
        .filter(|event| event.event_type == EventType::ArtifactVerified)
        .flat_map(|event| &event.artifacts)
        .find(|artifact| {
            artifact.kind == ArtifactKind::DiagnosticJson
                && artifact.redaction_state
                    == actingcommand_contract::ArtifactRedactionState::Pending
        })
        .expect("the run's task diagnostic stream");
    let document: serde_json::Value = serde_json::from_slice(
        &read_projected_verified(root.path(), stream).expect("verified stream bytes"),
    )
    .expect("task diagnostic JSON");
    document["records"]
        .as_array()
        .expect("diagnostic records")
        .iter()
        .filter(|record| record["kind"] == "error" && record["data"]["phase"] == "loop")
        .cloned()
        .collect()
}

// What a direct run of the loop package left: its receipt, its rows of the phase `loop`, the
// instance's records of the two keys after it (Workflow #506 S2: and of the balance) and the
// device's inputs.
struct DirectRun {
    receipt: RuntimeReceipt,
    rows: Vec<serde_json::Value>,
    spent: Option<FactRecord>,
    stock: Option<FactRecord>,
    balance: Option<FactRecord>,
    inputs: usize,
}

/// The pixels a fake device shows over its own frame after a number of inputs: each a pixel's
/// index and its colour.
type Screens = fn(usize, usize) -> Vec<(usize, [u8; 3])>;

// A direct run of the loop package whose mark is on `stock_page`, read by `reader`, with
// `resource.loop_spent` 100 before it, on a device that shows over its own frame (a red first
// pixel, `shop`, and a green second, the mark) the pixels `screens` gives after each number of
// inputs.
fn direct_run(stock_page: &str, reader: ReadsTwenty, screens: Screens) -> DirectRun {
    direct_run_of(
        &|path: &Path| write_package(path, stock_page),
        vec![spent_before_the_run()],
        reader,
        screens,
    )
}

// Workflow #506 S2: a direct run of the package `write` writes, with the instance's records
// `before` published before it, read by `reader`, on a device that shows `screens` (as
// `direct_run`).
fn direct_run_of(
    write: &dyn Fn(&Path),
    before: Vec<FactRecord>,
    reader: ReadsTwenty,
    screens: Screens,
) -> DirectRun {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("loop-buy.zip");
    write(package.as_path());
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(screens));
    // A direct run needs a device instance whose display is observed (Workflow #392 DA-A).
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(reader)),
        ),
    )
    .expect("runtime host");
    for record in before {
        host.publish_fact(record)
            .expect("publish the instance's record before the run");
    }
    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();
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
    let rows = loop_rows(
        &root,
        &host,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    );
    let spent = record_of(&host, SPENT_KEY);
    let stock = record_of(&host, STOCK_KEY);
    let balance = record_of(&host, BALANCE_KEY);
    let inputs = state.input_count.load(Ordering::Acquire);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        host.fatal_error()
    );
    drop(client);
    host.close().expect("close the host");
    DirectRun {
        receipt,
        rows,
        spent,
        stock,
        balance,
        inputs,
    }
}

// What both direct runs show besides their reading: Completed on `done` after six steps and five
// taps; `resource.loop_spent` ends at 60 (100 less 20, less 20), written by the adjustment; one row
// of the phase `loop`, `contained_task_loop_condition_not_met`, naming `buy`, `shop`, two rounds
// made of three and `requested`.
fn assert_bought_twice(run: &DirectRun) {
    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt.outcome()
    );
    assert!(
        matches!(
            run.receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                final_page: Some(page),
                executed_steps: 6,
                ..
            }) if page == "neutral/done"
        ),
        "{:?}",
        run.receipt.result()
    );
    assert_eq!(run.inputs, 5);
    let spent = run
        .spent
        .as_ref()
        .expect("resource.loop_spent after the run");
    assert_eq!(integer_of(spent), Some(60));
    assert_eq!(spent.source_detector, "resource_adjustment:task/spent");
    let [row] = run.rows.as_slice() else {
        panic!("one row of the phase loop: {:?}", run.rows);
    };
    let outcome = &row["data"]["error"]["outcome"];
    assert_eq!(outcome["code"], NOT_MET, "{row}");
    let values = &outcome["values"];
    assert_eq!(values["pack_operation_id"], "buy", "{row}");
    assert_eq!(values["page_id"], "neutral/shop", "{row}");
    assert_eq!(values["count"], 2, "{row}");
    assert_eq!(values["limit_count"], 3, "{row}");
    assert_eq!(values["rounds_source"], "requested", "{row}");
}

// Rulings 2, 4, 5 and 6, through the host: `resource.loop_spent` is 100 before the run. The mark
// shows on `shop` for two rounds and is gone on the third round's `shop`: the run, a direct one,
// buys twice, then `buy` taps nothing there, the loop ends and `leave` runs. `buy` was confirmed in
// each round, so the adjustment's two writes are planned in order; the reading of `shop`, made on
// each arrival there, publishes `resource.loop_stock` 20. The rest as `assert_bought_twice` says.
#[test]
fn loop_h_a_direct_run_buys_round_after_round_and_writes_its_end_in_the_diagnostic() {
    let run = direct_run("shop", ReadsTwenty::default(), |_, inputs| match inputs {
        0 | 2 => Vec::new(),
        1 | 3 => vec![(0, [0, 0, 255])],
        4 => vec![(1, [0, 0, 0])],
        _ => vec![(0, [255, 255, 255])],
    });

    assert_bought_twice(&run);
    assert_eq!(run.stock.as_ref().and_then(integer_of), Some(20));
}

// Fix round 1 (the coordinator's ruling 7: the review found the order unproven, both rounds having
// read 20): the same run with its mark on `reward`, which each round arrives on once. The first
// round's `reward` shows a second pixel of red level 30, the second round's one of 40, and the
// mark reads that level: the reading made on each arrival is handed off in its round and joined at
// the run's end in hand-off order, so `resource.loop_stock` holds 40 after the run, the last
// round's reading, published last. The rest is the run above.
#[test]
fn loop_h_two_rounds_that_read_differently_leave_the_last_rounds_reading() {
    let reader = ReadsTwenty {
        stock_from_frame: true,
        ..ReadsTwenty::default()
    };
    let run = direct_run("reward", reader, |_, inputs| match inputs {
        0 | 2 => Vec::new(),
        1 => vec![(0, [0, 0, 255]), (1, [30, 0, 0])],
        3 => vec![(0, [0, 0, 255]), (1, [40, 0, 0])],
        4 => vec![(1, [0, 0, 0])],
        _ => vec![(0, [255, 255, 255])],
    });

    assert_bought_twice(&run);
    let stock = run
        .stock
        .as_ref()
        .expect("resource.loop_stock after the run");
    assert_eq!(integer_of(stock), Some(40), "{stock:?}");
}

// ---- A policy dispatch, through the host's path of a scheduled contained task.

// The policy instance's configured game and server, which a policy run's package declares.
pub(super) const POLICY_GAME: &str = "fixture-game-a";
pub(super) const POLICY_SERVER: &str = "fixture-server-a";
pub(super) const POLICY_TASK: &str = "t_loop";
pub(super) const POLICY_PROCEDURE: &str = "procedure.loop";
const REACHED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLoopRoundsReached.as_str();
// Fix round 2: the pool the capped task consumes, the list it is read from, when that list is read
// (ten seconds before the fixture's time) and how long it stays fresh, as in `gate_477_lf1`.
const LISTED: &str = "pool.listed";
const LIST_KEY: &str = "inventory.list.example_kind_a";
const READ_AT: u64 = POLICY_NOW_UNIX_MS - 10_000;
const FRESH_MS: u64 = 60_000;

// The loop package of the policy instance's game and server: `buy`, `close` and `leave` as above,
// the loop from `buy` to `close`, at most four rounds of a second (fix round 2: more than the
// capped task's three turns), while the mark is present; no mark, no adjustment, no scheduling
// outcome.
fn policy_package() -> Vec<u8> {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.loop.policy",
        "execution_mode": "linear_steps",
        "game": POLICY_GAME,
        "server": POLICY_SERVER,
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
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": POLICY_GAME,
        "server_scope": [POLICY_SERVER],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": 3,
        "loop": {"first": "buy", "last": "close", "rounds": {"at_most": 4}, "round_ms": 1_000,
                 "continue": {"present": "mark/can_buy"}},
        "operations": [
            tap("buy", "shop", "reward"),
            tap("close", "reward", "shop"),
            tap("leave", "shop", "done")
        ]
    });
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": POLICY_GAME,
        "server": POLICY_SERVER,
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", 0, [255, 0, 0]),
            color("page/reward", 0, [0, 0, 255]),
            color("page/done", 0, [255, 255, 255]),
            color("mark/can_buy", 1, [0, 255, 0])
        ]
    });
    let page = |id: &str| {
        json!({"id": format!("{POLICY_GAME}/{id}"), "required": [format!("page/{id}")],
               "optional": [], "forbidden": []})
    };
    let pages = json!({
        "schema_version": "0.3",
        "pages": [page("shop"), page("reward"), page("done")]
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, value) in [
        ("control.json".to_owned(), control),
        (
            "resources/manifest.json".to_owned(),
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json".to_owned(), task),
        (
            format!("resources/recognition/{POLICY_GAME}.{POLICY_SERVER}.pack.json"),
            pack,
        ),
        (
            format!("resources/recognition/{POLICY_GAME}.{POLICY_SERVER}.pages.json"),
            pages,
        ),
    ] {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The fixture catalog declared as `actingcommand.scheduling.v2` (each timeline event with its
// explicit unbounded validity), its one task `t_loop`.
//
// Fix round 2: #506 S3 (register §1.565) tells a dispatch of a task opted in to the schedule values
// of its dispatch `spend_bounded`, false where nothing bounds what it spends, and a loop run told
// so makes the rounds its loop asks for (`unbounded`): the task of before, `gate_411_b8`'s opted in,
// was such a task. Without `capped` the task is the one `gate_506_s3` runs without the opt-in (an
// hourly clock, producing one unit of its pool), whose dispatch carries no schedule value. With
// `capped` it is `gate_477_lf1`'s: due while `pool.listed` holds at least 1000, consuming 400 of it
// a run and reserving 200, producing nothing, the catalog's pools that pool alone and its profiles
// without goals; read at 1400, SS-6 hands its dispatch `run_cap` ⌊(1400 − 200) ÷ 400⌋ = 3.
pub(super) fn policy_catalog(capped: bool) -> CatalogSources {
    let mut sources = policy_sources(1);
    for source in [
        &mut sources.tasks,
        &mut sources.pools,
        &mut sources.activity,
        &mut sources.timeline,
    ] {
        let mut document: serde_json::Value =
            serde_json::from_slice(&source.bytes).expect("fixture document");
        document["schema_version"] = json!(actingcommand_policy::SCHEDULING_SCHEMA_VERSION_V2);
        if let Some(events) = document
            .get_mut("events")
            .and_then(serde_json::Value::as_array_mut)
        {
            for event in events {
                event["validity"] = json!({"from_unix_ms": 0, "until_unix_ms": null});
            }
        }
        if capped {
            if document.get("pools").is_some() {
                document["pools"] = json!([listed_pool()]);
            }
            if let Some(profiles) = document
                .get_mut("profiles")
                .and_then(serde_json::Value::as_array_mut)
            {
                for profile in profiles {
                    profile["goals"] = json!([]);
                }
            }
        }
        source.bytes = serde_json::to_vec_pretty(&document).expect("V2 fixture bytes");
    }
    let mut tasks: serde_json::Value =
        serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
    let mut task = tasks["tasks"][0].clone();
    task["id"] = json!(POLICY_TASK);
    task["procedure_ref"] = json!(POLICY_PROCEDURE);
    if capped {
        task["trigger"] = json!({
            "kind": "resource_projection",
            "pool_id": LISTED,
            "comparison": "greater_than_or_equal",
            "value": 1_000
        });
        task["consumes"] = json!([{
            "pool_id": LISTED,
            "direction": "consume",
            "amount": 400,
            "observation_source": "scan_verified",
            "confidence_milli": 1000
        }]);
        task["produces"] = json!([]);
        task["reserves"] = json!([{"pool_id": LISTED, "at_least": 200}]);
    } else {
        task["trigger"] = json!({
            "kind": "clock",
            "schedule": {"kind": "interval", "clock_source": {"kind": "local"},
                         "every_ms": 3_600_000, "anchor_ms": 0}
        });
    }
    tasks["tasks"] = json!([task]);
    sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("fixture task bytes");
    sources
}

// Fix round 2: `pool.listed`, the policy instance's, read from rows `item_a` × 200 and `item_b` ×
// 400 of its list, valued (`gate_477_lf1`'s pool).
fn listed_pool() -> serde_json::Value {
    json!({
        "id": LISTED,
        "scope": {"kind": "instance", "instance_id": POLICY_INSTANCE_ALIAS},
        "capacity": 10_000,
        "projection": {"kind": "none"},
        "observation": {
            "kind": "list_rows",
            "fact_key": LIST_KEY,
            "key_column": "id",
            "value_column": "count",
            "rows": [{"key": "item_a", "factor": 200}, {"key": "item_b", "factor": 400}]
        },
        "value_source": {"kind": "ledger_fact", "minimum_confidence_milli": 500},
        "group_delay": {"minimum_delay_ms": 60000, "maximum_delay_ms": 300000},
        "valuation": {
            "name": "Fixture",
            "unit": "unit",
            "scale": 1,
            "base_weight_milli": 1000,
            "gap": {"rule": "shortfall_linear", "weight_milli": 100}
        }
    })
}

// Fix round 2: the list of `pool.listed`, `item_a` 3 and `item_b` 2 (so the pool reads 1400), read
// at `READ_AT` and fresh for `FRESH_MS` (`gate_477_lf1`'s reading).
pub(super) fn listed_read() -> FactRecord {
    let row = |key: &str, count: i64| {
        BTreeMap::from([
            ("id".to_owned(), FactScalar::String(key.to_owned())),
            ("count".to_owned(), FactScalar::Integer(count)),
        ])
    };
    let mut record = stored_fact(
        FactScope::Instance {
            instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
        },
        LIST_KEY,
        ContractFactValue::RecordList(vec![row("item_a", 3), row("item_b", 2)]),
        "snapshot:loop-list",
        Vec::new(),
    );
    record.observed_at_unix_ms = READ_AT;
    record.expires_at_unix_ms = Some(READ_AT + FRESH_MS);
    record
}

// A policy run of the loop package, as `gate_411_b8` runs one: a host on the policy instance with
// the package bound to the task's procedure and the catalog of `policy_catalog(capped)` active,
// evaluated at the fixture's time; the dispatch of `t_loop` admitted as the scheduler admits it
// (capacity sampled, its approval recorded) with the reason chain its evaluation recorded, and run
// by the host's own function for a scheduled contained task. Fix round 2: with `capped`, evaluated
// as `gate_477_lf1` evaluates (no pool snapshot, once before the pool's list is read and once after
// it), and its dispatch carries `run_cap` 3; without, it carries neither `run_cap` nor
// `spend_bounded`. The device shows `shop` (its own frame), then `reward` after each odd number of
// inputs, and `done` once `rounds` rounds and `leave` are tapped. The run's receipt state, its rows
// of the phase `loop` and the device's inputs.
fn policy_run(capped: bool, rounds: usize) -> (RuntimeReceiptState, Vec<serde_json::Value>, usize) {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("loop-policy.zip");
    fs::write(&package, policy_package()).expect("write the package");
    let state = Arc::new(FakeState::default());
    let leaves_after = 2 * rounds;
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(move |_: usize, inputs: usize| {
            if inputs > leaves_after {
                vec![(0_usize, [255_u8, 255, 255])]
            } else if inputs % 2 == 1 {
                vec![(0_usize, [0_u8, 0, 255])]
            } else {
                Vec::new()
            }
        }));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let manifest = ProcedureManifest::new([ProcedureBinding::new(
        POLICY_PROCEDURE,
        "operation.observe",
        vec!["after_observation".to_owned()],
    )
    .expect("procedure binding")
    .with_package_path(package.to_string_lossy())])
    .expect("procedure manifest");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    host.activate_policy_catalog(&policy_catalog(capped))
        .expect("activate the catalog");
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let mut resources = policy_resources();
    let time = EvaluationTime {
        unix_ms: POLICY_NOW_UNIX_MS,
        monotonic_ms: POLICY_NOW_UNIX_MS,
    };
    let trigger = if capped {
        PolicyTrigger::Recovery
    } else {
        PolicyTrigger::FactsChanged
    };
    if capped {
        resources.pools.clear();
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample before the list is read");
        host.evaluate_policy_cycle_with_test_inputs(&facts, &resources, time, 7, trigger)
            .expect("evaluate the policy before the list is read")
            .evaluation
            .expect("a full evaluation before the list is read");
        host.publish_list_reading_for_test(listed_read())
            .expect("the pool's list");
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample after the list is read");
    }
    let evaluation: PolicyEvaluation = host
        .evaluate_policy_cycle_with_test_inputs(&facts, &resources, time, 7, trigger)
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == POLICY_TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("a dispatch of {POLICY_TASK}: {evaluation:#?}"))
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    // Fix round 2: what the dispatch carries is what its evaluation recorded; admission refuses a
    // reason chain other than that one.
    let told = chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.is(PolicyCode::PolicyDispatchParameters))
        .map(|reason| &reason.outcome);
    let told_run_cap = told.and_then(|outcome| outcome.value("run_cap"));
    if capped {
        assert_eq!(
            told_run_cap,
            Some(&json!(3)),
            "SS-6 hands the capped task three turns: {chain:?}"
        );
    } else {
        assert!(
            told_run_cap.is_none()
                && told
                    .and_then(|outcome| outcome.value("spend_bounded"))
                    .is_none(),
            "a task not opted in is told neither run_cap nor spend_bounded: {chain:?}"
        );
    }
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    record_policy_approval(&host, &intent);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &chain, &policy_context(&host, &intent), &request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let receipt = host
        .run_scheduled_contained_task(&context, &request)
        .expect("the scheduled run");
    let rows = loop_rows(
        &root,
        &host,
        EventQuery {
            run_id: Some(context.run_id()),
            ..EventQuery::default()
        },
    );
    let inputs = state.input_count.load(Ordering::Acquire);
    let receipt_state = receipt.state();
    host.complete_scheduled_policy_run(&context, &receipt)
        .expect("the run settles");
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the runtime host");
    (receipt_state, rows, inputs)
}

// Fix round 1 (the coordinator's ruling 2: that a policy dispatch is told apart from a direct run
// rested on one line of the host, unproven): through the host's own path of a scheduled contained
// task, a dispatch that carries no `run_cap` makes one round of the four its loop asks for, the
// mark showing all along: the loop ends `contained_task_loop_rounds_reached` (one of one,
// `one_run`) and `leave` runs, three taps. Fix round 2: that dispatch is one of a task not opted in
// to its schedule values, which carries no `spend_bounded` either; and the dispatch that carries
// `run_cap` is one its evaluation hands three turns (`gate_477_lf1`'s task), so it makes three of
// the four (three of three, `run_cap`), seven taps. Neither row reports `requested`, which a direct
// run's would.
#[test]
fn loop_h_a_policy_dispatch_makes_one_round_without_run_cap_and_the_lesser_with_it() {
    for (capped, rounds, source) in [(false, 1, "one_run"), (true, 3, "run_cap")] {
        let case = if capped { "run_cap 3" } else { "no run_cap" };
        let (receipt_state, rows, inputs) = policy_run(capped, rounds);

        assert_eq!(receipt_state, RuntimeReceiptState::Completed, "{case}");
        assert_eq!(inputs, 2 * rounds + 1, "{case}");
        let [row] = rows.as_slice() else {
            panic!("{case}: one row of the phase loop: {rows:?}");
        };
        let outcome = &row["data"]["error"]["outcome"];
        assert_eq!(outcome["code"], REACHED, "{case}: {row}");
        let values = &outcome["values"];
        assert_eq!(values["pack_operation_id"], "buy", "{case}: {row}");
        assert_eq!(
            values["page_id"],
            format!("{POLICY_GAME}/shop"),
            "{case}: {row}"
        );
        assert_eq!(values["count"], rounds, "{case}: {row}");
        assert_eq!(values["limit_count"], rounds, "{case}: {row}");
        assert_eq!(values["rounds_source"], source, "{case}: {row}");
        assert_ne!(values["rounds_source"], "requested", "{case}: {row}");
    }
}

// ---- Workflow #506 S2: a round's select judges by the balance read on its own frame.

// Writes the priced loop package as a zip at `path`: `pick`, a select over one priced card of `shop`
// (the slot of the second pixel, its price read by `count/price`), guarded by the shop page, taps
// it into `reward`; `close` taps from `reward` back to `shop` and `leave` from `shop` to `done`. The
// loop from `pick` to `close`, at most three rounds of a second, reads the mark `balance` on `shop`
// (`count/balance`, two pixels wide); `pick`'s policy takes an open card whose price is at most
// the balance, an unknown dropping it, `none_allowed`.
fn write_select_package(path: &Path) {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.loop.priced",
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
    let layout = json!({
        "id": "layout/offers", "page_id": "neutral/shop", "kind": "fixed_slots",
        "features": [{"name": "price", "value": "ocr_integer",
                      "integer": {"min": 0, "max": 1000, "minimum_confidence_milli": 800}}],
        "slots": [{"rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                   "click": {"x": 1, "y": 0, "width": 1, "height": 1},
                   "targets": {"price": "count/price"}}]
    });
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": 3,
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "task_bought", "effect": "no_designated_effect",
             "terminal_pages": ["done"]}
        ]},
        "loop": {"first": "pick", "last": "close", "rounds": {"at_most": 3}, "round_ms": 1_000,
                 "reads": ["balance"]},
        "candidate_layouts": [layout.clone()],
        "operations": [
            {"id": "pick", "from": "shop", "to": "reward",
             "expect_after": {"page_id": "reward", "timeout_ms": 1_000},
             "guard": {"page_id": "shop", "target_id": "page/shop",
                       "expected_rect": {"x": 0, "y": 0, "width": 1, "height": 1},
                       "color_probe": "page/shop"},
             "select": {"layout_id": "layout/offers",
                        "policy": {"path": "policies/select.json"}}},
            tap("close", "reward", "shop"),
            tap("leave", "shop", "done")
        ],
        "resource_readings": [{
            "id": "balance", "fact_key": BALANCE_KEY, "page_id": "shop",
            "target_id": "count/balance", "trim": "whitespace_v1",
            "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
            "minimum_confidence_milli": 900, "valid_for_ms": 60000
        }]
    });
    let policy = json!({
        "schema_version": "actingcommand.selection-policy.v1",
        "policy_id": "priced",
        "applies_to": {
            "candidate_layout_id": "layout/offers",
            "outcome_keys": {"selected": "offer_selected", "empty": "offer_empty",
                             "insufficient": "offer_insufficient",
                             "ambiguous": "offer_ambiguous", "unknown": "offer_unknown"}
        },
        "fields": [{"name": "price", "value_type": {"type": "integer"}}],
        "facts": [{"fact_key": BALANCE_KEY, "value_type": {"type": "integer"},
                   "max_age_ms": 60_000, "minimum_confidence_milli": 900}],
        "gates": [{"gate_id": "affordable",
                   "predicate": {"kind": "integer_compare",
                                 "left": {"source": "field", "field": "price"}, "op": "le",
                                 "right": {"source": "fact", "fact_key": BALANCE_KEY}},
                   "on_unknown": {"kind": "drop_candidate"}}],
        "scoring": [],
        "selection": {"mode": "none_allowed", "required_count": 1},
        "tie_break": [{"kind": "candidate_id", "direction": "lowest_first"}]
    });
    let color = |id: &str, x: u32, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": x, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let ocr = |id: &str, x: u32, width: u32| {
        json!({"type": "ocr", "id": id, "region": {"x": x, "y": 0, "width": width, "height": 1},
               "languages": ["en"], "timeout_ms": 1000, "match_mode": "exact", "expected": ["0"],
               "case_sensitive": false, "minimum_confidence": 0.9,
               "model_ref": "PP-OCRv6_medium", "model_sha256": "a".repeat(64)})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", 0, [255, 0, 0]),
            color("page/reward", 0, [0, 0, 255]),
            color("page/done", 0, [255, 255, 255]),
            ocr("count/price", 1, 1),
            ocr("count/balance", 0, 2)
        ],
        "candidate_layouts": [layout]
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
        ("resources/operations/task/policies/select.json", policy),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
    ] {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    fs::write(path, zip.finish().expect("finish package").into_inner()).expect("write the package");
}

// The instance's record of the balance before the run: 100, observed a second ago, valid for an
// hour (as `spent_before_the_run`).
fn balance_before_the_run() -> FactRecord {
    let mut record = spent_before_the_run();
    record.key = BALANCE_KEY.to_owned();
    record.source_snapshot_id = format!("snapshot:before:{BALANCE_KEY}");
    record
}

// Rulings 2 and 4, through the host: the instance holds the balance 100 before the run. The run, a
// direct one, starts on `shop` showing a balance of 30: `pick` judges the mark on that frame and
// taps the card of 20. After `close` the shop shows 10: the card is no longer affordable, `pick`
// decides `empty` with nothing unknown, the loop ends `contained_task_loop_condition_not_met`
// (`pick`, `shop`, one round of three, `requested`) and `leave` runs: Completed on `done` after four
// steps and three taps. Held to the store's 100, the second round would have bought again. The
// round's readings are stored and published nowhere: the run's end publishes the mark's readings
// of the two frames it reached `shop` on, the last last, so the instance holds 10, written by the
// mark. Adapted by fix round 1 (the coordinator's ruling 2): what each round judged by is a row of
// the run's task diagnostic of the phase `loop` before the loop's end: round 1's
// `contained_task_loop_round_read` (`pick`, `shop`, round 1, the balance 30 at the reader's
// confidence, a capture time) and round 2's (round 2, 10), then the end.
#[test]
fn loop_h_s2_a_round_judges_by_its_own_balance_and_the_end_publishes_the_last_reading() {
    let reader = ReadsTwenty {
        stock_from_frame: true,
        targets_read: true,
    };
    let run = direct_run_of(
        &write_select_package,
        vec![balance_before_the_run()],
        reader,
        |_, inputs| match inputs {
            0 => vec![(1, [30, 0, 0])],
            1 => vec![(0, [0, 0, 255])],
            2 => vec![(1, [10, 0, 0])],
            _ => vec![(0, [255, 255, 255])],
        },
    );

    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt.outcome()
    );
    assert!(
        matches!(
            run.receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                final_page: Some(page),
                executed_steps: 4,
                ..
            }) if page == "neutral/done"
        ),
        "{:?}",
        run.receipt.result()
    );
    assert_eq!(run.inputs, 3);
    let [first, second, row] = run.rows.as_slice() else {
        panic!(
            "two rows of the rounds and one of the end, of the phase loop: {:?}",
            run.rows
        );
    };
    for (judged, round, read) in [(first, 1, 30), (second, 2, 10)] {
        let outcome = &judged["data"]["error"]["outcome"];
        assert_eq!(outcome["code"], ROUND_READ, "{judged}");
        let values = &outcome["values"];
        assert_eq!(values["pack_operation_id"], "pick", "{judged}");
        assert_eq!(values["page_id"], "neutral/shop", "{judged}");
        assert_eq!(values["count"], round, "{judged}");
        assert!(values["observed_at_unix_ms"].is_u64(), "{judged}");
        assert_eq!(
            values["round_readings"],
            json!([{"reading_id": "balance", "fact_key": BALANCE_KEY,
                    "reading_value": format!("{{\"type\":\"integer\",\"value\":{read}}}"),
                    "score_milli": actingcommand_contract::ocr_confidence_milli(Some(0.99))}]),
            "{judged}"
        );
    }
    let outcome = &row["data"]["error"]["outcome"];
    assert_eq!(outcome["code"], NOT_MET, "{row}");
    let values = &outcome["values"];
    assert_eq!(values["pack_operation_id"], "pick", "{row}");
    assert_eq!(values["page_id"], "neutral/shop", "{row}");
    assert_eq!(values["count"], 1, "{row}");
    assert_eq!(values["limit_count"], 3, "{row}");
    assert_eq!(values["rounds_source"], "requested", "{row}");
    let balance = run
        .balance
        .as_ref()
        .expect("resource.loop_balance after the run");
    assert_eq!(integer_of(balance), Some(10), "{balance:?}");
    assert_eq!(balance.source_detector, "resource_reading:task/balance");
}

// ---- Workflow #506 S4 (0.12.108; register §1.572; contracts/linear-steps.md, "The maximum"): a
// press of a dialog's maximum, through the host.

const SPEND_REFUSED: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskSpendUnboundedRefused
        .as_str();

// The maximum package of `game` and `server`: `open` taps from `shop` into `reward`, `max` presses
// the dialog's maximum on `reward` (a trusted point at the second pixel that stays there,
// `{"maximum": true}`), `leave` taps from `reward` to `done`; no loop, no mark, no scheduling
// outcome.
fn maximum_package(game: &str, server: &str) -> Vec<u8> {
    let space = json!({"width": 2, "height": 1});
    let control = json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.maximum.buy",
        "execution_mode": "linear_steps",
        "game": game,
        "server": server,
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
    let mut maximum = tap("max", "reward", "reward");
    maximum["presses"] = json!({"maximum": true});
    let task = json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": game,
        "server_scope": [server],
        "coordinate_space": space,
        "entry_page": "shop",
        "target_page": "done",
        "max_steps": 3,
        "operations": [tap("open", "shop", "reward"), maximum, tap("leave", "reward", "done")]
    });
    let color = |id: &str, expected: [u8; 3]| {
        json!({"type": "color", "id": id,
               "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": expected})
    };
    let pack = json!({
        "schema_version": "0.7",
        "game": game,
        "server": server,
        "coordinate_space": space,
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            color("page/shop", [255, 0, 0]),
            color("page/reward", [0, 0, 255]),
            color("page/done", [255, 255, 255])
        ]
    });
    let page = |id: &str| {
        json!({"id": format!("{game}/{id}"), "required": [format!("page/{id}")],
               "optional": [], "forbidden": []})
    };
    let pages = json!({
        "schema_version": "0.3",
        "pages": [page("shop"), page("reward"), page("done")]
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, value) in [
        ("control.json".to_owned(), control),
        (
            "resources/manifest.json".to_owned(),
            json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json".to_owned(), task),
        (
            format!("resources/recognition/{game}.{server}.pack.json"),
            pack,
        ),
        (
            format!("resources/recognition/{game}.{server}.pages.json"),
            pages,
        ),
    ] {
        zip.start_file(name, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&value).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish package").into_inner()
}

// The device of the maximum package over its own frame (`shop`): `reward` after one and two inputs
// (`open`, then `max`'s press), `done` after three.
fn maximum_screens(_: usize, inputs: usize) -> Vec<(usize, [u8; 3])> {
    match inputs {
        0 => Vec::new(),
        1 | 2 => vec![(0, [0, 0, 255])],
        _ => vec![(0, [255, 255, 255])],
    }
}

// Rulings 1 and 2, through the host: a direct run of the maximum package (`requested`) presses the
// maximum once: Completed on `done` after three steps and three taps, no row of the phase `loop`.
#[test]
fn s4_h_a_direct_run_presses_the_maximum_once() {
    let run = direct_run_of(
        &|path: &Path| {
            fs::write(path, maximum_package("neutral", "test")).expect("write the package");
        },
        Vec::new(),
        ReadsTwenty::default(),
        maximum_screens,
    );

    assert_eq!(
        run.receipt.state(),
        RuntimeReceiptState::Completed,
        "{:?}",
        run.receipt.outcome()
    );
    assert!(
        matches!(
            run.receipt.result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                final_page: Some(page),
                executed_steps: 3,
                ..
            }) if page == "neutral/done"
        ),
        "{:?}",
        run.receipt.result()
    );
    assert_eq!(run.inputs, 3);
    assert!(run.rows.is_empty(), "{:?}", run.rows);
}

// What a policy run of the maximum package left: the receipt's state where the scheduled run
// returned one (a run that failed returns its failure), the codes of the ledger's failed terminals
// in order, the device's inputs and captures during the run, and the ledger's effect intents.
struct MaximumPolicyRun {
    receipt_state: Option<RuntimeReceiptState>,
    failed: Vec<String>,
    inputs: usize,
    captures: usize,
    intents: usize,
}

// A policy run of the maximum package of the policy instance's game and server, as `policy_run`
// runs the loop package: `policy_catalog(capped)`'s task, with `dispatch_parameters: true` where
// `opted_in`, its dispatch admitted with the reason chain its evaluation recorded and run by the
// host's own function for a scheduled contained task. What the dispatch carries is asserted as the
// fixture's: the capped task `run_cap` 3; the opted-in task, which nothing bounds, `spend_bounded`
// false and no `run_cap`; the plain task neither.
fn maximum_policy_run(capped: bool, opted_in: bool) -> MaximumPolicyRun {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("maximum-policy.zip");
    fs::write(&package, maximum_package(POLICY_GAME, POLICY_SERVER)).expect("write the package");
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") = Some(Arc::new(maximum_screens));
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let manifest = ProcedureManifest::new([ProcedureBinding::new(
        POLICY_PROCEDURE,
        "operation.observe",
        vec!["after_observation".to_owned()],
    )
    .expect("procedure binding")
    .with_package_path(package.to_string_lossy())])
    .expect("procedure manifest");
    let host = RuntimeHost::start(
        config(&root)
            .with_runtime_clock(clock.clone())
            .with_procedure_manifest(manifest),
        Arc::new(
            FakeProvider::one(POLICY_INSTANCE_ALIAS, instance_id(), Arc::clone(&state))
                .fixture_simulation(),
        ),
    )
    .expect("runtime host");
    let mut sources = policy_catalog(capped);
    if opted_in {
        let mut tasks: serde_json::Value =
            serde_json::from_slice(&sources.tasks.bytes).expect("fixture tasks");
        tasks["tasks"][0]["dispatch_parameters"] = json!(true);
        sources.tasks.bytes = serde_json::to_vec_pretty(&tasks).expect("fixture task bytes");
    }
    host.activate_policy_catalog(&sources)
        .expect("activate the catalog");
    let mut facts = policy_facts();
    facts.outcomes.clear();
    let mut resources = policy_resources();
    let time = EvaluationTime {
        unix_ms: POLICY_NOW_UNIX_MS,
        monotonic_ms: POLICY_NOW_UNIX_MS,
    };
    let trigger = if capped {
        PolicyTrigger::Recovery
    } else {
        PolicyTrigger::FactsChanged
    };
    if capped {
        resources.pools.clear();
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample before the list is read");
        host.evaluate_policy_cycle_with_test_inputs(&facts, &resources, time, 7, trigger)
            .expect("evaluate the policy before the list is read")
            .evaluation
            .expect("a full evaluation before the list is read");
        host.publish_list_reading_for_test(listed_read())
            .expect("the pool's list");
        host.capacity_sampler_for_test().expect("capacity owner")()
            .expect("capacity sample after the list is read");
    }
    let evaluation: PolicyEvaluation = host
        .evaluate_policy_cycle_with_test_inputs(&facts, &resources, time, 7, trigger)
        .expect("evaluate the policy")
        .evaluation
        .expect("a full evaluation");
    let intent = evaluation
        .dispatch_intents
        .iter()
        .find(|intent| intent.task_id == POLICY_TASK && intent.instance_id == POLICY_INSTANCE_ALIAS)
        .unwrap_or_else(|| panic!("a dispatch of {POLICY_TASK}: {evaluation:#?}"))
        .clone();
    let chain = evaluation
        .reason_chains
        .iter()
        .find(|chain| chain.id == intent.reason_chain_id)
        .expect("the intent's reason chain")
        .clone();
    let told = chain
        .reasons
        .iter()
        .find(|reason| reason.outcome.is(PolicyCode::PolicyDispatchParameters))
        .map(|reason| &reason.outcome);
    let told_value = |key: &str| told.and_then(|outcome| outcome.value(key)).cloned();
    let expected = match (capped, opted_in) {
        (true, _) => (Some(json!(3)), None),
        (false, true) => (None, Some(json!(false))),
        (false, false) => (None, None),
    };
    assert_eq!(
        (told_value("run_cap"), told_value("spend_bounded")),
        expected,
        "what the dispatch is told: {chain:?}"
    );
    host.capacity_sampler_for_test().expect("capacity owner")()
        .expect("capacity sample at the admission time");
    record_policy_approval(&host, &intent);
    let request = ContainedTaskRequest::new(package.to_string_lossy().into_owned())
        .expect("contained task request");
    let PolicyDispatchAdmission::Granted { context } = host
        .admit_scheduled_policy_dispatch(&intent, &chain, &policy_context(&host, &intent), &request)
        .expect("policy admission")
    else {
        panic!("expected one policy run context")
    };
    let captures_before = state.capture_count.load(Ordering::Acquire);
    let result = host.run_scheduled_contained_task(&context, &request);
    let inputs = state.input_count.load(Ordering::Acquire);
    let captures = state.capture_count.load(Ordering::Acquire) - captures_before;
    let receipt_state = match result {
        Ok(receipt) => {
            let receipt_state = receipt.state();
            host.complete_scheduled_policy_run(&context, &receipt)
                .expect("the run settles");
            Some(receipt_state)
        }
        Err(error) => {
            assert!(!error.is_fatal(), "{error:?}");
            None
        }
    };
    let mut events = super::instance_workers::all_events(&host);
    events.sort_by_key(PersistedEvent::sequence);
    let failed = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskFailed)
        .filter_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::TerminalCommitted {
                    outcome: Some(outcome),
                    ..
                } => Some(outcome.code().as_str().to_owned()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let intents = events
        .iter()
        .filter(|event| event.event_type() == EventType::TaskEffectIntent)
        .count();
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the runtime host");
    MaximumPolicyRun {
        receipt_state,
        failed,
        inputs,
        captures,
        intents,
    }
}

// Rulings 2 and 3, through the host's own path of a scheduled contained task: a dispatch of a task
// that opts in to its dispatch's values and that nothing bounds is told `spend_bounded` false
// (`unbounded`), and its run presses the maximum: Completed, three taps, three effect intents, no
// failed terminal. A dispatch told neither (a task that does not opt in) and one told `run_cap` 3
// are each refused once the run's start is recorded: the run's failed terminal is
// `contained_task_spend_unbounded_refused`, and nothing touched the device: no capture, no tap, no
// effect intent on the ledger.
#[test]
fn s4_h_a_scheduled_run_presses_the_maximum_only_where_it_is_told_nothing_bounds_it() {
    let pressed = maximum_policy_run(false, true);
    assert_eq!(pressed.receipt_state, Some(RuntimeReceiptState::Completed));
    assert_eq!(pressed.inputs, 3);
    assert_eq!(pressed.intents, 3);
    assert!(pressed.failed.is_empty(), "{:?}", pressed.failed);

    for (case, capped) in [("told neither", false), ("told run_cap 3", true)] {
        let refused = maximum_policy_run(capped, false);
        assert_eq!(refused.receipt_state, None, "{case}");
        assert_eq!(
            refused.failed.last().map(String::as_str),
            Some(SPEND_REFUSED),
            "{case}: {:?}",
            refused.failed
        );
        assert_eq!(refused.captures, 0, "{case}");
        assert_eq!(refused.inputs, 0, "{case}");
        assert_eq!(refused.intents, 0, "{case}");
    }
}
