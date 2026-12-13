// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #384 D2-S2 (`rd-1009/d2/model-d2-fact-refresh.md` v1.4.2 §8, the host halves of rows
// T9, T10, T12, T14 and T34): a binding to a package that is no reader is refused with its
// reader problem; readings are published on the frames they were taken on, and a mark that
// gives no reading leaves the key's earlier record and is a warning row of the task diagnostic;
// a mark whose key the configuration claims is refused, and a start runs without it; a realistic
// fact no reader marks is a warning. Every expected value comes from the model rows named on
// each test.

use super::*;

const READING_ALIAS: &str = "neutral.instance";
const READING_PACKAGE_ID: &str = "neutral.reading.task";
const UNRESOLVED: &str = "contained_task_resource_reading_unresolved";
// MARK-LOUD: the host's record of a reading a run read again.
const RECOVERED: &str = "contained_task_resource_reading_recovered";

// Reads 120 on the home page and 35 on the terminal page, at confidence 0.99, or 0.5 on the
// terminal page while `terminal_low` is set. MARK-LOUD: while `terminal_unparsed` is set, the
// terminal page reads `x`, no integer.
#[derive(Debug, Default)]
struct ReadingNumbers {
    terminal_low: AtomicBool,
    terminal_unparsed: AtomicBool,
}

impl VisionProvider for ReadingNumbers {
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
        let terminal = request.frame.rgb8_pixels.get(..3) == Some([0_u8, 0, 255].as_slice());
        let text = String::from(
            if terminal && self.terminal_unparsed.load(Ordering::Acquire) {
                "x"
            } else if terminal {
                "35"
            } else {
                "120"
            },
        );
        let confidence = if terminal && self.terminal_low.load(Ordering::Acquire) {
            0.5
        } else {
            0.99
        };
        Ok(OcrProviderObservation {
            result: OcrProviderResult {
                ppocr_diagnostics: Vec::new(),
                text: text.clone(),
                blocks: vec![OcrProviderTextBlock {
                    text,
                    rect: request.region,
                    confidence: Some(confidence),
                }],
                confidence: Some(confidence),
                detection: None,
            },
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

fn reading_ocr_target(id: &str, region: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "type": "ocr", "id": id, "region": region, "languages": ["en"], "timeout_ms": 1000,
        "match_mode": "exact", "expected": ["0"], "case_sensitive": false,
        "minimum_confidence": 0.0, "model_ref": "PP-OCRv6_medium",
        "model_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    })
}

fn reading_mark(id: &str, page: &str, target: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id, "fact_key": format!("resource.{id}"), "page_id": page, "target_id": target,
        "trim": "whitespace_v1",
        "value": {"type": "unsigned_integer", "min": 0, "max": 100000},
        "minimum_confidence_milli": 900, "valid_for_ms": 60000
    })
}

// A guarded tap from `home` to `terminal`; with `marks`, the home page's region `k1` and the
// terminal page's whole page `k2`; with `designated`, the tap is the designated operation.
fn reading_package(designated: bool, marks: bool) -> Vec<u8> {
    let outcome = if designated {
        serde_json::json!({"designated_operation": "open_terminal", "mappings": [
            {"outcome_key": "read_done", "effect": "designated_effect_completed",
             "terminal_pages": ["terminal"]},
            {"outcome_key": "read_skipped", "effect": "no_designated_effect",
             "terminal_pages": ["terminal"]}
        ]})
    } else {
        serde_json::json!({"mappings": [
            {"outcome_key": "read", "effect": "no_designated_effect",
             "terminal_pages": ["terminal"]}
        ]})
    };
    let mut task = serde_json::json!({
        "schema_version": "0.9",
        "task_id": "task",
        "game": "neutral",
        "server_scope": ["test"],
        "coordinate_space": {"width": 2, "height": 1},
        "entry_page": "home",
        "target_page": "terminal",
        "scheduling_outcome": outcome,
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
        }]
    });
    if marks {
        task["resource_readings"] = serde_json::json!([
            reading_mark("k1", "home", "count/head"),
            reading_mark("k2", "terminal", "count/page")
        ]);
    }
    let control = serde_json::json!({
        "schema_version": "Lab-1y.control.v2",
        "package_id": READING_PACKAGE_ID,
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
            reading_ocr_target("count/head", serde_json::json!({"x": 1, "y": 0, "width": 1, "height": 1})),
            reading_ocr_target("count/page", serde_json::json!({"x": 0, "y": 0, "width": 2, "height": 1}))
        ]
    });
    let pages = serde_json::json!({
        "schema_version": "0.3",
        "pages": [
            {"id": "neutral/home", "required": ["page/home"], "optional": [], "forbidden": []},
            {"id": "neutral/terminal", "required": ["page/terminal"], "optional": [],
             "forbidden": []}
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
    let cursor = Cursor::new(Vec::new());
    let mut zip = ZipWriter::new(cursor);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (path, contents) in files {
        zip.start_file(path, options)
            .expect("reading package entry");
        zip.write_all(&serde_json::to_vec(&contents).expect("reading package JSON"))
            .expect("reading package content");
    }
    zip.finish().expect("finish reading package").into_inner()
}

fn reading_descriptor(
    designated: bool,
    marks: bool,
) -> actingcommand_execution_kernel::TaskPackageDescriptor {
    let bytes = reading_package(designated, marks);
    PreparedContainedTask::load_with_vision_provider(
        READING_ALIAS,
        &bytes,
        Arc::new(ReadingNumbers::default()),
    )
    .expect("the reading package is admitted")
    .package_descriptor()
}

fn reader_problem(outcome: &actingcommand_contract::outcome::Outcome) -> Option<&str> {
    outcome
        .value("reader_problem")
        .and_then(serde_json::Value::as_str)
}

// T9 (D2M:589; §3.10), the code: a binding to a package with a designated operation is
// `fact_reader_binding_invalid(reader_problem=designated_operation)`, to one without marks
// `no_marks`; a package that taps into a page and reads it is a reader.
#[test]
fn d2s2_t9_a_binding_to_a_package_that_is_no_reader_is_invalid() {
    let path = Path::new("packages").join("reader");
    for (designated, marks, problem) in [
        (true, true, "designated_operation"),
        (false, false, "no_marks"),
    ] {
        let refused = recognition_binding_qualification(
            "node.a",
            &path,
            &reading_descriptor(designated, marks),
        )
        .expect_err("the package is no reader");
        assert_eq!(
            refused.code().as_str(),
            HostCode::FactReaderBindingInvalid.as_str()
        );
        assert_eq!(
            refused.category(),
            actingcommand_contract::outcome::Category::Error
        );
        assert_eq!(reader_problem(&refused), Some(problem));
        assert_eq!(
            refused.value("package_id"),
            Some(&serde_json::json!(READING_PACKAGE_ID))
        );
        assert_eq!(
            refused.value("instance_id"),
            Some(&serde_json::json!("node.a"))
        );
    }
    recognition_binding_qualification("node.a", &path, &reading_descriptor(false, true))
        .expect("a package that navigates and reads is a reader");
}

// One manual run of the reading package; its receipt and correlation.
fn run_reading_package(
    host: &RuntimeHost,
    package: &Path,
) -> (RuntimeReceipt, actingcommand_contract::CorrelationId) {
    let mut client = TestClient::connect(host);
    let correlation = client.ids.mint_correlation_id().expect("correlation");
    let correlation_id = *correlation.transport();
    let request = client.request_with_correlation(
        correlation,
        RuntimeOperation::run_contained_task(
            READING_ALIAS,
            client.ids.mint_holder_id().expect("holder"),
            ContainedTaskRequest::new(package.display().to_string()).expect("reading task request"),
        ),
    );
    (client.send(&request), correlation_id)
}

fn reading_record(host: &RuntimeHost, key: &str) -> FactRecord {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: READING_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
    .into_iter()
    .find(|record| record.key == key)
    .unwrap_or_else(|| panic!("no record of {key}"))
}

// The run and the frame a reading's `source_snapshot_id` (`run:<run>/frame:<frame>/<id>`) names.
fn snapshot_run_and_frame(record: &FactRecord) -> (String, String) {
    let mut parts = record.source_snapshot_id.split('/');
    let run = parts.next().expect("run part").to_owned();
    let frame = parts.next().expect("frame part").to_owned();
    assert!(
        run.starts_with("run:") && frame.starts_with("frame:"),
        "{}",
        record.source_snapshot_id
    );
    (run, frame)
}

// T10 (D2M:590) and T12 (D2M:592; §3.5; Q-D3), the host: a run publishes the home page's region
// reading and the terminal page's whole-page reading, each observed when its own frame was
// captured. A second run whose terminal mark reads below its floor succeeds; the key's earlier
// record stays as it was, and the miss is one warning row of the task diagnostic.
#[test]
fn d2s2_t10_t12_readings_publish_on_their_frames_and_a_miss_keeps_the_record() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("reading.zip");
    let bytes = reading_package(false, true);
    fs::write(&package, &bytes).expect("write reading package");
    let state = Arc::new(FakeState::default());
    // A direct run needs a device instance, and a device's first frame passes the task geometry
    // only with its display observed (Workflow #392 DA-A): the fake device observes a display of
    // the package's 2x1 resolution and serves frames of that size.
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    state
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let provider = Arc::new(ReadingNumbers::default());
    let host = RuntimeHost::start(
        config(&root),
        Arc::new(
            FakeProvider::one(READING_ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(provider.clone()),
        ),
    )
    .expect("runtime host");

    let (receipt, _) = run_reading_package(&host, &package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the first run's outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        host.fatal_error()
    );
    let k1 = reading_record(&host, "resource.k1");
    let k2 = reading_record(&host, "resource.k2");
    assert_eq!(
        k1.content,
        FactContent::Inline {
            value: ContractFactValue::Integer(120)
        }
    );
    assert_eq!(
        k2.content,
        FactContent::Inline {
            value: ContractFactValue::Integer(35)
        }
    );
    let (k1_run, k1_frame) = snapshot_run_and_frame(&k1);
    let (k2_run, k2_frame) = snapshot_run_and_frame(&k2);
    assert_eq!(k1_run, k2_run);
    assert_ne!(k1_frame, k2_frame, "each reading names its own frame");
    assert!(k1.observed_at_unix_ms <= k2.observed_at_unix_ms);
    for record in [&k1, &k2] {
        assert_eq!(
            record.expires_at_unix_ms,
            Some(record.observed_at_unix_ms + 60_000)
        );
    }

    // The second run starts on the home page again and reads the terminal page below its floor.
    state
        .transition_capture_after_inputs
        .store(2, Ordering::Release);
    provider.terminal_low.store(true, Ordering::Release);
    let (receipt, correlation_id) = run_reading_package(&host, &package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "the second run's outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        host.fatal_error()
    );
    assert_eq!(reading_record(&host, "resource.k2"), k2);
    let (k1_rerun, _) = snapshot_run_and_frame(&reading_record(&host, "resource.k1"));
    assert_ne!(k1_rerun, k1_run, "the home page is read again");

    let mut client = TestClient::connect(&host);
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
    let misses = document["records"]
        .as_array()
        .expect("diagnostic records")
        .iter()
        .filter(|record| {
            record["kind"] == "error" && record["data"]["error"]["outcome"]["code"] == UNRESOLVED
        })
        .collect::<Vec<_>>();
    let [miss] = misses.as_slice() else {
        panic!("exactly one miss row: {misses:?}");
    };
    let outcome = &miss["data"]["error"]["outcome"];
    assert_eq!(outcome["category"], "warning");
    assert_eq!(outcome["values"]["reading_id"], "k2");
    assert_eq!(outcome["values"]["fact_key"], "resource.k2");
    assert_eq!(outcome["values"]["reading_problem"], "low_confidence");
    assert_eq!(miss["data"]["target_id"], "count/page");
    drop(client);
    host.close().expect("close the host");
}

// T14 (D2M:594; §3.2 check 2; 簿 L648): a mark whose key the configuration's `policy.facts`
// declares for the instance refuses the binding (`check-config` refuses it); a start ignores such
// a binding with `fact_reader_binding_ignored`, its refusal linked as the cause. Workflow #390
// POOL-1 (FCM S-04) retired check 3, the refusal of a key a `ledger_fact` pool observes: its
// reading now resets the pool's base (gate_390_pool1).
#[test]
fn d2s2_t14_a_mark_the_configuration_claims_refuses_the_binding_and_a_start_ignores_it() {
    let path = Path::new("packages").join("reader");
    let policy_fact = ObservedFact {
        scope: ScopeSelector::Instance {
            instance_id: "node.a".to_owned(),
        },
        fact_key: "resource.k1".to_owned(),
        value: FactValue::Integer(1),
        observed_at_unix_ms: POLICY_NOW_UNIX_MS,
        expires_at_unix_ms: None,
        confidence_milli: 1_000,
    };
    let refused = recognition_binding_key_conflict(
        "node.a",
        &path,
        READING_PACKAGE_ID,
        &["resource.k1".to_owned()],
        std::slice::from_ref(&policy_fact),
    )
    .expect_err("a key policy.facts declares is refused");
    assert_eq!(
        refused.code().as_str(),
        HostCode::FactReaderBindingInvalid.as_str()
    );
    assert_eq!(reader_problem(&refused), Some("policy_fact_authority"));
    assert_eq!(
        refused.value("fact_key"),
        Some(&serde_json::json!("resource.k1"))
    );
    recognition_binding_key_conflict(
        "node.b",
        &path,
        READING_PACKAGE_ID,
        &["resource.k1".to_owned()],
        std::slice::from_ref(&policy_fact),
    )
    .expect("another instance's policy fact claims nothing of this instance");

    let ignored = recognition_binding_ignored("node.a", Some(READING_PACKAGE_ID), refused.clone());
    assert_eq!(
        ignored.code().as_str(),
        HostCode::FactReaderBindingIgnored.as_str()
    );
    assert_eq!(
        ignored.category(),
        actingcommand_contract::outcome::Category::Warning
    );
    assert_eq!(
        ignored.value("instance_id"),
        Some(&serde_json::json!("node.a"))
    );
    let [cause] = ignored.causes() else {
        panic!("one cause: {ignored:?}");
    };
    assert_eq!(cause.relation().as_str(), "caused_by");
    assert_eq!(cause.outcome(), &refused);
}

// T34 (D2M:614), the S2 half: a realistic fact a catalog task reads in an instance's scope is
// `fact_reader_missing` for that instance while its reader does not mark the key, or it has
// none; once the instance's reader marks it, nothing is reported.
#[test]
fn d2s2_t34_a_realistic_fact_no_reader_marks_is_a_warning() {
    let compiled = compile_catalog(&policy_sources(1)).expect("the fixture catalog compiles");
    let catalog = compiled.catalog();
    let marked = |keys: &[&str]| {
        BTreeMap::from([(
            "fixture-instance-a".to_owned(),
            keys.iter()
                .map(|key| (*key).to_owned())
                .collect::<BTreeSet<_>>(),
        )])
    };
    for unmarked in [BTreeMap::new(), marked(&["resource.other"])] {
        let missing = missing_fact_readers(catalog, &unmarked);
        let [warning] = missing.as_slice() else {
            panic!("one missing reader: {missing:?}");
        };
        assert_eq!(
            warning.code().as_str(),
            HostCode::FactReaderMissing.as_str()
        );
        assert_eq!(
            warning.category(),
            actingcommand_contract::outcome::Category::Warning
        );
        assert_eq!(
            warning.value("instance_id"),
            Some(&serde_json::json!("fixture-instance-a"))
        );
        assert_eq!(
            warning.value("fact_key"),
            Some(&serde_json::json!("resource.primary"))
        );
        assert_eq!(
            warning.value("task_id"),
            Some(&serde_json::json!("fixture.observe"))
        );
    }
    assert!(missing_fact_readers(catalog, &marked(&["resource.primary"])).is_empty());
}

// ---- MARK-LOUD (the coordinator's ruling of 12-13; `contracts/resource-readings.md`, "A reading
// the run left unresolved"): a successful run that left a reading unresolved says so in the ledger
// and the daemon's log when the reading's state changed, after its terminal, and still succeeds.

// The daemon's log, as actingd's reporter writes it: the outcomes the host hands it.
#[derive(Default)]
struct DaemonLines(std::sync::Mutex<Vec<actingcommand_contract::outcome::Outcome>>);

impl RuntimeDaemonReporter for DaemonLines {
    fn fatal_latched(&self, _outcome: &actingcommand_contract::outcome::Outcome) {}

    fn step_skipped(&self, _outcome: &actingcommand_contract::outcome::Outcome) {}

    fn warning_recorded(&self, outcome: &actingcommand_contract::outcome::Outcome) {
        self.0.lock().expect("daemon log").push(outcome.clone());
    }
}

impl DaemonLines {
    // The codes of the outcomes handed to the log that tell a reading left unresolved or read
    // again, in order.
    fn readings(&self) -> Vec<String> {
        self.0
            .lock()
            .expect("daemon log")
            .iter()
            .map(|outcome| outcome.code().as_str().to_owned())
            .filter(|code| code == UNRESOLVED || code == RECOVERED)
            .collect()
    }
}

// A host on T10's fixture (the fake device observing a display of the package's 2x1 resolution, and
// the reading numbers' provider), its daemon's log `log`.
fn reading_host(
    root: &TempDir,
    log: &Arc<DaemonLines>,
) -> (RuntimeHost, Arc<FakeState>, Arc<ReadingNumbers>) {
    let state = Arc::new(FakeState::default());
    state.physical_task_geometry.store(true, Ordering::Release);
    *state
        .physical_task_extent
        .lock()
        .expect("fake physical task extent") = Some((2, 1));
    let provider = Arc::new(ReadingNumbers::default());
    let host = RuntimeHost::start(
        config(root).with_daemon_reporter(log.clone()),
        Arc::new(
            FakeProvider::one(READING_ALIAS, instance_id(), Arc::clone(&state))
                .with_vision_provider(provider.clone()),
        ),
    )
    .expect("runtime host");
    (host, state, provider)
}

// The `run`-th run of the device (from 1), which starts on the home page and reaches the terminal
// page after its one input, its receipt Completed; its correlation.
fn completed_reading_run(
    host: &RuntimeHost,
    state: &FakeState,
    package: &Path,
    run: usize,
) -> CorrelationId {
    state
        .transition_capture_after_inputs
        .store(run, Ordering::Release);
    let (receipt, correlation_id) = run_reading_package(host, package);
    assert_eq!(
        receipt.state(),
        RuntimeReceiptState::Completed,
        "run {run}'s outcome: {:?}; the Runtime's fatal error: {:?}",
        receipt.outcome(),
        host.fatal_error()
    );
    correlation_id
}

// The `runtime.failed` records of the run `correlation_id` that tell a reading left unresolved or
// read again, in ledger order: each one's sequence, severity and outcome.
pub(super) fn reading_records(
    host: &RuntimeHost,
    correlation_id: CorrelationId,
) -> Vec<(u64, EventSeverity, actingcommand_contract::outcome::Outcome)> {
    let mut events = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(correlation_id),
            event_type: Some(EventType::RuntimeFailed),
            ..EventQuery::default()
        })
        .expect("the run's runtime.failed records");
    events.sort_by_key(PersistedEvent::sequence);
    events
        .iter()
        .filter_map(|event| match event.payload() {
            EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(record))
                if [UNRESOLVED, RECOVERED].contains(&record.outcome().code().as_str()) =>
            {
                Some((event.sequence(), event.severity(), record.outcome().clone()))
            }
            _ => None,
        })
        .collect()
}

// The sequence of the run `correlation_id`'s one `task.completed`.
pub(super) fn completed_terminal(host: &RuntimeHost, correlation_id: CorrelationId) -> u64 {
    let terminals = host
        .query_persisted_events_for_test(EventQuery {
            correlation_id: Some(correlation_id),
            event_type: Some(EventType::TaskCompleted),
            ..EventQuery::default()
        })
        .expect("the run's terminal");
    let [terminal] = terminals.as_slice() else {
        panic!("one task.completed, {} found", terminals.len());
    };
    terminal.sequence()
}

// The instance's record of `key`, when it has one.
fn reading_record_of(host: &RuntimeHost, key: &str) -> Option<FactRecord> {
    host.instance_fact_snapshot(InstanceFactContext {
        instance_id: READING_ALIAS.to_owned(),
        server_id: "test".to_owned(),
        game_id: "neutral".to_owned(),
    })
    .expect("instance facts")
    .records
    .into_iter()
    .find(|record| record.key == key)
}

// `outcome` names the terminal page's mark `k2` with `problem`, first and alone, on the reading
// package's instance.
fn assert_names_k2(outcome: &actingcommand_contract::outcome::Outcome, problem: &str) {
    let named = serde_json::json!({
        "reading_id": "k2", "fact_key": "resource.k2", "reading_problem": problem
    });
    for (key, value) in named.as_object().expect("the named reading") {
        assert_eq!(outcome.value(key), Some(value), "{key}: {outcome:?}");
    }
    assert_eq!(
        outcome.value("reading_misses"),
        Some(&serde_json::json!([named])),
        "{outcome:?}"
    );
    assert_eq!(
        outcome.value("instance_id"),
        Some(&serde_json::json!(READING_ALIAS))
    );
    assert_eq!(
        outcome.value("package_id"),
        Some(&serde_json::json!(READING_PACKAGE_ID))
    );
}

// MARK-LOUD T1 (rulings ML1 and ML2), on T10's fixture, three runs of the reading package on one
// host. The first run's terminal mark reads below its floor: the run completes, and after its
// `task.completed` it has exactly one record of its readings, a Warning `runtime.failed`
// `contained_task_resource_reading_unresolved` naming `k2` (`low_confidence`, its key,
// `reading_misses` with it alone, the instance and the package), which also reaches the daemon's
// log; the home page's `k1`, read, is named nowhere, and `resource.k2` has no record. The second run
// misses `k2` again for the same reason: it completes with no such record, and nothing more reaches
// the log. The third run reads `k2`: it completes, publishes `resource.k2` (35), and after its
// terminal has exactly one info `runtime.failed` `contained_task_resource_reading_recovered`
// naming `k2` with the problem of its last miss, which also reaches the log.
#[test]
fn mark_loud_t1_a_miss_warns_once_and_a_reading_again_is_recorded() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("reading.zip");
    fs::write(&package, reading_package(false, true)).expect("write reading package");
    let log = Arc::new(DaemonLines::default());
    let (host, state, provider) = reading_host(&root, &log);

    provider.terminal_low.store(true, Ordering::Release);
    let first = completed_reading_run(&host, &state, &package, 1);
    let records = reading_records(&host, first);
    let [(sequence, severity, outcome)] = records.as_slice() else {
        panic!("one record of the first run's readings: {records:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(outcome.code().as_str(), UNRESOLVED);
    assert!(
        *sequence > completed_terminal(&host, first),
        "the warning follows the terminal"
    );
    assert_names_k2(outcome, "low_confidence");
    assert_eq!(log.readings(), [UNRESOLVED]);
    assert_eq!(reading_record_of(&host, "resource.k2"), None);

    let second = completed_reading_run(&host, &state, &package, 2);
    let records = reading_records(&host, second);
    assert!(
        records.is_empty(),
        "the same miss writes nothing: {records:?}"
    );
    assert_eq!(log.readings(), [UNRESOLVED]);
    assert_eq!(reading_record_of(&host, "resource.k2"), None);

    provider.terminal_low.store(false, Ordering::Release);
    let third = completed_reading_run(&host, &state, &package, 3);
    let records = reading_records(&host, third);
    let [(sequence, severity, outcome)] = records.as_slice() else {
        panic!("one record of the third run's readings: {records:?}");
    };
    assert_eq!(*severity, EventSeverity::Info);
    assert_eq!(outcome.code().as_str(), RECOVERED);
    assert!(
        *sequence > completed_terminal(&host, third),
        "the record follows the terminal"
    );
    assert_names_k2(outcome, "low_confidence");
    assert_eq!(log.readings(), [UNRESOLVED, RECOVERED]);
    let k2 = reading_record_of(&host, "resource.k2").expect("the third run publishes k2");
    assert_eq!(
        k2.content,
        FactContent::Inline {
            value: ContractFactValue::Integer(35)
        }
    );
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// MARK-LOUD T2 (ruling ML2): after a first run whose terminal mark reads below its floor (its one
// warning, `low_confidence`), a second run whose terminal page reads no integer misses the same
// mark for another reason: it completes and has its own Warning
// `contained_task_resource_reading_unresolved` after its terminal, naming `k2` with
// `invalid_integer`; the daemon's log has both warnings.
#[test]
fn mark_loud_t2_the_same_miss_for_another_reason_warns_again() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("reading.zip");
    fs::write(&package, reading_package(false, true)).expect("write reading package");
    let log = Arc::new(DaemonLines::default());
    let (host, state, provider) = reading_host(&root, &log);

    provider.terminal_low.store(true, Ordering::Release);
    let first = completed_reading_run(&host, &state, &package, 1);
    let records = reading_records(&host, first);
    let [(_, _, outcome)] = records.as_slice() else {
        panic!("one record of the first run's readings: {records:?}");
    };
    assert_names_k2(outcome, "low_confidence");

    provider.terminal_low.store(false, Ordering::Release);
    provider.terminal_unparsed.store(true, Ordering::Release);
    let second = completed_reading_run(&host, &state, &package, 2);
    let records = reading_records(&host, second);
    let [(sequence, severity, outcome)] = records.as_slice() else {
        panic!("one record of the second run's readings: {records:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(outcome.code().as_str(), UNRESOLVED);
    assert!(
        *sequence > completed_terminal(&host, second),
        "the warning follows the terminal"
    );
    assert_names_k2(outcome, "invalid_integer");
    assert_eq!(log.readings(), [UNRESOLVED, UNRESOLVED]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}

// MARK-LOUD T3 (ruling ML4): a run whose terminal mark reads below its floor and which then fails at
// its `Finalizing` (one of its steps still open there, RUN-SCOPE's hook) ends failed with
// `contained_task_finalizing_state_invalid` and writes no record of its readings, nor hands one to
// the daemon's log; the host keeps nothing of them: the next run, completing with the same miss,
// has its Warning `contained_task_resource_reading_unresolved`. No existing gate pinned a failed
// run of a mark (the field lists' is gate_450_fl2's
// `field_list_failed_or_cancelled_run_publishes_nothing`).
#[test]
fn mark_loud_t3_a_failed_run_writes_nothing_of_its_readings() {
    let root = TempDir::new().expect("tempdir");
    let package = root.path().join("reading.zip");
    fs::write(&package, reading_package(false, true)).expect("write reading package");
    let log = Arc::new(DaemonLines::default());
    let (host, state, provider) = reading_host(&root, &log);

    provider.terminal_low.store(true, Ordering::Release);
    host.open_step_at_finalizing_for_test()
        .expect("the finalizing finds a step open");
    state
        .transition_capture_after_inputs
        .store(1, Ordering::Release);
    let (failed, failed_correlation) = run_reading_package(&host, &package);
    assert_eq!(failed.state(), RuntimeReceiptState::Failed, "{failed:?}");
    assert_eq!(
        failed.outcome().code().as_str(),
        "contained_task_finalizing_state_invalid",
        "{failed:?}"
    );
    let records = reading_records(&host, failed_correlation);
    assert!(records.is_empty(), "a failed run writes none: {records:?}");
    assert!(log.readings().is_empty());

    let next = completed_reading_run(&host, &state, &package, 2);
    let records = reading_records(&host, next);
    let [(_, severity, outcome)] = records.as_slice() else {
        panic!("one record of the next run's readings: {records:?}");
    };
    assert_eq!(*severity, EventSeverity::Warning);
    assert_eq!(outcome.code().as_str(), UNRESOLVED);
    assert_names_k2(outcome, "low_confidence");
    assert_eq!(log.readings(), [UNRESOLVED]);
    assert!(host.fatal_error().expect("runtime health").is_none());
    host.close().expect("close the host");
}
