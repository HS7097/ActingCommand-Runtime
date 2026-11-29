// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #506 S5, fix round 1 (0.12.107; register §1.571; contracts/resource-readings.md, "A
// check that stands for the number"), the host: a run whose terminal page shows the mark of a
// reading's check writes the check's evaluation as a task diagnostic target row of the phase
// `post_admission` (the host's `diagnostic_reading_check`) and publishes the number the check
// stands for, though the count's own text is no number. The fake device is the READ-1 host gate's:
// `home`, and after one tap `terminal`. The scripted OCR provider reads the check's one-pixel
// region as its mark on `terminal`, and the count's two-pixel region as an unreadable text. Every
// text is made up.

use super::*;

const S5_ALIAS: &str = "neutral.instance";
const S5_KEY: &str = "resource.k1";
const STAMP: &str = "STAMP-ON";

// The check's region (one pixel wide) reads `STAMP-ON` on the terminal page and `OFF` elsewhere;
// the count's region (the whole frame) reads `##`. Every read is at confidence 0.99.
#[derive(Debug, Default)]
struct StampedCount;

impl StampedCount {
    fn result(request: &OcrProviderRequest<'_>) -> OcrProviderResult {
        let terminal = request.frame.rgb8_pixels.get(..3) == Some([0_u8, 0, 255].as_slice());
        let text = String::from(match (request.region.width, terminal) {
            (1, true) => STAMP,
            (1, false) => "OFF",
            _ => "##",
        });
        OcrProviderResult {
            ppocr_diagnostics: Vec::new(),
            text: text.clone(),
            blocks: vec![actingcommand_recognition_pack::OcrProviderTextBlock {
                text,
                rect: request.region,
                confidence: Some(0.99),
            }],
            confidence: Some(0.99),
            detection: None,
        }
    }
}

impl VisionProvider for StampedCount {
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
        Ok(Self::result(&request))
    }

    fn read_text_with_execution_evidence(
        &self,
        request: OcrProviderRequest<'_>,
    ) -> Result<actingcommand_recognition_pack::OcrProviderObservation, VisionProviderError> {
        use actingcommand_recognition_pack::{
            OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
        };
        Ok(OcrProviderObservation {
            result: Self::result(&request),
            execution: Some(OcrProviderExecutionEvidence {
                invocation_id: "reading-ocr".to_owned(),
                session_id: "reading-session".to_owned(),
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

// READ-1's guarded tap from `home` to `terminal`, whose page names the check `check/stamp` as an
// optional target; the mark `k1` reads the whole page and declares that the check stands for 0.
fn stamped_package() -> Vec<u8> {
    let ocr = |id: &str, width: u32, x: u32, expected: &str| {
        serde_json::json!({
            "type": "ocr", "id": id,
            "region": {"x": x, "y": 0, "width": width, "height": 1}, "languages": ["en"],
            "timeout_ms": 1000, "match_mode": "exact", "expected": [expected],
            "case_sensitive": false, "minimum_confidence": 0.0,
            "model_ref": "PP-OCRv6_medium",
            "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
        })
    };
    let task = serde_json::json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "scheduling_outcome": {"mappings": [
            {"outcome_key": "read", "effect": "no_designated_effect",
             "terminal_pages": ["terminal"]}
        ]},
        "operations": [{
            "id": "open_terminal",
            "from": "home",
            "to": "terminal",
            "click": {"kind": "point", "x": 1, "y": 0},
            "guard": {
                "page_id": "home",
                "target_id": "guard/ready",
                "expected_rect": {"x": 1, "y": 0, "width": 1, "height": 1},
                "color_probe": "guard/ready"
            },
            "retryable": false
        }],
        "resource_readings": [{
            "id": "k1", "fact_key": S5_KEY, "page_id": "terminal", "target_id": "count/page",
            "trim": "whitespace_v1",
            "value": {"type": "unsigned_integer", "min": 0, "max": 999},
            "minimum_confidence_milli": 900, "valid_for_ms": 60000,
            "when_seen": [{"target_id": "check/stamp", "value": 0}]
        }]
    });
    let control = serde_json::json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": "neutral.reading.task",
        "execution_mode": "navigable_route",
        "game": "neutral",
        "server": "test",
        "resolution": {"width": 2, "height": 1},
        "entry_task_id": "task",
        "capture_interval_ms": 1,
        "step_timeout_ms": 50,
        "timeout_ms": 5000,
        "max_steps": 2
    });
    let pack = serde_json::json!({
        "schema_version": "0.7",
        "game": "neutral",
        "server": "test",
        "coordinate_space": {"width": 2, "height": 1},
        "defaults": {"color_max_distance": 0.0},
        "targets": [
            {"type": "color", "id": "page/home",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [255, 0, 0]},
            {"type": "color", "id": "page/terminal",
             "region": {"x": 0, "y": 0, "width": 1, "height": 1}, "expected": [0, 0, 255]},
            {"type": "color", "id": "guard/ready",
             "region": {"x": 1, "y": 0, "width": 1, "height": 1}, "expected": [0, 255, 0]},
            ocr("count/page", 2, 0, "0"),
            ocr("check/stamp", 1, 1, STAMP)
        ]
    });
    let pages = serde_json::json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"],
             "optional": ["check/stamp"], "forbidden": []}
        ]
    });
    let files = [
        ("control.json", control),
        (
            "resources/manifest.json",
            serde_json::json!({"schema_version": "0.3", "entry_task_id": "task"}),
        ),
        ("resources/operations/task/task.json", task),
        ("resources/recognition/neutral.test.pack.json", pack),
        ("resources/recognition/neutral.test.pages.json", pages),
    ];
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in files {
        zip.start_file(path, options).expect("package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("package JSON"))
            .expect("package content");
    }
    zip.finish().expect("finish the package").into_inner()
}

// Every task diagnostic record of the run `correlation_id`.
fn diagnostic_records(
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
        .clone()
}

// Fix round 1, the host's diagnostic row of a mark's check: one manual run reaches `terminal`,
// where the check passes; the run completes, the mark's key holds 0 (the number the check stands
// for, where the count's text `##` is no number), and the run's diagnostic holds the check's
// evaluation as a target row of the phase `post_admission` that names it and says it passed.
#[test]
fn s5_h_a_run_writes_the_marks_check_as_a_post_admission_target_row() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("stamped.zip");
    fs::write(&package, stamped_package()).expect("write the package");
    let state = Arc::new(FakeState::default());
    // As READ-1's: a device instance whose display of the package's 2x1 is observed, showing
    // `terminal` after one input.
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    state
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(S5_ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(Arc::new(StampedCount)),
        ),
    )
    .expect("runtime host");

    let mut client = TestClient::connect(&host);
    client.set_receipt_read_timeout();
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let correlation_id = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            S5_ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("task request"),
        ),
    );
    let receipt = client.send(&request);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the run's outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        host.fatal_error()
    );

    let reading = host
        .instance_fact_snapshot(InstanceFactContext {
            instance_id: S5_ALIAS.to_owned(),
            server_id: "test".to_owned(),
            game_id: "neutral".to_owned(),
        })
        .expect("instance facts")
        .records
        .into_iter()
        .find(|record| record.key == S5_KEY)
        .unwrap_or_else(|| panic!("no record of {S5_KEY}"));
    assert_eq!(
        reading.content,
        FactContent::Inline {
            value: ContractFactValue::Integer(0)
        }
    );

    let records = diagnostic_records(&root, &host, correlation_id);
    let checks = records
        .iter()
        .filter(|record| {
            record["kind"] == "target"
                && record["data"]["id"] == "check/stamp"
                && record["data"]["source"]["phase"] == "post_admission"
        })
        .collect::<Vec<_>>();
    assert!(
        !checks.is_empty(),
        "the check's post-admission row: {records:?}"
    );
    assert!(
        checks.iter().all(|record| record["data"]["passed"] == true),
        "{checks:?}"
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    drop(client);
    host.close().expect("close the host");
}
