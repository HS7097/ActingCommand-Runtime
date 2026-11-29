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

use super::*;
use serde_json::json;

const ALIAS: &str = "neutral.instance";
const SPENT_KEY: &str = "resource.loop_spent";
const STOCK_KEY: &str = "resource.loop_stock";
const NOT_MET: &str =
    actingcommand_execution_kernel::ExecutionKernelCode::ContainedTaskLoopConditionNotMet.as_str();

// Every OCR region reads "20" at confidence 0.99, with the execution evidence a reading and an
// adjustment's amount ask for (K2's reader).
#[derive(Debug, Default)]
struct ReadsTwenty;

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
        _request: OcrProviderRequest<'_>,
    ) -> Result<OcrProviderResult, VisionProviderError> {
        Err(VisionProviderError::new(
            VisionProviderErrorCode::Unavailable,
            "readings request execution evidence",
        ))
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<actingcommand_recognition_pack::OcrProviderObservation, VisionProviderError> {
        use actingcommand_recognition_pack::{
            OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
            OcrProviderTextBlock,
        };
        let text = "20".to_owned();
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
// rounds of a second, while the mark is present; the mark `stock` on `shop`, the adjustment `spent`
// of `buy`, and the mapping of `done`.
fn write_package(path: &Path) {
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
            "id": "stock", "fact_key": STOCK_KEY, "page_id": "shop",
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

// The task diagnostic rows of the run `correlation_id` of the phase `loop`.
fn loop_rows(
    root: &TempDir,
    host: &RuntimeHost,
    correlation_id: CorrelationId,
) -> Vec<serde_json::Value> {
    let mut client = TestClient::connect(host);
    let events = projected_events(
        &mut client,
        EventQuery {
            correlation_id: Some(correlation_id),
            ..EventQuery::default()
        },
    );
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

// Rulings 2, 4, 5 and 6, through the host: `resource.loop_spent` is 100 before the run. The mark
// shows on `shop` for two rounds and is gone on the third round's `shop`: the run, a direct one,
// buys twice, then `buy` taps nothing there, the loop ends and `leave` runs. Completed on `done`
// after six steps and five taps. `buy` was confirmed in each round, so the adjustment's two writes
// are planned in order: `resource.loop_spent` ends at 60 (100 less 20, less 20), written by the
// adjustment; the reading of `shop`, made on each arrival there, publishes `resource.loop_stock` 20.
// The run's task diagnostic holds one row of the phase `loop`:
// `contained_task_loop_condition_not_met`, naming `buy`, `shop`, two rounds made of three and
// `requested`.
#[test]
fn loop_h_a_direct_run_buys_round_after_round_and_writes_its_end_in_the_diagnostic() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("loop-buy.zip");
    write_package(&package);
    let state = Arc::new(FakeState::default());
    *state.pixel_script.lock().expect("pixel script") =
        Some(Arc::new(|_: usize, inputs: usize| match inputs {
            0 | 2 => Vec::new(),
            1 | 3 => vec![(0_usize, [0_u8, 0, 255])],
            4 => vec![(1_usize, [0_u8, 0, 0])],
            _ => vec![(0_usize, [255_u8, 255, 255])],
        }));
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
                .with_vision_provider(Arc::new(ReadsTwenty)),
        ),
    )
    .expect("runtime host");
    host.publish_fact(spent_before_the_run())
        .expect("publish resource.loop_spent");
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
    let rows = loop_rows(&root, &host, correlation_id);
    let spent = record_of(&host, SPENT_KEY);
    let stock = record_of(&host, STOCK_KEY);
    let inputs = state.input_count.load(Ordering::Acquire);
    assert!(
        host.fatal_error().expect("runtime health").is_none(),
        "{:?}",
        host.fatal_error()
    );
    drop(client);
    host.close().expect("close the host");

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
                executed_steps: 6,
                ..
            }) if page == "neutral/done"
        ),
        "{:?}",
        receipt.result()
    );
    assert_eq!(inputs, 5);
    let spent = spent.expect("resource.loop_spent after the run");
    assert_eq!(integer_of(&spent), Some(60));
    assert_eq!(spent.source_detector, "resource_adjustment:task/spent");
    assert_eq!(stock.as_ref().and_then(integer_of), Some(20));
    let [row] = rows.as_slice() else {
        panic!("one row of the phase loop: {rows:?}");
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
