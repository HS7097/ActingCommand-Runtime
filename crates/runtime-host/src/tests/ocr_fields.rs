// SPDX-License-Identifier: AGPL-3.0-only

use super::*;

// Authorized D01 callback regression: https://github.com/HS7097/ActingCommand-Runtime/pull/301#pullrequestreview-5121633182
// Zero-input Defect: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5553542252
// ZIF-D01: https://github.com/HS7097/ActingCommand-Workflow/issues/269#issuecomment-5554095550
#[test]
fn fields_v1_callback_failures_keep_official_projection_and_fatal_boundaries() {
    use actingcommand_contract::{
        ArtifactRedactionState, EffectiveConfigurationFacts, EffectiveConfigurationRecord,
        EffectiveTimingSource,
    };
    use actingcommand_device::{
        AdbConfig, CaptureBackendChoice, CaptureBackendConfig, CaptureMumuContext,
        CaptureSelectionContext, DeviceSerial, DeviceTarget, InputSelectionContext, MaaTouchConfig,
        MumuInstallSource, TouchBackendChoice, TouchBackendConfig, TouchBackendName,
    };
    use actingcommand_recognition_pack::{
        OcrExecutionProviderKind, OcrProviderExecutionEvidence, OcrProviderObservation,
    };
    use actingcommand_runtime_client::{RuntimeClient, RuntimeClientConfig};
    use serde_json::{Value, json};
    use std::io::Read;

    #[derive(Debug)]
    struct FieldEvidenceProvider(Arc<FakeVisionProvider>, Option<&'static str>);
    impl VisionProvider for FieldEvidenceProvider {
        fn require_ocr_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            self.0.require_ocr_model(model_ref, model_sha256)
        }

        fn require_nn_model(
            &self,
            model_ref: &str,
            model_sha256: &str,
        ) -> Result<(), VisionProviderError> {
            self.0.require_nn_model(model_ref, model_sha256)
        }

        fn read_text(
            &self,
            request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderResult, VisionProviderError> {
            self.0.read_text(request)
        }

        fn read_text_with_execution_evidence(
            &self,
            request: OcrProviderRequest<'_>,
        ) -> Result<OcrProviderObservation, VisionProviderError> {
            let model_ref = request.model_ref.to_owned();
            let model_sha256 = request.model_sha256.to_owned();
            let mut result = self.0.read_text(request)?;
            if let Some(text) = self.1 {
                result.text = text.to_owned();
                for block in &mut result.blocks {
                    block.text = text.to_owned();
                }
            }
            Ok(OcrProviderObservation {
                result,
                execution: Some(OcrProviderExecutionEvidence {
                    invocation_id: format!("ocr-{}", self.0.ocr_calls.load(Ordering::Acquire)),
                    session_id: "fields-session".to_owned(),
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
                    model_ref,
                    model_sha256,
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
            request: NnProviderRequest<'_>,
        ) -> Result<NnProviderResult, VisionProviderError> {
            self.0.classify(request)
        }
    }

    // Specification criterion: Workflow #269 SAVED-ARTIFACT-OCR-v1.
    // One historical frame passes the native source owner and the same fields provider seam.
    {
        use actingcommand_contract::{
            SavedArtifactOcrRequest, SavedArtifactOcrSource, TerminalEvent,
        };
        let original = TempDir::new().unwrap();
        let source_host = RuntimeHost::start(
            config(&original),
            Arc::new(FakeProvider::one(
                "node.a",
                instance_id(),
                Arc::new(FakeState::default()),
            )),
        )
        .unwrap();
        let source_client = RuntimeClient::connect(RuntimeClientConfig::new(
            original.path(),
            actingcommand_runtime_client::RuntimeChannel::Lab,
            EventActor::Lab,
            EventSource::Lab,
        ))
        .unwrap();
        // Workflow #363: the requested frame is the second of three. The first frame lies
        // inside the declared prefix; the third frame and later events lie after it.
        let earlier_flow = source_client.observe_readonly("node.a").unwrap();
        let flow = source_client.observe_readonly("node.a").unwrap();
        let locate = |flow: &actingcommand_runtime_client::RuntimeFlowOutput, kind| {
            flow.events()
                .iter()
                .find(|event| {
                    event.event_type == kind
                        && (kind == EventType::CaptureCompleted
                            || event
                                .artifacts
                                .iter()
                                .any(|artifact| artifact.kind == ArtifactKind::CaptureFrame))
                })
                .unwrap()
                .clone()
        };
        let earlier = locate(&earlier_flow, EventType::ArtifactCreated).artifacts[0].clone();
        let created = locate(&flow, EventType::ArtifactCreated);
        let verified = locate(&flow, EventType::ArtifactVerified);
        let captured = locate(&flow, EventType::CaptureCompleted);
        source_client.observe_readonly("node.a").unwrap();
        let reference = created.artifacts[0].clone();
        let binding = SavedArtifactOcrSource {
            state_root: original.path().to_str().unwrap().into(),
            through_sequence: captured.sequence,
            frame_id: reference.frame_id.unwrap(),
            artifact: reference,
            created: TerminalEvent {
                sequence: created.sequence,
                event_id: created.event_id,
            },
            verified: TerminalEvent {
                sequence: verified.sequence,
                event_id: verified.event_id,
            },
            captured: TerminalEvent {
                sequence: captured.sequence,
                event_id: captured.event_id,
            },
        };
        drop(source_client);
        source_host.close().unwrap();
        let original_ledger = fs::read(original.path().join("runtime-state.sqlite")).unwrap();
        let original_image =
            fs::read(original.path().join(binding.artifact.object_key().unwrap())).unwrap();
        let earlier_png = original.path().join(earlier.object_key().unwrap());
        let used_png = original.path().join(binding.artifact.object_key().unwrap());
        let earlier_image = fs::read(&earlier_png).unwrap();
        let source_head = GlobalLedger::open_evidence(
            actingcommand_ledger::GlobalLedgerEvidenceConfig::new(original.path())
                .sqlite_material_not_read(),
            |_| None,
        )
        .unwrap()
        .read_extent()
        .head_sequence;
        assert!(source_head > binding.through_sequence);
        let package = neutral_post_admission_ocr_contained_task_package(false);
        let package_path = original.path().join("saved-ocr.zip");
        fs::write(&package_path, &package).unwrap();
        for mode in 0..9 {
            let target = TempDir::new().unwrap();
            let state = Arc::new(FakeState::default());
            let vision = Arc::new(FakeVisionProvider {
                ocr_failure_detail: (mode == 3).then_some("private-saved-ocr-failure"),
                ..FakeVisionProvider::default()
            });
            vision.block_ocr.store(mode == 4, Ordering::Release);
            let host = RuntimeHost::start(
                config(&target),
                Arc::new(
                    FakeProvider::one("node.a", instance_id(), state.clone()).with_vision_provider(
                        Arc::new(FieldEvidenceProvider(vision.clone(), None)),
                    ),
                ),
            )
            .unwrap();
            let client = RuntimeClient::connect(RuntimeClientConfig::new(
                target.path(),
                actingcommand_runtime_client::RuntimeChannel::Lab,
                EventActor::Lab,
                EventSource::Lab,
            ))
            .unwrap();
            let mut request = SavedArtifactOcrRequest {
                source: binding.clone(),
                package_path: package_path.to_str().unwrap().into(),
                target_id: "fixture/ocr".into(),
            };
            if mode == 1 {
                request.source.captured.event_id = request.source.created.event_id;
            }
            if mode == 2 {
                request.source.artifact.created_at_unix_ms += 1;
            }
            if mode == 5 {
                request.source.state_root = target.path().to_str().unwrap().into();
            }
            if mode == 6 {
                request.source.through_sequence += 100_000;
            }
            // Mode 7: a frame inside the declared prefix has lost its PNG; only the requested
            // frame is read. Mode 8: the requested frame's PNG is missing.
            let moved = match mode {
                7 => Some((earlier_png.clone(), earlier_png.with_extension("aside"))),
                8 => Some((used_png.clone(), used_png.with_extension("aside"))),
                _ => None,
            };
            if let Some((path, aside)) = &moved {
                fs::rename(path, aside).unwrap();
            }
            let encoded = serde_json::to_vec(&request).unwrap();
            assert_eq!(
                serde_json::from_slice::<SavedArtifactOcrRequest>(&encoded).unwrap(),
                request
            );
            let operation = thread::spawn(move || client.recognize_artifact(request));
            if mode == 4 {
                let wait_until = Instant::now() + Duration::from_secs(3);
                while !vision.ocr_started.load(Ordering::Acquire) && Instant::now() < wait_until {
                    thread::sleep(Duration::from_millis(1));
                }
                assert!(vision.ocr_started.load(Ordering::Acquire));
                let (closed, receive) = mpsc::channel();
                let close = thread::spawn(move || {
                    let result = host.close();
                    closed.send(()).unwrap();
                    result
                });
                assert!(
                    receive.recv_timeout(Duration::from_millis(30)).is_err(),
                    "close waits for in-flight OCR"
                );
                vision.block_ocr.store(false, Ordering::Release);
                operation.join().unwrap().unwrap();
                close.join().unwrap().unwrap();
            } else {
                let result = operation.join().unwrap();
                if let Some((path, aside)) = &moved {
                    fs::rename(aside, path).unwrap();
                }
                if mode == 7 {
                    result.unwrap().validate().unwrap();
                } else if mode == 0 {
                    let receipt = result.unwrap();
                    receipt.validate().unwrap();
                    let RuntimeResult::ArtifactRecognized { result } = receipt.result().unwrap()
                    else {
                        panic!("saved OCR result missing")
                    };
                    assert_eq!(result.source, binding);
                    assert!(result.artifact.run_id.is_none() && result.artifact.frame_id.is_none());
                    let stored: Value = serde_json::from_slice(
                        &actingcommand_artifact_store::read_projected_verified(
                            target.path(),
                            &result.artifact,
                        )
                        .unwrap(),
                    )
                    .unwrap();
                    assert_eq!(stored["observation"]["raw_text"], "home");
                    assert_eq!(stored["observation"]["text"], "home");
                    assert_eq!(
                        stored["observation"]["confidence"].as_f64().unwrap() as f32,
                        0.99_f32
                    );
                    assert_eq!(stored["observation"]["blocks"], json!([]));
                    assert_eq!(
                        stored["observation"]["execution"]["provider_implementation"],
                        "fixture-ocr"
                    );
                    assert_eq!(
                        stored["source"]["artifact"]["sha256"],
                        binding.artifact.sha256
                    );
                    // Workflow #363: only the declared prefix and the requested frame were read.
                    let read = &stored["source_ledger"]["source_read"];
                    assert_eq!(read["declared_through_sequence"], binding.through_sequence);
                    assert_eq!(read["read_through_sequence"], binding.through_sequence);
                    assert_eq!(read["events_read"], binding.through_sequence);
                    assert_eq!(read["head_sequence"], source_head);
                    assert_eq!(read["material_scope"], "requested_frame");
                    assert!(
                        read["ledger_bytes_read"]
                            .as_u64()
                            .is_some_and(|bytes| bytes > 0)
                    );
                    assert!(stored["phase_ms"]["ledger_verify"].is_number());
                } else {
                    let Err(error) = result else {
                        panic!("source/provider failure is visible")
                    };
                    match mode {
                        6 => assert_eq!(
                            error.host_failure(),
                            Some(("saved_source_incomplete", "recognize_artifact"))
                        ),
                        8 => assert_eq!(
                            error.host_failure(),
                            Some(("artifact_read_failed", "recognize_artifact"))
                        ),
                        _ => {}
                    }
                }
                host.close().unwrap();
            }
            assert_eq!(
                vision.ocr_calls.load(Ordering::Acquire),
                u64::from(matches!(mode, 0 | 3 | 4 | 7))
            );
            assert_eq!(state.capture_open_count.load(Ordering::Acquire), 0);
            assert_eq!(state.capture_count.load(Ordering::Acquire), 0);
            assert_eq!(state.input_count.load(Ordering::Acquire), 0);
            let ledger = GlobalLedger::open_evidence(
                actingcommand_ledger::GlobalLedgerEvidenceConfig::new(target.path()),
                |reference| {
                    actingcommand_artifact_store::verify_projected_read_only(
                        target.path(),
                        reference,
                    )
                    .ok()
                },
            )
            .unwrap();
            assert!(ledger.corrupt_tail().is_none());
            // The only fact publications are the three configuration seeds of startup, (UPD-1
            // A7, 0.12.30) its application update seed and (MAINT-HOLD, 0.12.153) its maintenance
            // seed.
            assert!(ledger.events().iter().all(|event| match event.payload() {
                EventPayload::Fact(actingcommand_contract::FactPayload::Published(payload)) => {
                    payload.records().all(|record| {
                        record.key.starts_with("session.instance.")
                            || record.key == crate::application_update::APPLICATION_UPDATE_FACT_KEY
                            || record.key == crate::maintenance::MAINTENANCE_FACT_KEY
                    })
                }
                _ => !matches!(
                    event.event_type(),
                    EventType::CaptureRequested
                        | EventType::LeaseGranted
                        | EventType::InputIntent
                        | EventType::InputCommitted
                        | EventType::TaskRequested
                ),
            }));
            assert_eq!(
                ledger
                    .events()
                    .iter()
                    .filter(|event| event.event_type() == EventType::ArtifactVerified)
                    .count(),
                usize::from(matches!(mode, 0 | 4 | 7))
            );
            // The client carries only the host code; the cause is in the target ledger. Ledger
            // revision 3 (#378 A3): the lifecycle failure's outcome names it as a link (the
            // ledger's `ledger_prefix_beyond_head`); the store's own sentence is not persisted.
            let failures = ledger
                .events()
                .iter()
                .filter_map(|event| match event.payload() {
                    EventPayload::Runtime(actingcommand_contract::RuntimePayload::Failed(
                        outcome,
                    )) if outcome.lifecycle_failure().is_some() => Some(outcome.outcome()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if mode == 6 {
                assert!(
                    failures.iter().any(|outcome| {
                        outcome.code().as_str() == "saved_source_incomplete"
                            && outcome
                                .codes()
                                .iter()
                                .any(|code| code.as_str() == "ledger_prefix_beyond_head")
                    }),
                    "{failures:?}"
                );
            }
            if mode == 8 {
                let artifact = serde_json::to_string(&binding.artifact.artifact_id).unwrap();
                let expected = format!("no eviction recorded through head {source_head}");
                // Ledger revision 3 (#378 A3): the failed read's native text is `raw_text` on a
                // foreign link of the lifecycle failure's outcome.
                assert!(
                    failures.iter().any(|outcome| {
                        outcome_raw_texts(outcome)
                            .iter()
                            .any(|text| text.contains(&artifact) && text.contains(&expected))
                    }),
                    "{failures:?}"
                );
            }
        }
        assert_eq!(
            fs::read(original.path().join("runtime-state.sqlite")).unwrap(),
            original_ledger
        );
        assert_eq!(
            fs::read(original.path().join(binding.artifact.object_key().unwrap())).unwrap(),
            original_image
        );
        assert_eq!(fs::read(&earlier_png).unwrap(), earlier_image);
    }

    let mut source = zip::ZipArchive::new(Cursor::new(
        neutral_post_admission_ocr_contained_task_package(true),
    ))
    .expect("existing neutral package");
    let mut files = BTreeMap::new();
    for index in 0..source.len() {
        let mut entry = source.by_index(index).expect("neutral entry");
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("neutral entry bytes");
        files.insert(entry.name().to_string(), bytes);
    }
    let truth = serde_json::to_vec(
        &json!({"schema_version":"actingcommand.ocr-truth-set.v2","items":["home"],"aliases":[]}),
    )
    .unwrap();
    let truth_sha = format!("{:x}", Sha256::digest(&truth));
    let mut control: Value = serde_json::from_slice(&files["control.json"]).unwrap();
    control["execution_mode"] = json!("navigable_route");
    control["capture_interval_ms"] = json!(3);
    control["step_timeout_ms"] = json!(27);
    control
        .as_object_mut()
        .unwrap()
        .remove("stability_termination");
    let mut task: Value =
        serde_json::from_slice(&files["resources/operations/task/task.json"]).unwrap();
    task["schema_version"] = json!("0.8");
    task["target_page"] = json!("terminal");
    task["operations"][0]["to"] = json!("terminal");
    task["operations"][0]["expect_after"] =
        json!({"page_id":"terminal","timeout_ms":480_000,"interval_ms":7});
    task["operations"][0]["post_delay_ms"] = json!(1);
    task.as_object_mut()
        .unwrap()
        .remove("stability_termination");
    task["post_admission_ocr"] = json!({"mode":"fields_v1","page_ids":["home"],"fields":[{
        "id":"location","group":"page","target_id":"fixture/ocr","required":true,"privacy":"public","trim":"whitespace_v1",
        "value":{"type":"dictionary_entry","dictionary":{"path":"truth.json"}}}],
        "limits":{"max_frames":2,"max_items":16,"max_string_bytes":64,"max_total_bytes":4096,"max_truth_entries":16},"outcome_key":"fields_recorded"});
    task["scheduling_outcome"] = json!({"mappings":[{"outcome_key":"fields_recorded","effect":"no_designated_effect","terminal_pages":["terminal"]}]});
    let mut manifest: Value = serde_json::from_slice(&files["resources/manifest.json"]).unwrap();
    manifest["files"][0]["sha256"] = json!(truth_sha);
    files.insert("control.json".into(), serde_json::to_vec(&control).unwrap());
    files.insert(
        "resources/operations/task/task.json".into(),
        serde_json::to_vec(&task).unwrap(),
    );
    files.insert("resources/operations/task/truth.json".into(), truth);
    files.insert(
        "resources/manifest.json".into(),
        serde_json::to_vec(&manifest).unwrap(),
    );
    let zero_input_files = files.clone();
    let mut package = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        package
            .start_file(
                path,
                FileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
        package.write_all(&bytes).unwrap();
    }
    let bytes = package.finish().unwrap().into_inner();

    for (capture, fatal, fail_report, successful) in [
        (true, false, false, false),
        (false, false, false, false),
        (true, true, false, false),
        (false, true, false, false),
        (false, false, true, false),
        (false, false, false, true),
    ] {
        // #411 A7 (v0.12.2): an instance's own capture failure is nonfatal whatever the device
        // severity, so only a fatal input failure and a refused report cross the fatal boundary.
        let boundary = fail_report || (fatal && !capture);
        let root = TempDir::new().expect("tempdir");
        let package_path = root.path().join("fields-callback.zip");
        fs::write(&package_path, &bytes).expect("inline fields package");
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        *state.input_selection.lock().unwrap() = Some(InputSelectionContext {
            backend: TouchBackendName::AdbShellInput,
            serial: "neutral-selected-input".to_owned(),
        });
        *state.capture_selection.lock().unwrap() = Some(CaptureSelectionContext {
            nemu_frame: None,
            requested: CaptureBackendChoice::NemuIpc,
            configured_adb: "neutral-configured-adb".to_owned(),
            configured_serial: Some("127.0.0.1:16384".to_owned()),
            resolved_adb: "neutral-resolved-adb".to_owned(),
            selected_serial: "neutral-selected-capture".to_owned(),
            mumu: Some(CaptureMumuContext {
                root: "neutral-installation".into(),
                adb_path: "neutral-installation/adb".into(),
                capture_dll_path: "neutral-installation/capture.dll".into(),
                source: MumuInstallSource::RunningProcess,
            }),
        });
        if capture {
            state.fail_capture_on.store(3, Ordering::Release);
            state
                .transient_capture_failure
                .store(!fatal, Ordering::Release);
        } else if !successful {
            let error = if fatal {
                DeviceError::fatal("synthetic input failure")
            } else {
                DeviceError::transient("synthetic input failure")
            };
            *state.input_error.lock().unwrap() = Some(error.with_diagnostic(
                DeviceErrorCategory::Native,
                crate::codes::HostLocation::DeviceRegistryInputOperation.location(),
            ));
        }
        state.block_input.store(fail_report, Ordering::Release);
        state
            .transition_capture_after_input
            .store(successful, Ordering::Release);
        let configured_instance = instance_id();
        // A neutral fake serial: a bound serial is redacted for the whole test process.
        let target = DeviceTarget {
            serial: Some(DeviceSerial::handset("TESTSERIAL0003", "neutral.instance")),
            ..DeviceTarget::default()
        };
        let adb = AdbConfig {
            adb_path: "neutral-configured-adb".to_owned(),
            command_timeout: Duration::from_millis(71),
        };
        let registry = ExecutionBackendRegistry::new([ExecutionBackendRegistration::new(
            "neutral.instance",
            configured_instance,
            "neutral.application",
            TouchBackendConfig::new(adb.clone(), target.clone(), MaaTouchConfig::default())
                .with_requested(TouchBackendChoice::Minitouch),
            CaptureBackendConfig::new(adb, target).with_requested(CaptureBackendChoice::NemuIpc),
        )
        .unwrap()])
        .unwrap();
        let resolved = registry.resolve("neutral.instance").unwrap();
        let expected_configuration = resolved.configuration().unwrap().clone();
        let vision = Arc::new(FakeVisionProvider::default());
        let host = RuntimeHost::start(
            config(&root),
            Arc::new(
                FakeProvider::one("neutral.instance", configured_instance, state.clone())
                    .with_resolved_override(Arc::new(std::sync::Mutex::new(resolved)))
                    .with_vision_provider(Arc::new(FieldEvidenceProvider(vision.clone(), None))),
            ),
        )
        .expect("formal host with existing fake backends");
        let request = ContainedTaskRequest::new(package_path.display().to_string()).unwrap();
        let client_root = root.path().to_path_buf();
        let execution = thread::spawn(move || {
            let client = RuntimeClient::connect(RuntimeClientConfig::new(
                client_root,
                actingcommand_runtime_client::RuntimeChannel::Cli,
                EventActor::Cli,
                EventSource::Cli,
            ))
            .expect("official client");
            client.run_contained_task("neutral.instance", request)
        });
        let artifact_root = root.path().join("artifacts");
        let preserved_artifacts = root.path().join("preserved-artifacts");
        if fail_report {
            wait_until(Duration::from_secs(5), || {
                state.input_started.load(Ordering::Acquire)
            });
            // The existing fake input pause occurs after parsed observation persistence.
            // Refuse the next store write using this test's own filesystem boundary.
            let refusal = fs::rename(&artifact_root, &preserved_artifacts)
                .and_then(|()| fs::write(&artifact_root, b"synthetic store refusal"));
            state.block_input.store(false, Ordering::Release);
            refusal.expect("refuse report storage");
        }
        let result = execution.join().expect("official client execution");
        if fail_report {
            fs::remove_file(&artifact_root).expect("remove synthetic refusal");
            fs::rename(&preserved_artifacts, &artifact_root)
                .expect("restore original artifact evidence");
        }
        let expected_code = if fail_report {
            RuntimeErrorCode::RuntimeHalted
        } else if capture {
            RuntimeErrorCode::CaptureFailed
        } else {
            RuntimeErrorCode::BackendOperationFailed
        };
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .expect("product ledger facts");
        let diagnostics = events
            .iter()
            .filter(|event| event.event_type() == EventType::ArtifactVerified)
            .flat_map(|event| event.artifacts())
            .filter(|artifact| artifact.kind() == ArtifactKind::DiagnosticJson)
            .filter(|artifact| artifact.producer() == ArtifactProducer::CapturePipeline)
            .collect::<Vec<_>>();
        let configuration_records = events
            .iter()
            .filter(|event| event.event_type() == EventType::ArtifactVerified)
            .flat_map(|event| {
                event
                    .artifacts()
                    .iter()
                    .filter(|artifact| {
                        artifact.kind() == ArtifactKind::DiagnosticJson
                            && artifact.producer() == ArtifactProducer::ArtifactStore
                    })
                    .map(move |artifact| (event, artifact))
            })
            .filter_map(|(event, artifact)| {
                let bytes = read_projected_verified(root.path(), &artifact.project(true)).unwrap();
                let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                if value
                    .get("schema_version")
                    .and_then(serde_json::Value::as_str)
                    != Some(actingcommand_contract::EFFECTIVE_CONFIGURATION_SCHEMA)
                {
                    return None;
                }
                assert!(
                    artifact.byte_count()
                        <= actingcommand_contract::MAX_EFFECTIVE_CONFIGURATION_BYTES
                );
                let record: EffectiveConfigurationRecord = serde_json::from_value(value).unwrap();
                assert_eq!(event.links().task_id(), Some(&record.task_id));
                assert_eq!(event.links().run_id(), Some(&record.run_id));
                assert_eq!(event.links().frame_id(), record.frame_id.as_ref());
                assert_eq!(event.links().action_id(), record.action_id.as_ref());
                assert_eq!(event.links().request_id(), Some(&record.request_id));
                Some((event, record))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            configuration_records.len(),
            if capture || successful { 3 } else { 2 }
        );
        assert!(configuration_records.len() <= 4);
        let (initial_event, initial) = &configuration_records[0];
        let EffectiveConfigurationFacts::Initial {
            device,
            timing,
            capture_observed,
            input_observed,
            host_deadline_monotonic_ms,
            observed_at_monotonic_ms,
            host_remaining_ms,
            ..
        } = &initial.facts
        else {
            panic!("initial effective configuration");
        };
        assert_eq!(device.as_ref(), Some(&expected_configuration));
        assert!(!capture_observed && !input_observed);
        assert_eq!(
            *host_remaining_ms,
            host_deadline_monotonic_ms.saturating_sub(*observed_at_monotonic_ms)
        );
        assert_eq!(timing.step_timeout.milliseconds, 27);
        assert_eq!(timing.step_timeout.source, EffectiveTimingSource::Control);
        assert_eq!(timing.capture_interval.milliseconds, 3);
        assert_eq!(timing.operations[0].timeout.milliseconds, 480_000);
        assert_eq!(timing.operations[0].interval.milliseconds, 7);
        assert_eq!(
            timing.operations[0].timeout.source,
            EffectiveTimingSource::ExpectAfter
        );
        assert_eq!(timing.operations[0].postdelay.milliseconds, 1);
        assert_eq!(
            timing.operations[0].postdelay.source,
            EffectiveTimingSource::Operation
        );
        assert!(timing.operations[0].expect_after);
        assert!(
            events
                .iter()
                .find(|event| event.event_type() == EventType::CaptureRequested)
                .unwrap()
                .sequence()
                > initial_event.sequence()
        );
        assert!(
            initial.frame_id.is_none()
                && initial.action_id.is_none()
                && initial.source_sequence.is_none()
        );
        let capture_record = &configuration_records[1].1;
        let EffectiveConfigurationFacts::Capture {
            backend,
            selection: Some(selection),
        } = &capture_record.facts
        else {
            panic!("first successful capture context");
        };
        assert_eq!(backend, "adb_screencap");
        assert_eq!(selection.requested_backend, "nemu_ipc");
        assert_eq!(selection.resolved_adb, "neutral-resolved-adb");
        assert_eq!(selection.selected_serial, "neutral-selected-capture");
        assert_eq!(selection.mumu.as_ref().unwrap().source, "running_process");
        assert_eq!(
            selection.mumu.as_ref().unwrap().capture_dll_path,
            std::path::PathBuf::from("neutral-installation/capture.dll")
        );
        let capture_source = events
            .iter()
            .find(|event| Some(event.sequence()) == capture_record.source_sequence)
            .unwrap();
        assert_eq!(capture_source.event_type(), EventType::CaptureRequested);
        assert_eq!(
            capture_source.links().frame_id(),
            capture_record.frame_id.as_ref()
        );
        if capture || successful {
            let input_record = &configuration_records[2].1;
            let EffectiveConfigurationFacts::Input {
                selection: Some(selection),
            } = &input_record.facts
            else {
                panic!("committed input context");
            };
            assert_eq!(selection.backend, "adb_shell_input");
            assert_eq!(selection.serial, "neutral-selected-input");
            let input_source = events
                .iter()
                .find(|event| Some(event.sequence()) == input_record.source_sequence)
                .unwrap();
            assert_eq!(input_source.event_type(), EventType::InputCommitted);
            assert_eq!(
                input_source.links().action_id(),
                input_record.action_id.as_ref()
            );
        }
        if successful {
            let output = result.expect("successful formal task with effective configuration");
            assert!(matches!(
                output.receipt().result(),
                Some(RuntimeResult::ContainedTaskCompleted {
                    task_result: TaskOutcome::Success,
                    ..
                })
            ));
            assert_eq!(state.input_count.load(Ordering::Acquire), 1);
            assert_eq!(state.capture_count.load(Ordering::Acquire), 3);
            host.close().expect("successful close");
            continue;
        }
        assert_eq!(
            vision.ocr_calls.load(Ordering::Acquire),
            1,
            "resolved fields precede callback failure: {result:?}"
        );
        assert_eq!(
            state.capture_count.load(Ordering::Acquire),
            if capture { 3 } else { 2 }
        );
        assert_eq!(
            diagnostics.len(),
            if boundary { 1 } else { 2 },
            "one raw observation and at most one report"
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event.event_type() == EventType::ArtifactStoreFailed)
                .count(),
            usize::from(fail_report),
            "failed report persistence is not retried"
        );
        if boundary {
            let error = result.expect_err("fatal boundary propagates");
            assert!(error.is_fatal());
            assert_eq!(
                error.projection().expect("typed fatal projection").code,
                expected_code
            );
            if fail_report {
                assert!(
                    host.fatal_error()
                        .unwrap()
                        .expect("fatal host state")
                        .is_fatal()
                );
                assert!(host.close().expect_err("fatal host close").is_fatal());
            } else {
                assert!(host.fatal_error().unwrap().is_none());
                host.close().expect("input failure remains contained");
            }
        } else {
            let output = result.expect("ordinary callback failure keeps official fields output");
            assert_eq!(output.receipt().state(), RuntimeReceiptState::Failed);
            let error = output
                .receipt()
                .error_projection()
                .expect("original failed receipt");
            assert_eq!(error.code, expected_code);
            assert!(!error.fatal);
            let projection = output
                .official_ocr_fields_projection()
                .expect("official parsed fields");
            assert_eq!(projection.records().len(), 1);
            assert_eq!(projection.failure(), None);
            for artifact in &diagnostics {
                assert_eq!(artifact.run_id(), Some(&projection.run_id()));
                assert_eq!(
                    artifact.frame_id(),
                    Some(&projection.records()[0].frame_id())
                );
            }
            let value = serde_json::to_value(projection).unwrap();
            assert_eq!(value["records"][0]["group"], "page");
            assert_eq!(value["records"][0]["fields"][0]["raw_text"], "home");
            assert_eq!(value["records"][0]["fields"][0]["value"]["value"], "home");
            assert_eq!(
                value["records"][0]["frame_id"],
                value["observations"][0]["frame_id"]
            );
            let terminals = events.iter().filter(|event| matches!(event.payload(), EventPayload::Task(TaskPayload::Semantic(payload))
                if matches!(payload.fact(), TaskSemanticFact::TerminalCommitted { task_result: TaskOutcome::Failure, .. }))).collect::<Vec<_>>();
            assert_eq!(terminals.len(), 1);
            assert_eq!(terminals[0].links().run_id(), Some(&projection.run_id()));
            assert!(host.fatal_error().unwrap().is_none());
            host.close().expect("ordinary failure leaves host healthy");
        }
    }

    {
        let root = TempDir::new().unwrap();
        let target = explicit_home_contained_task_package(
            true,
            "fixture01.configuration-target",
            [0, 0, 255],
            [255, 0, 0],
        );
        let recovery_source = explicit_home_contained_task_package(
            true,
            "fixture01.configuration-recovery",
            [0, 0, 255],
            [255, 0, 0],
        );
        let mut archive = zip::ZipArchive::new(Cursor::new(recovery_source)).unwrap();
        let mut recovery = ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            if entry.name() == "control.json" {
                let mut control: Value = serde_json::from_slice(&bytes).unwrap();
                for key in ["capture_interval_ms", "step_timeout_ms", "timeout_ms"] {
                    control.as_object_mut().unwrap().remove(key);
                }
                bytes = serde_json::to_vec(&control).unwrap();
            }
            recovery
                .start_file(
                    entry.name(),
                    FileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            recovery.write_all(&bytes).unwrap();
        }
        let recovery = recovery.finish().unwrap().into_inner();
        let target_path = root.path().join("configuration-target.zip");
        let recovery_path = root.path().join("configuration-recovery.zip");
        fs::write(&target_path, &target).unwrap();
        fs::write(&recovery_path, &recovery).unwrap();
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        state
            .transition_capture_after_input
            .store(true, Ordering::Release);
        *state.input_selection.lock().unwrap() = Some(InputSelectionContext {
            backend: TouchBackendName::AdbShellInput,
            serial: "neutral-recovery".to_owned(),
        });
        *state.capture_selection.lock().unwrap() = Some(CaptureSelectionContext {
            nemu_frame: None,
            requested: CaptureBackendChoice::Adb,
            configured_adb: "neutral-adb".to_owned(),
            configured_serial: Some("neutral-recovery".to_owned()),
            resolved_adb: "neutral-adb".to_owned(),
            selected_serial: "neutral-recovery".to_owned(),
            mumu: None,
        });
        let configured_instance = instance_id();
        // A neutral fake serial: a bound serial is redacted for the whole test process.
        let target_config = DeviceTarget {
            serial: Some(DeviceSerial::handset(
                "TESTSERIAL0004",
                "fixture01.instance",
            )),
            ..DeviceTarget::default()
        };
        let adb = AdbConfig {
            adb_path: "neutral-adb".to_owned(),
            ..AdbConfig::default()
        };
        let registry = ExecutionBackendRegistry::new([ExecutionBackendRegistration::new(
            "fixture01.instance",
            configured_instance,
            "neutral.application",
            TouchBackendConfig::new(
                adb.clone(),
                target_config.clone(),
                MaaTouchConfig::default(),
            )
            .with_requested(TouchBackendChoice::AdbShellInput),
            CaptureBackendConfig::new(adb, target_config).with_requested(CaptureBackendChoice::Adb),
        )
        .unwrap()])
        .unwrap();
        let resolved = registry.resolve("fixture01.instance").unwrap();
        let host = RuntimeHost::start(
            config(&root),
            Arc::new(
                FakeProvider::one("fixture01.instance", configured_instance, state.clone())
                    .with_resolved_override(Arc::new(std::sync::Mutex::new(resolved))),
            ),
        )
        .unwrap();
        let client = RuntimeClient::connect(RuntimeClientConfig::new(
            root.path(),
            actingcommand_runtime_client::RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli,
        ))
        .unwrap();
        let request = ContainedTaskRequest::new(target_path.display().to_string())
            .unwrap()
            .with_recovery(
                ContainedTaskRecoveryBinding::new(recovery_path.display().to_string()).unwrap(),
            )
            .unwrap();
        let output = client
            .run_contained_task("fixture01.instance", request)
            .unwrap();
        assert!(matches!(
            output.receipt().result(),
            Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success,
                ..
            })
        ));
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .unwrap();
        let configurations = events
            .iter()
            .filter(|event| event.event_type() == EventType::ArtifactVerified)
            .flat_map(|event| event.artifacts())
            .filter(|artifact| {
                artifact.kind() == ArtifactKind::DiagnosticJson
                    && artifact.producer() == ArtifactProducer::ArtifactStore
            })
            .filter_map(|artifact| {
                let value: serde_json::Value = serde_json::from_slice(
                    &read_projected_verified(root.path(), &artifact.project(true)).unwrap(),
                )
                .unwrap();
                (value
                    .get("schema_version")
                    .and_then(serde_json::Value::as_str)
                    == Some(actingcommand_contract::EFFECTIVE_CONFIGURATION_SCHEMA))
                .then(|| serde_json::from_value::<EffectiveConfigurationRecord>(value).unwrap())
            })
            .collect::<Vec<_>>();
        assert_eq!(
            configurations.len(),
            4,
            "one initial, first capture, recovery, first committed input"
        );
        let recovery_record = configurations
            .iter()
            .find(|record| {
                matches!(
                    record.facts,
                    EffectiveConfigurationFacts::EntryRecovery { .. }
                )
            })
            .unwrap();
        let EffectiveConfigurationFacts::EntryRecovery {
            package_label,
            timing,
        } = &recovery_record.facts
        else {
            unreachable!()
        };
        assert_eq!(package_label, "fixture01.configuration-recovery");
        assert_eq!(timing.task_timeout.milliseconds, 60_000);
        assert_eq!(timing.step_timeout.milliseconds, 5_000);
        assert_eq!(timing.capture_interval.milliseconds, 50);
        assert_eq!(
            timing.operations[0].timeout.source,
            EffectiveTimingSource::Default
        );
        assert_eq!(
            timing.operations[0].interval.source,
            EffectiveTimingSource::Default
        );
        assert_eq!(
            timing.operations[0].postdelay.source,
            EffectiveTimingSource::NotSpecified
        );
        assert!(!timing.operations[0].expect_after);
        assert_eq!(state.input_count.load(Ordering::Acquire), 1);
        assert!(state.capture_count.load(Ordering::Acquire) > 1);
        assert_eq!(events.iter().filter(|event| matches!(event.payload(), EventPayload::Task(TaskPayload::Semantic(payload)) if matches!(payload.fact(), TaskSemanticFact::RunStarted))).count(), 1);
        host.close().unwrap();
    }

    for (declared_page, explicit_home, starts_home, extracted_personal) in [
        ("home", false, true, None),
        ("terminal", false, true, None),
        ("home", true, true, None),
        ("home", true, false, None),
        ("home", false, true, Some(false)),
        ("home", false, true, Some(true)),
    ] {
        let mut files = zero_input_files.clone();
        let mut task = task.clone();
        task["operations"] = json!([]);
        task["target_page"] = json!(declared_page);
        task["post_admission_ocr"]["page_ids"] = json!([declared_page]);
        task["scheduling_outcome"]["mappings"][0]["terminal_pages"] = json!([declared_page]);
        if let Some(personal) = extracted_personal {
            let field = &mut task["post_admission_ocr"]["fields"][0];
            field["privacy"] = json!(if personal { "personal" } else { "public" });
            field["text_extraction"] = json!({"mode":"strip_declared_suffix_v1","suffix":[
                {"type":"ascii_digits","count":2}, {"type":"literal","value":"/"},
                {"type":"ascii_digits","count":4}, {"type":"literal","value":":"},
                {"type":"ascii_digits","count":2}, {"type":"literal","value":"期限"}
            ]});
        }
        files.insert(
            "resources/operations/task/task.json".into(),
            serde_json::to_vec(&task).unwrap(),
        );
        if explicit_home {
            let pack_path = "resources/recognition/neutral.test.pack.json";
            let mut pack: Value = serde_json::from_slice(&files[pack_path]).unwrap();
            for (id, color) in [
                ("home/green_anchor", [0, 255, 0]),
                ("home/alternate_anchor", [255, 255, 255]),
            ] {
                pack["targets"].as_array_mut().unwrap().push(json!({
                    "type":"color","id":id,"region":{"x":1,"y":0,"width":1,"height":1},
                    "expected":color
                }));
            }
            files.insert(pack_path.into(), serde_json::to_vec(&pack).unwrap());
            let pages_path = "resources/recognition/neutral.test.pages.json";
            let mut pages: Value = serde_json::from_slice(&files[pages_path]).unwrap();
            pages["pages"][0]["any_of"] = json!([["home/green_anchor", "home/alternate_anchor"]]);
            files.insert(pages_path.into(), serde_json::to_vec(&pages).unwrap());
        }
        let mut package = ZipWriter::new(Cursor::new(Vec::new()));
        for (path, bytes) in files {
            package
                .start_file(
                    path,
                    FileOptions::default().compression_method(zip::CompressionMethod::Stored),
                )
                .unwrap();
            package.write_all(&bytes).unwrap();
        }
        let bytes = package.finish().unwrap().into_inner();
        let root = TempDir::new().unwrap();
        let package_path = root.path().join("zero-input-fields.zip");
        fs::write(&package_path, &bytes).unwrap();
        let state = Arc::new(FakeState::default());
        state.physical_task_geometry.store(true, Ordering::Release);
        // Workflow #371-3: an entry that matches at once takes one frame; one that never
        // matches waits its window before it fails.
        if explicit_home {
            if starts_home {
                state.fail_capture_on.store(2, Ordering::Release);
                state
                    .transient_capture_failure
                    .store(true, Ordering::Release);
            } else {
                state
                    .transition_capture_after_capture
                    .store(1, Ordering::Release);
            }
        }
        let vision = Arc::new(FakeVisionProvider::default());
        let host = RuntimeHost::start(
            config(&root),
            Arc::new(
                FakeProvider::one("neutral.instance", instance_id(), state.clone())
                    .with_vision_provider(Arc::new(FieldEvidenceProvider(
                        vision.clone(),
                        extracted_personal.map(|_| " home09/2803:59期限 "),
                    ))),
            ),
        )
        .expect("formal zero-input host");
        let client = RuntimeClient::connect(RuntimeClientConfig::new(
            root.path(),
            actingcommand_runtime_client::RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli,
        ))
        .expect("official client");
        let result = client.run_contained_task(
            "neutral.instance",
            ContainedTaskRequest::new(package_path.display().to_string()).unwrap(),
        );
        let events = host
            .query_persisted_events_for_test(EventQuery::default())
            .unwrap();
        assert_eq!(state.input_count.load(Ordering::Acquire), 0);
        if explicit_home && !starts_home {
            assert!(state.capture_count.load(Ordering::Acquire) >= 1);
        } else {
            assert_eq!(state.capture_count.load(Ordering::Acquire), 1);
        }
        assert_eq!(
            vision.ocr_calls.load(Ordering::Acquire),
            u64::from(declared_page == "home" && starts_home)
        );
        if explicit_home {
            let facts = events
                .iter()
                .filter_map(|event| match event.payload() {
                    EventPayload::Task(TaskPayload::Semantic(payload)) => Some(payload.fact()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                facts
                    .iter()
                    .filter(|fact| matches!(fact,
                        TaskSemanticFact::EntryRecognition {
                            phase: TaskEntryRecognitionPhase::Initial, required_pages, matched, ..
                        } if required_pages == &["neutral/home"] && *matched == starts_home
                    ))
                    .count(),
                1
            );
            assert!(facts.iter().any(|fact| matches!(
                fact,
                TaskSemanticFact::EntryRecoveryDecision { required: false }
            )));
            assert!(!facts.iter().any(|fact| matches!(
                fact,
                TaskSemanticFact::EntryRecoveryPackageAdmitted { .. }
                    | TaskSemanticFact::EntryRecoveryCompleted { .. }
                    | TaskSemanticFact::StepStarted { .. }
            )));
            assert!(facts.iter().any(|fact| matches!(fact,
                TaskSemanticFact::EntryTargetDisposition { disposition, outcome }
                    if (*disposition == TaskEntryTargetDisposition::Started && starts_home && outcome.is_none())
                        || (*disposition == TaskEntryTargetDisposition::FailClosed && !starts_home
                            && outcome.as_ref().map(|outcome| outcome.code().as_str()) == Some("contained_task_home_entry_not_matched"))
            )));
        }
        let terminals = events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    fact @ TaskSemanticFact::TerminalCommitted { .. } => Some((event, fact)),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(terminals.len(), 1, "exactly one terminal: {result:?}");
        if declared_page == "home" && starts_home {
            let output = result.expect("official zero-input fields receipt");
            assert!(
                matches!(output.receipt().result(), Some(RuntimeResult::ContainedTaskCompleted {
                task_result: TaskOutcome::Success, executed_steps: 0, final_page: Some(page), ..
            }) if page == "neutral/home")
            );
            assert!(matches!(
                terminals[0].1,
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Success,
                    executed_steps: Some(0),
                    ..
                }
            ));
            let projection = output
                .official_ocr_fields_projection()
                .expect("verified report projection");
            assert_eq!(projection.failure(), None);
            assert_eq!(projection.records().len(), 1);
            assert_eq!(terminals[0].0.links().run_id(), Some(&projection.run_id()));
            let summary_event = events
                .iter()
                .find(|event| event.event_type() == EventType::CaptureSummaryCommitted)
                .expect("terminal capture summary");
            assert_eq!(
                summary_event.links().run_id(),
                terminals[0].0.links().run_id()
            );
            assert!(summary_event.sequence() < terminals[0].0.sequence());
            let EventPayload::Capture(CapturePayload::SummaryCommitted(summary)) =
                summary_event.payload()
            else {
                panic!("typed terminal capture summary");
            };
            assert_eq!(summary.summary().frames().len(), 1);
            assert_eq!(
                summary.summary().frames()[0].artifact().frame_id(),
                Some(&projection.records()[0].frame_id())
            );
            assert!(summary.summary().pinned().iter().any(|pin| {
                pin.reason() == PinnedFrameReason::Terminal && pin.frame_index() == Some(0)
            }));
            let value = serde_json::to_value(projection).unwrap();
            if extracted_personal == Some(true) {
                let field = &value["records"][0]["fields"][0];
                assert_eq!(field["redacted"], true);
                assert_eq!(field["raw_text"], Value::Null);
                assert_eq!(field["normalized_text"], Value::Null);
                assert_eq!(field["value"], Value::Null);
                assert!(field.get("extraction").is_none());
                assert!(
                    !serde_json::to_string(projection)
                        .unwrap()
                        .contains("home09/2803:59")
                );
            } else {
                assert_eq!(value["records"][0]["fields"][0]["value"]["value"], "home");
            }
            if extracted_personal == Some(false) {
                let field = &value["records"][0]["fields"][0];
                assert_eq!(field["raw_text"], " home09/2803:59期限 ");
                assert_eq!(field["normalized_text"], "home09/2803:59期限");
                assert_eq!(
                    field["extraction"],
                    json!({
                        "rule_version":"strip_declared_suffix_v1",
                        "matched_suffix":{"start":4,"end":20},
                        "extracted_text":"home","extracted_range":{"start":0,"end":4}
                    })
                );
            }
            assert_eq!(
                value["records"][0]["frame_id"],
                value["observations"][0]["frame_id"]
            );
            let diagnostics = events
                .iter()
                .filter(|event| event.event_type() == EventType::ArtifactVerified)
                .flat_map(|event| event.artifacts())
                .filter(|artifact| {
                    artifact.kind() == ArtifactKind::DiagnosticJson
                        && artifact.producer() == ArtifactProducer::CapturePipeline
                })
                .collect::<Vec<_>>();
            assert_eq!(diagnostics.len(), 2, "one observation and one final report");
            for artifact in diagnostics {
                assert_eq!(artifact.run_id(), Some(&projection.run_id()));
                assert_eq!(
                    artifact.frame_id(),
                    Some(&projection.records()[0].frame_id())
                );
                if let Some(personal) = extracted_personal {
                    assert_eq!(
                        artifact.project(true).redaction_state,
                        if personal {
                            ArtifactRedactionState::Pending
                        } else {
                            ArtifactRedactionState::NotRequired
                        }
                    );
                    let stored: Value = serde_json::from_slice(
                        &read_projected_verified(root.path(), &artifact.project(true)).unwrap(),
                    )
                    .unwrap();
                    if let Some(report) = stored.get("report") {
                        let field = &report["records"][0]["fields"][0];
                        assert_eq!(field["raw_text"], " home09/2803:59期限 ");
                        assert_eq!(field["normalized_text"], "home09/2803:59期限");
                        assert_eq!(field["value"]["value"], "home");
                        assert_eq!(
                            field["extraction"]["matched_suffix"],
                            json!({"start":4,"end":20})
                        );
                        assert_eq!(field["extraction"]["extracted_text"], "home");
                        assert_eq!(report["declaration"], task["post_admission_ocr"]);
                    }
                }
            }
        } else {
            assert!(matches!(
                terminals[0].1,
                TaskSemanticFact::TerminalCommitted {
                    task_result: TaskOutcome::Failure,
                    executed_steps: Some(0),
                    ..
                }
            ));
            match result {
                Ok(output) => {
                    assert_eq!(output.receipt().state(), RuntimeReceiptState::Failed);
                    assert!(output.official_ocr_fields_projection().is_none());
                }
                Err(error) => assert!(!error.is_fatal(), "page mismatch is a contained failure"),
            }
            assert!(
                !events
                    .iter()
                    .any(|event| event.event_type() == EventType::TaskCompleted)
            );
        }
        drop(client);
        host.close().expect("zero-input run leaves host healthy");
    }
}
