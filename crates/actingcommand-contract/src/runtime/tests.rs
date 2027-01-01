// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::{
    ArtifactIssuePolicy, ArtifactKind, ArtifactLinksDraft, ArtifactProducer,
    ArtifactRedactionState, ArtifactStoreIssuer, AuditInput, ClientActionKind, EventDraft,
    EventLinksDraft, EventOrigin, EventPayloadDraft, EventSeverity, EventType, IdentifierIssuer,
    LeasePayloadDraft, OriginModule, RetentionClass, RuntimeMonitorState, RuntimePayloadDraft,
    SanitizationError, SecretField, SecretFingerprinter, Sha256Fingerprint,
};

struct RejectSecrets;

// Workflow #257 SIGNATURE-REPLAY-v1: typed contract specification.
#[test]
fn diagnostic_signatures_validate_typed_conditions_origins_and_prefixes() {
    use crate::*;
    let ids = issuer();
    let definition = DiagnosticSignatureDefinition {
        signature_id: "close_unconfirmed".into(),
        version: 1,
        origin_module: OriginModule::Runtime,
        diagnostic_code: DiagnosticCode::RuntimeDiagnostic,
        event_type: EventType::RuntimeFailed,
        minimum_severity: EventSeverity::Error,
        lifecycle: Some(SignatureLifecyclePredicate {
            operation: Some("close_execution_session".into()),
            ..Default::default()
        }),
    };
    definition.validate().unwrap();
    let mut invalid = definition.clone();
    invalid.version = 0;
    assert!(invalid.validate().is_err());
    invalid = definition.clone();
    invalid.lifecycle.as_mut().unwrap().operation = Some("close.*".into());
    assert!(invalid.validate().is_err());
    let mut wire = serde_json::to_value(&definition).unwrap();
    wire["jsonpath"] = serde_json::json!("$.payload");
    assert!(serde_json::from_value::<DiagnosticSignatureDefinition>(wire).is_err());
    let registration = SignatureRegistrationRef {
        signature_id: definition.signature_id.clone(),
        version: 1,
        event_id: *ids.mint_event_id().unwrap().transport(),
        sequence: 1,
    };
    for operation in [
        RuntimeOperation::RegisterDiagnosticSignature {
            definition: Box::new(definition.clone()),
        },
        RuntimeOperation::RetireDiagnosticSignature { registration },
        RuntimeOperation::MatchDiagnosticSignatures {
            request: Box::new(RuntimeSignatureMatchRequest {
                input_state_root: "private-historical-root".into(),
                input_through: 1,
                catalog_through: 1,
                page: SignaturePageRequest::default(),
            }),
        },
    ] {
        assert!(!format!("{operation:?}").contains("private-historical-root"));
        let request = RuntimeRequest::new(
            ids.mint_request_id().unwrap(),
            ids.mint_correlation_id().unwrap(),
            None,
            EventActor::Lab,
            EventSource::Lab,
            1,
            operation,
        )
        .unwrap();
        let decoded: RuntimeRequest =
            serde_json::from_value(serde_json::to_value(request).unwrap()).unwrap();
        decoded.validate().unwrap();
    }
    let record = LedgerSignatureEvent::Registered { definition };
    let draft = EventDraft::new(
        ids.mint_event_id().unwrap(),
        1,
        EventSeverity::Info,
        EventOrigin::new(
            EventSource::Lab,
            OriginModule::GlobalLedger,
            EventActor::Lab,
        ),
        EventLinksDraft::default(),
        LedgerPayloadDraft::signature(record, AuditInput::new()).into(),
    )
    .sanitize(&RejectSecrets)
    .unwrap();
    let payload = draft.payload();
    payload.validate().unwrap();
    assert_eq!(payload.sensitivity(), Sensitivity::Internal);
    let decoded: EventPayload =
        serde_json::from_value(serde_json::to_value(payload).unwrap()).unwrap();
    assert_eq!(&decoded, payload);
    assert!(
        !serde_json::to_string(&payload.public_projection())
            .unwrap()
            .contains("close_unconfirmed")
    );
    let prefix = SignaturePrefixIdentity {
        through_sequence: 2,
        observed_through_sequence: 2,
        event_count: 2,
        sha256: format!("sha256:{}", "a".repeat(64)),
        complete: true,
        scope: None,
    };
    prefix.validate().unwrap();
    let mut invalid = prefix.clone();
    invalid.event_count = 1;
    assert!(invalid.validate().is_err());
    let page = SignatureReplayPage {
        input: prefix.clone(),
        catalog: prefix,
        active_signatures: 1,
        matched_count: 0,
        missing_fields_count: 0,
        gaps: vec![],
        row_offset: 0,
        rows: vec![],
        next_cursor: None,
    };
    page.validate().unwrap();
    assert!(page.evidence_complete());
    let mut invalid = page;
    invalid.input.complete = false;
    assert!(invalid.validate().is_err());
    invalid.gaps.push(SignatureReplayGap::InputIncomplete);
    invalid.validate().unwrap();
    assert!(!invalid.evidence_complete());
    assert!(
        SignaturePageRequest {
            limit: 0,
            cursor: None
        }
        .validate()
        .is_err()
    );
}

#[test]
fn runtime_lifecycle_causes_roundtrip_and_project() {
    use crate::{
        CleanupCauseDraft, CleanupCauseSeverity, DiagnosticDetailDraft, EventPayload,
        LifecycleCauseDraft, LifecycleFailurePhase, LifecycleNativeDetail, ProjectionPayload,
        RuntimeLifecycleFailureDraft, RuntimePayload, Sensitivity,
    };
    let ids = issuer();
    let epoch = *ids.mint_owner_epoch().expect("epoch").transport();
    let instance = *ids.mint_instance_id().expect("instance").transport();
    let entered = *ids.mint_event_id().expect("entered").transport();
    let groups = vec![
        crate::ResourceDisposition {
            scope: crate::ResourceDispositionScope::OperationResources,
            resource_count: 3,
            quiescence: crate::ResourceQuiescence::Unconfirmed,
        },
        crate::ResourceDisposition {
            scope: crate::ResourceDispositionScope::SessionBackends,
            resource_count: 0,
            quiescence: crate::ResourceQuiescence::Confirmed,
        },
    ];
    let recovery = crate::AdbTargetRecovery {
        endpoint: Some(LifecycleNativeDetail::new("private-endpoint:5555", false)),
        initial_error: Some(LifecycleNativeDetail::new(
            "preserved device offline",
            false,
        )),
        path: crate::AdbRecoveryPath::TargetDisconnectConnect,
        budget_ms: 12000,
        steps: vec![crate::AdbRecoveryStep {
            phase: crate::AdbRecoveryPhase::Verify,
            attempt: 2,
            elapsed_ms: 200,
            command: Some(crate::AdbCommandEvidence {
                succeeded: false,
                exit_code: Some(1),
                stdout: None,
                stderr: Some(LifecycleNativeDetail::new("error: device offline", false)),
                stdout_lossy_decode: false,
                stderr_lossy_decode: false,
                state: crate::AdbTransportState::Offline,
                raw_text_redacted: false,
                outcome: None,
            }),
            error: Some(LifecycleNativeDetail::new(
                "original verification failure",
                false,
            )),
            outcome: None,
        }],
        final_state: crate::AdbTransportState::Offline,
        recovered: false,
        dropped_count: 0,
        outcome: None,
    };
    // Ledger revision 3 (Workflow #378 A3): the failure is the payload's outcome, with its
    // `operation` and `stage`; the cause and the cleanup are its links, and native text rides
    // on foreign links. The record keeps the typed context.
    let detail = DiagnosticDetailDraft::new(
        "native",
        crate::codes::ContractLocation::OpenCapturePipeline.location(),
        "maatouch",
        "close",
    );
    let failure = crate::outcome::Outcome::new(RuntimeErrorCode::BackendOperationFailed)
        .operation(crate::codes::ContractLocation::ControlInstance)
        .stage(crate::codes::ContractLocation::OpenCapturePipeline);
    let lifecycle = RuntimeLifecycleFailureDraft::new(epoch, "runtime_host", failure.clone())
        .with_resource_dispositions(Some(groups.clone()))
        .with_runtime_code(Some(RuntimeErrorCode::RuntimeHalted))
        .with_instance_id(Some(instance))
        .with_entered_event_id(Some(entered))
        .with_adb_recovery(Some(recovery.clone()))
        .with_primary_detail(Some(detail.clone()))
        .with_cleanup_cause(Some(CleanupCauseDraft::new(
            RuntimeErrorCode::BackendOpenFailed,
            CleanupCauseSeverity::Fatal,
            Some(detail.clone()),
        )))
        .with_cause(Some(
            LifecycleCauseDraft::new(
                LifecycleFailurePhase::Reset,
                "maatouch",
                RuntimeErrorCode::CaptureFailed,
                CleanupCauseSeverity::Transient,
            )
            .with_native_detail(LifecycleNativeDetail::new(
                "stderr C:\\private\\native.log\nreset failed",
                false,
            )),
        ));
    let sanitize = |lifecycle| {
        EventDraft::new(
            ids.mint_event_id().expect("event"),
            1,
            EventSeverity::Fatal,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            RuntimePayloadDraft::failed_with_lifecycle(
                crate::DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::Indeterminate,
                DiagnosticDetailDraft::new(
                    "runtime_lifecycle",
                    crate::outcome::Location::relayed("runtime_lifecycle_session_close")
                        .expect("registered stage"),
                    "runtime_host",
                    "close_execution_kernel",
                ),
                lifecycle,
                AuditInput::new(),
            )
            .into(),
        )
        .sanitize(&RejectSecrets)
    };
    let draft = sanitize(lifecycle.clone()).expect("valid lifecycle");
    let wire = serde_json::to_string(draft.payload()).expect("wire");
    let restored: EventPayload = serde_json::from_str(&wire).expect("round trip");
    restored.validate().expect("validated round trip");
    assert_eq!(restored, *draft.payload());
    assert_eq!(restored.sensitivity(), Sensitivity::Sensitive);
    let EventPayload::Runtime(RuntimePayload::Failed(outcome)) = &restored else {
        panic!("runtime failed");
    };
    let record = outcome.lifecycle_failure().expect("lifecycle metadata");
    assert_eq!(record.resource_dispositions(), Some(groups.as_slice()));
    assert_eq!(record.adb_recovery(), Some(&recovery));
    assert_eq!(record.owner_epoch(), epoch);
    assert_eq!(record.instance_id(), Some(instance));
    assert_eq!(record.entered_event_id(), Some(entered));
    assert_eq!(record.source(), "runtime_host");
    // Ledger revision 3 (acceptance CL-M3): the receipt's Runtime code is the outcome's value.
    assert_eq!(
        outcome.outcome().value("runtime_code"),
        Some(&serde_json::json!(RuntimeErrorCode::RuntimeHalted.as_str()))
    );
    assert_eq!(
        record.cause().expect("cause").phase(),
        LifecycleFailurePhase::Reset
    );
    assert_eq!(record.cleanup_detail(), record.primary_detail());
    let failure_record = outcome.outcome();
    assert_eq!(
        failure_record.code(),
        &RuntimeErrorCode::BackendOperationFailed.code()
    );
    assert_eq!(
        failure_record.value("operation"),
        Some(&serde_json::json!("control_instance"))
    );
    assert_eq!(
        failure_record.value("stage"),
        Some(&serde_json::json!("open_capture_pipeline"))
    );
    let [cause, cleanup] = failure_record.causes() else {
        panic!("a cause link and a cleanup link")
    };
    assert_eq!(cause.relation().as_str(), "caused_by");
    assert_eq!(
        cause.outcome().code(),
        &RuntimeErrorCode::CaptureFailed.code()
    );
    let [native] = cause.outcome().causes() else {
        panic!("the cause's native text")
    };
    assert_eq!(
        native.outcome().value("raw_text"),
        Some(&serde_json::json!(
            "stderr C:\\private\\native.log\nreset failed"
        ))
    );
    assert_eq!(cleanup.relation().as_str(), "cleanup");
    assert_eq!(
        cleanup.outcome().code(),
        &RuntimeErrorCode::BackendOpenFailed.code()
    );
    let full =
        serde_json::to_string(&ProjectionPayload::Full(Box::new(restored.clone()))).expect("full");
    let public = serde_json::to_string(&restored.public_projection()).expect("public");
    assert!(full.contains("private"));
    assert!(!public.contains("private"));
    assert!(full.contains("preserved device offline"));
    assert!(!public.contains("preserved device offline"));
    assert!(!public.contains("private-endpoint"));
    assert!(public.contains("reset"));
    assert!(public.contains("control_instance"));
    assert!(public.contains("backend_operation_failed"));
    assert!(public.contains("resource_dispositions"));
    assert!(public.contains("operation_resources"));
    for invalid in [Vec::new(), vec![groups[0], groups[0]], vec![groups[0]; 3]] {
        assert!(sanitize(lifecycle.clone().with_resource_dispositions(Some(invalid))).is_err());
    }
    let without_groups = sanitize(lifecycle.clone().with_resource_dispositions(None))
        .expect("old lifecycle without grouped evidence");
    let old_group_wire =
        serde_json::to_string(without_groups.payload()).expect("old lifecycle wire");
    assert!(!old_group_wire.contains("resource_dispositions"));
    let restored_old: EventPayload =
        serde_json::from_str(&old_group_wire).expect("old lifecycle reader");
    restored_old
        .validate()
        .expect("old lifecycle remains valid");
    let EventPayload::Runtime(RuntimePayload::Failed(old_outcome)) = restored_old else {
        panic!("old lifecycle failure");
    };
    assert!(
        old_outcome
            .lifecycle_failure()
            .unwrap()
            .resource_dispositions()
            .is_none()
    );
    let forged = wire.replace(
        "\"declared_sensitivity\":\"sensitive\"",
        "\"declared_sensitivity\":\"public\"",
    );
    let forged: EventPayload = serde_json::from_str(&forged).expect("syntactic forged record");
    assert!(forged.validate().is_err());
    let mut overflow = recovery.clone();
    overflow.steps.resize(8, recovery.steps[0].clone());
    assert!(overflow.validate().is_err());
    // NATIVE-DETAIL (N7): a constructor cleans these texts, so only a value read back holds them,
    // and the check refuses it.
    for invalid in [
        "x".repeat(1025),
        "token=private".to_owned(),
        "bad\0detail".to_owned(),
    ] {
        let read_back: LifecycleNativeDetail = serde_json::from_value(serde_json::json!({
            "text": invalid,
            "truncated": false,
            "declared_sensitivity": "sensitive"
        }))
        .expect("a native detail as a record holds it");
        assert!(sanitize(lifecycle.clone().with_native_detail(Some(read_back))).is_err());
    }
    let old = EventDraft::new(
        ids.mint_event_id().expect("old event"),
        1,
        EventSeverity::Error,
        EventOrigin::new(
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
        ),
        EventLinksDraft::default(),
        RuntimePayloadDraft::failed(
            crate::DiagnosticCode::RuntimeDiagnostic,
            EffectDisposition::Indeterminate,
            failure,
            detail,
            AuditInput::new(),
        )
        .into(),
    )
    .sanitize(&RejectSecrets)
    .expect("old shape");
    let old_wire = serde_json::to_string(old.payload()).expect("old wire");
    assert!(!old_wire.contains("lifecycle_failure"));
    let old_restored: EventPayload = serde_json::from_str(&old_wire).expect("old record read");
    old_restored.validate().expect("old record valid");
}

// Task Contract: Workflow #257 / C1B9. Test class: specification criterion.
#[test]
fn resource_quiescence_causes_roundtrip_and_project() {
    use crate::{
        CleanupCauseSeverity, DiagnosticDetailDraft, EventPayload, LifecycleCauseDraft,
        LifecycleFailurePhase, OwnerResourceDisposition, ProjectionPayload, ResourceQuiescence,
        RuntimeLifecycleFailureDraft, RuntimePayload, RuntimeResourceClosePhase,
        RuntimeResourceKind, Sensitivity,
    };
    let ids = issuer();
    let epoch = *ids.mint_owner_epoch().expect("epoch").transport();
    let instance = *ids.mint_instance_id().expect("instance").transport();
    // Workflow #269 NEMU-STDIO-FACTS-v1: bounded facts retain unknowns privately.
    let stdio = crate::VendorStdioFacts {
        process_id: 71,
        process_created_filetime: crate::StdioFact::Known(123),
        started_filetime: 124,
        steps: vec![crate::StdioStep {
            phase: crate::StdioPhase::Close,
            api: crate::StdioApi::Close,
            target: crate::StdioReference::CaptureStdout,
            source: None,
            completed_filetime: 126,
            returned: -1,
            error: Some(crate::StdioNativeError::Crt {
                errno: Ok(9),
                dos_errno: Ok(6),
            }),
            before: Some(crate::StdioReferenceFact {
                reference: crate::StdioReference::CaptureStdout,
                observed_filetime: 125,
                fd: Some(3),
                handle: crate::StdioFact::Known(99),
                metadata_from: Some(crate::StdioReference::CaptureStdout),
                flags: crate::StdioFact::Known(1),
                file_identity: crate::StdioFact::Unknown(crate::StdioUnknown::QueryFailed(
                    crate::StdioNativeError::Win32 { code: 50 },
                )),
            }),
            after: None,
            related: None,
            target_retirement: None,
        }],
        dropped_count: 0,
        paths: Vec::new(),
        restart_manager: None,
    };
    let lifecycle = RuntimeLifecycleFailureDraft::new(
        epoch,
        "execution_kernel",
        crate::outcome::Outcome::new(RuntimeErrorCode::BackendOperationFailed),
    )
    .with_runtime_code(Some(RuntimeErrorCode::RuntimeHalted))
    .with_instance_id(Some(instance))
    .with_cause(Some(
        LifecycleCauseDraft::new(
            LifecycleFailurePhase::ResourceClose,
            "nemu_ipc",
            RuntimeErrorCode::BackendOperationFailed,
            CleanupCauseSeverity::Fatal,
        )
        .with_native_detail(crate::LifecycleNativeDetail::new(
            "first close detail",
            false,
        ))
        .with_last_native_detail(Some(crate::LifecycleNativeDetail::new(
            "last close detail",
            false,
        )))
        .with_resource_context(
            RuntimeResourceKind::ProviderConnection,
            RuntimeResourceClosePhase::DisconnectCall,
            Some(1),
            Some(7),
            ResourceQuiescence::Unconfirmed,
            OwnerResourceDisposition::Unconfirmed,
            3,
            0,
        )
        .with_vendor_stdio_facts(Some(stdio.clone())),
    ));
    let draft = EventDraft::new(
        ids.mint_event_id().expect("event"),
        1,
        EventSeverity::Fatal,
        EventOrigin::new(
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
        ),
        EventLinksDraft::default(),
        RuntimePayloadDraft::failed_with_lifecycle(
            crate::DiagnosticCode::RuntimeDiagnostic,
            EffectDisposition::Indeterminate,
            DiagnosticDetailDraft::new(
                "resource_quiescence",
                crate::outcome::Location::relayed("runtime_lifecycle_session_close")
                    .expect("registered stage"),
                "execution_kernel",
                "close_resources",
            ),
            lifecycle,
            AuditInput::new(),
        )
        .into(),
    )
    .sanitize(&RejectSecrets)
    .expect("valid resource quiescence");
    let wire = serde_json::to_string(draft.payload()).expect("wire");
    let restored: EventPayload = serde_json::from_str(&wire).expect("round trip");
    restored.validate().expect("validated round trip");
    let EventPayload::Runtime(RuntimePayload::Failed(outcome)) = &restored else {
        panic!("runtime failure payload");
    };
    let cause = outcome
        .lifecycle_failure()
        .and_then(|failure| failure.cause())
        .expect("resource cause");
    assert_eq!(
        cause.resource(),
        Some(RuntimeResourceKind::ProviderConnection)
    );
    assert_eq!(
        cause.resource_phase(),
        Some(RuntimeResourceClosePhase::DisconnectCall)
    );
    assert_eq!(cause.candidate_index(), Some(1));
    assert_eq!(cause.native_instance(), Some(7));
    assert_eq!(cause.quiescence(), Some(ResourceQuiescence::Unconfirmed));
    assert_eq!(
        cause.owner_disposition(),
        Some(OwnerResourceDisposition::Unconfirmed)
    );
    assert_eq!(cause.observation_count(), Some(3));
    assert_eq!(cause.dropped_count(), Some(0));
    let [cause_link] = outcome.outcome().causes() else {
        panic!("the cause link")
    };
    let [first, last] = cause_link.outcome().causes() else {
        panic!("the cause's first and last native text")
    };
    assert_eq!(first.relation().as_str(), "caused_by");
    assert_eq!(
        first.outcome().value("raw_text"),
        Some(&serde_json::json!("first close detail"))
    );
    assert_eq!(last.relation().as_str(), "related");
    assert_eq!(
        last.outcome().value("raw_text"),
        Some(&serde_json::json!("last close detail"))
    );
    assert_eq!(cause.vendor_stdio(), Some(&stdio));
    assert_eq!(draft.sensitivity(), Sensitivity::Sensitive);

    let full = serde_json::to_string(&ProjectionPayload::Full(Box::new(restored.clone())))
        .expect("full projection");
    let public = serde_json::to_string(&restored.public_projection()).expect("public projection");
    assert!(full.contains("native_instance"));
    assert!(!public.contains("native_instance"));
    assert!(full.contains("last close detail"));
    assert!(!public.contains("last close detail"));
    assert!(full.contains("process_created_filetime"));
    assert!(!public.contains("process_created_filetime"));
    assert!(!public.contains("vendor_stdio"));
    for categorical in [
        "provider_connection",
        "disconnect_call",
        "unconfirmed",
        "observation_count",
        "dropped_count",
    ] {
        assert!(public.contains(categorical), "missing {categorical}");
    }
    let mut bounded = stdio.clone();
    bounded
        .steps
        .resize(crate::MAX_VENDOR_STDIO_STEPS, stdio.steps[0].clone());
    bounded.validate().expect("fixed maximum");
    bounded.steps.push(stdio.steps[0].clone());
    assert!(
        bounded.validate().is_err(),
        "overflow cannot be a valid ledger context"
    );
}

impl SecretFingerprinter for RejectSecrets {
    fn fingerprint(
        &self,
        _field: SecretField,
        _original: &str,
    ) -> Result<Sha256Fingerprint, SanitizationError> {
        Err(SanitizationError::fingerprinter_failure())
    }
}

fn issuer() -> IdentifierIssuer {
    IdentifierIssuer::new().expect("identifier issuer")
}

fn request(operation: RuntimeOperation) -> RuntimeRequest {
    let ids = issuer();
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        operation,
    )
    .expect("runtime request")
}

fn governance_request(operation: RuntimeOperation) -> RuntimeRequest {
    let ids = issuer();
    RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        None,
        EventActor::User,
        EventSource::Ui,
        1,
        operation,
    )
    .expect("governance runtime request")
}

fn token() -> LeaseToken {
    let ids = issuer();
    LeaseToken::new(
        *ids.mint_owner_epoch().expect("epoch").transport(),
        *ids.mint_lease_id().expect("lease").transport(),
        *ids.mint_instance_id().expect("instance").transport(),
        *ids.mint_holder_id().expect("holder").transport(),
        100,
    )
    .expect("lease token")
}

#[test]
fn runtime_request_round_trips_and_builds_verified_event_links() {
    let ids = issuer();
    let request_id = ids.mint_request_id().expect("request id");
    let correlation_id = ids.mint_correlation_id().expect("correlation id");
    let holder_id = ids.mint_holder_id().expect("holder id");
    let request = RuntimeRequest::new(
        request_id,
        correlation_id,
        None,
        EventActor::Lab,
        EventSource::Lab,
        42,
        RuntimeOperation::acquire_lease("node.b", holder_id),
    )
    .expect("request");
    let encoded = serde_json::to_string(&request).expect("serialize request");
    let decoded: RuntimeRequest = serde_json::from_str(&encoded).expect("deserialize request");
    let instance_id = *ids.mint_instance_id().expect("instance id").transport();
    let lease_id = *ids.mint_lease_id().expect("lease id").transport();
    let action_id = *ids.mint_action_id().expect("action id").transport();
    let links = decoded.validate().expect("validate request").event_links(
        Some(instance_id),
        Some(lease_id),
        Some(action_id),
    );
    assert_eq!(links.request_id(), Some(&decoded.request_id()));
    assert_eq!(links.correlation_id(), Some(&decoded.correlation_id()));
    assert_eq!(links.instance_id(), Some(&instance_id));
    assert_eq!(links.lease_id(), Some(&lease_id));
    assert_eq!(links.action_id(), Some(&action_id));
}

#[test]
fn runtime_request_rejects_unknown_fields_schema_origin_and_alias() {
    let valid = serde_json::to_value(request(RuntimeOperation::Health)).expect("request json");
    let mut unknown = valid.clone();
    unknown
        .as_object_mut()
        .expect("object")
        .insert("unexpected".to_string(), serde_json::json!(true));
    assert!(serde_json::from_value::<RuntimeRequest>(unknown).is_err());

    let mut wrong_schema = valid.clone();
    wrong_schema["schema_version"] = serde_json::json!("actingcommand.runtime.request.v0");
    let wrong_schema: RuntimeRequest = serde_json::from_value(wrong_schema).expect("wire shape");
    assert_eq!(
        wrong_schema
            .validate()
            .expect_err("schema must fail")
            .code()
            .as_str(),
        "unsupported_request_schema"
    );

    let mut wrong_origin = valid;
    wrong_origin["actor"] = serde_json::json!("system");
    wrong_origin["source"] = serde_json::json!("system");
    let wrong_origin: RuntimeRequest = serde_json::from_value(wrong_origin).expect("wire shape");
    assert_eq!(
        wrong_origin
            .validate()
            .expect_err("origin must fail")
            .code()
            .as_str(),
        "invalid_client_origin"
    );

    let ids = issuer();
    let bad_alias = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        RuntimeOperation::acquire_lease("", ids.mint_holder_id().expect("holder")),
    );
    assert_eq!(
        bad_alias.expect_err("alias must fail").code().as_str(),
        "invalid_instance_alias"
    );
    for (alias, valid) in [
        ("Neutral.Instance".to_owned(), true),
        (" Ω ".to_owned(), true),
        (" ".to_owned(), true),
        ("é".repeat(128), true),
        ("é".repeat(129), false),
        ("a".repeat(257), false),
        ("".to_owned(), false),
        ("x\0".to_owned(), false),
        ("x\n".to_owned(), false),
        ("x\u{85}".to_owned(), false),
    ] {
        assert_eq!(validate_instance_alias(&alias).is_ok(), valid);
        let operation = RuntimeOperation::ObserveReadonly {
            instance_alias: alias.clone(),
        };
        assert_eq!(operation.validate().is_ok(), valid);
        let scope = crate::FactScope::Instance {
            instance_id: alias.clone(),
        };
        assert_eq!(scope.validate().is_ok(), valid);
        let context = crate::InstanceFactContext {
            instance_id: alias,
            server_id: "server.a".into(),
            game_id: "game.a".into(),
        };
        assert_eq!(context.validate().is_ok(), valid);
    }
}

#[test]
fn runtime_request_debug_redacts_alias_key_and_text() {
    let alias = "127.0.0.1:16384-private";
    let secret_text = "private-input-text";
    let secret_key = "private-key";
    let ids = issuer();
    let acquire = request(RuntimeOperation::acquire_lease(
        alias,
        ids.mint_holder_id().expect("holder"),
    ));
    let text = request(RuntimeOperation::Input {
        frame: None,
        token: token(),
        action: InputAction::Text {
            text: secret_text.to_string(),
        },
    });
    let key = request(RuntimeOperation::Input {
        frame: None,
        token: token(),
        action: InputAction::Key {
            key: secret_key.to_string(),
        },
    });
    let debug = format!("{acquire:?}{text:?}{key:?}");
    assert!(!debug.contains(alias));
    assert!(!debug.contains(secret_text));
    assert!(!debug.contains(secret_key));
}

#[test]
fn application_lifecycle_request_is_instance_scoped_and_carries_no_application_identity() {
    let ids = issuer();
    let operation = RuntimeOperation::application_lifecycle(
        "neutral.instance",
        ids.mint_holder_id().expect("holder"),
        ApplicationLifecycleAction::Restart,
    );
    operation.validate().expect("valid application lifecycle");
    let encoded = serde_json::to_value(&operation).expect("serialize operation");

    assert_eq!(encoded["operation"], "application_lifecycle");
    assert_eq!(encoded["instance_alias"], "neutral.instance");
    assert_eq!(encoded["action"], "restart");
    assert!(encoded.get("application_id").is_none());
    assert!(encoded.get("package").is_none());
    assert!(!format!("{operation:?}").contains("neutral.instance"));
}

#[test]
fn contained_task_request_carries_runtime_resolved_identity_and_bounded_response_deadline() {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request =
        ContainedTaskRequest::new("C:/sealed/neutral-task.zip").expect("contained task request");
    let operation = RuntimeOperation::run_contained_task(
        "neutral.instance",
        ids.mint_holder_id().expect("holder"),
        request,
    );

    operation.validate().expect("valid operation");
    let encoded = serde_json::to_value(&operation).expect("serialize operation");
    assert_eq!(encoded["operation"], "run_contained_task");
    assert_eq!(encoded["instance_alias"], "neutral.instance");
    assert_eq!(
        encoded["request"]["response_deadline_ms"],
        ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS
    );
    assert!(encoded.get("game").is_none());
    assert!(encoded.get("server").is_none());
    assert!(encoded.get("application_id").is_none());
    assert!(!format!("{operation:?}").contains("neutral-task.zip"));
}

#[test]
fn contained_task_deadline_defaults_for_legacy_requests_and_rejects_unbounded_values() {
    let legacy: ContainedTaskRequest = serde_json::from_value(serde_json::json!({
        "package_path": "C:/sealed/neutral-task.zip"
    }))
    .expect("legacy contained-task request");
    assert_eq!(
        legacy.response_deadline_ms(),
        ContainedTaskRequest::DEFAULT_RESPONSE_DEADLINE_MS
    );
    assert!(legacy.clone().with_response_deadline_ms(0).is_err());
    assert!(
        legacy
            .with_response_deadline_ms(ContainedTaskRequest::MAX_RESPONSE_DEADLINE_MS + 1)
            .is_err()
    );
}

// Test class: specification criterion. Task Contract: https://github.com/HS7097/ActingCommand-Workflow/issues/241#issuecomment-5491623342
// Workflow #336 PKG-S4 (option 丙): the recovery binding names its package by its path only.
#[test]
fn contained_task_recovery_binding_is_optional_typed_and_path_only() {
    let legacy =
        ContainedTaskRequest::new("C:/sealed/neutral-task.zip").expect("legacy-shaped request");
    assert!(legacy.recovery().is_none());

    let request = legacy
        .with_recovery(
            ContainedTaskRecoveryBinding::new("C:/sealed/return-home.zip")
                .expect("recovery binding"),
        )
        .expect("request with recovery");
    let recovery = request.recovery().expect("typed recovery binding");
    assert_eq!(recovery.package_path(), "C:/sealed/return-home.zip");
    assert!(ContainedTaskRecoveryBinding::new("").is_err());
    assert!(!format!("{request:?}").contains("return-home.zip"));

    let wire = serde_json::to_value(&request).expect("request encoding");
    assert_eq!(
        wire["recovery"],
        serde_json::json!({"package_path": "C:/sealed/return-home.zip"})
    );
    let decoded: ContainedTaskRequest = serde_json::from_value(wire).expect("request decoding");
    assert_eq!(decoded, request);
}

// Workflow #336 PKG-S4 (option 丙), model M-PKG v1.1 §4.5 S4-T5: on the IPC wire a request
// names its package by its path only. A request without a digest is received; one whose task
// request, recovery binding, package debug request or contained observation request still
// carries `expected_sha256` does not decode.
#[test]
fn s4_t5_a_wire_request_that_names_a_package_digest_is_refused() {
    let ids = issuer();
    let task = ContainedTaskRequest::new("C:/sealed/neutral-task.zip")
        .and_then(|request| {
            request.with_recovery(ContainedTaskRecoveryBinding::new(
                "C:/sealed/return-home.zip",
            )?)
        })
        .expect("contained task request");
    let operations = [
        RuntimeOperation::run_contained_task(
            "neutral.instance",
            ids.mint_holder_id().expect("holder"),
            task,
        ),
        RuntimeOperation::DebugPackage {
            request: PackageDebugRequest::new("C:/sealed/neutral-task.zip").expect("debug request"),
        },
        RuntimeOperation::ObserveContainedPage {
            instance_alias: "neutral.instance".to_owned(),
            request: ContainedObservationRequest::new("C:/sealed/neutral-task.zip", Vec::new())
                .expect("observation request"),
        },
    ];
    let digest = serde_json::json!("0".repeat(64));
    for operation in operations {
        // A Lab request: the Lab sends all three.
        let lab_request = RuntimeRequest::new(
            ids.mint_request_id().expect("request id"),
            ids.mint_correlation_id().expect("correlation id"),
            None,
            EventActor::Lab,
            EventSource::Lab,
            1,
            operation,
        )
        .expect("Lab runtime request");
        let wire = serde_json::to_value(lab_request).expect("request encoding");
        let received: RuntimeRequest =
            serde_json::from_value(wire.clone()).expect("a request without a digest decodes");
        assert_eq!(
            serde_json::to_value(&received).expect("request encoding"),
            wire
        );
        let mut places = vec![vec!["operation", "request"]];
        if wire["operation"]["request"].get("recovery").is_some() {
            places.push(vec!["operation", "request", "recovery"]);
        }
        for place in places {
            let mut refused = wire.clone();
            let member = place
                .iter()
                .fold(&mut refused, |value, key| &mut value[*key]);
            member["expected_sha256"] = digest.clone();
            assert!(
                serde_json::from_value::<RuntimeRequest>(refused).is_err(),
                "{place:?} carries expected_sha256: {wire}"
            );
        }
    }
}

#[test]
fn contained_task_cancellation_status_rejects_ambiguous_terminal_identity() {
    let ids = issuer();
    let event_id = *ids.mint_event_id().expect("event id").transport();
    let same_terminal = TerminalEvent {
        sequence: 1,
        event_id,
    };
    assert!(
        ContainedTaskCancellationStatus::RecoveryRequired {
            deadline_monotonic_ms: Some(0),
        }
        .validate()
        .is_err()
    );
    assert!(
        ContainedTaskCancellationStatus::Terminal {
            deadline_monotonic_ms: Some(1),
            task_result: TaskOutcome::Cancelled,
            reason: Some(ContainedTaskCancellationReason::ClientRequested),
            task_terminal: same_terminal,
            lease_terminal: same_terminal,
            lease_disposition: ContainedTaskLeaseTerminal::Released,
        }
        .validate()
        .is_err()
    );
    let lease_terminal = TerminalEvent {
        sequence: 2,
        event_id: *ids.mint_event_id().expect("lease event id").transport(),
    };
    assert!(
        ContainedTaskCancellationStatus::Terminal {
            deadline_monotonic_ms: Some(1),
            task_result: TaskOutcome::Cancelled,
            reason: None,
            task_terminal: same_terminal,
            lease_terminal,
            lease_disposition: ContainedTaskLeaseTerminal::Released,
        }
        .validate()
        .is_err()
    );
}

#[test]
fn package_debug_contract_is_bounded_and_redacted() {
    let private_path = r"C:\private\resource-package.zip";
    let debug_request = PackageDebugRequest::new(private_path).expect("debug request");
    let debug = format!("{debug_request:?}");
    assert!(!debug.contains(private_path));

    let ids = issuer();
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        RuntimeOperation::DebugPackage {
            request: debug_request,
        },
    )
    .expect("Lab package debug request");
    assert!(request.validate().is_ok());

    assert_eq!(
        PackageDebugRequest::new("")
            .expect_err("empty path")
            .code()
            .as_str(),
        "invalid_debug_package_path"
    );
}

#[test]
fn runtime_debug_events_and_pin_releases_are_strict() {
    let mut invalid_progress =
        serde_json::to_value(RuntimeDebugEvent::progress(RuntimeDebugOperation::LabRun))
            .expect("debug event JSON");
    invalid_progress["operation"] = serde_json::json!("observe");
    let invalid_progress: RuntimeDebugEvent =
        serde_json::from_value(invalid_progress).expect("debug event wire");
    assert_eq!(
        invalid_progress
            .validate()
            .expect_err("only Lab run can report progress")
            .code()
            .as_str(),
        "invalid_runtime_debug_event"
    );

    let mut invalid_effect =
        serde_json::to_value(RuntimeDebugEvent::requested(RuntimeDebugOperation::Observe))
            .expect("debug event JSON");
    invalid_effect["effect_disposition"] = serde_json::json!("performed");
    let invalid_effect: RuntimeDebugEvent =
        serde_json::from_value(invalid_effect).expect("debug event wire");
    assert_eq!(
        invalid_effect
            .validate()
            .expect_err("request cannot claim an effect")
            .code()
            .as_str(),
        "invalid_runtime_debug_event"
    );

    let ids = issuer();
    let target = crate::LabPinReleaseTarget {
        artifact_id: *ids.mint_artifact_id().expect("artifact").transport(),
        pin: TerminalEvent {
            event_id: *ids.mint_event_id().expect("pin").transport(),
            sequence: 1,
        },
    };
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        RuntimeOperation::ReleaseLabPin { target },
    )
    .expect("Lab unpin request");
    let encoded = serde_json::to_value(&request).expect("typed request");
    let decoded: RuntimeRequest = serde_json::from_value(encoded).expect("request round trip");
    decoded.validate().expect("valid typed Lab request");
    assert!(
        RuntimeOperation::ReleaseLabPin {
            target: crate::LabPinReleaseTarget {
                pin: TerminalEvent {
                    sequence: 0,
                    ..target.pin
                },
                ..target
            }
        }
        .validate()
        .is_err()
    );
}

#[test]
fn package_debug_summary_round_trips_as_a_closed_result() {
    let summary = PackageDebugSummary::new(
        "task",
        PackageDebugLayout::Lab,
        3,
        128,
        1,
        true,
        true,
        false,
    )
    .expect("summary");
    let result = RuntimeResult::PackageDebugCompleted {
        summary: summary.clone(),
    };
    let encoded = serde_json::to_string(&result).expect("serialize");
    let decoded: RuntimeResult = serde_json::from_str(&encoded).expect("deserialize");
    assert_eq!(decoded, result);
    assert_eq!(summary.task_id(), "task");
    assert_eq!(summary.entry_count(), 3);
}

#[test]
fn evidence_export_request_is_bounded_redacted_and_closed() {
    let private_path = r"C:\private\runtime-evidence.zip";
    let export = RuntimeEvidenceExportRequest::new(private_path, TaskOutcome::Success)
        .expect("evidence request");
    let debug = format!("{export:?}");
    assert!(!debug.contains(private_path));

    let ids = issuer();
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        RuntimeOperation::ExportEvidence { request: export },
    )
    .expect("Lab evidence export request");
    let encoded = serde_json::to_string(&request).expect("serialize request");
    let decoded = serde_json::from_str::<RuntimeRequest>(&encoded).expect("deserialize request");
    assert_eq!(decoded, request);
    assert_eq!(
        RuntimeEvidenceExportRequest::new("", TaskOutcome::Success)
            .expect_err("empty path")
            .code()
            .as_str(),
        "invalid_evidence_output_path"
    );
}

#[test]
fn every_input_variant_validates_bounds_and_maps_to_a_schema_action() {
    let actions = [
        InputAction::Tap { x: 1, y: 2 },
        InputAction::LongTap {
            x: 1,
            y: 2,
            duration_ms: 3,
        },
        InputAction::Swipe {
            x1: 1,
            y1: 2,
            x2: 3,
            y2: 4,
            duration_ms: 5,
        },
        InputAction::Key {
            key: "4".to_string(),
        },
        InputAction::Text {
            text: "hello".to_string(),
        },
        InputAction::Reset,
    ];
    for action in actions {
        action.validate().expect("valid action");
        assert!(action.event_action().as_str().starts_with("input."));
    }
    assert_eq!(
        InputAction::Tap { x: -1, y: 0 }
            .validate()
            .expect_err("negative coordinate")
            .code()
            .as_str(),
        "invalid_input_coordinate"
    );
    assert_eq!(
        InputAction::LongTap {
            x: 0,
            y: 0,
            duration_ms: 0,
        }
        .validate()
        .expect_err("zero duration")
        .code()
        .as_str(),
        "invalid_input_duration"
    );
    assert_eq!(
        InputAction::Text {
            text: "\0".to_string(),
        }
        .validate()
        .expect_err("nul text")
        .code()
        .as_str(),
        "invalid_input_text"
    );
}

#[test]
fn lease_token_binds_all_fencing_fields_and_rejects_zero_expiry() {
    let token = token();
    let encoded = serde_json::to_string(&token).expect("serialize token");
    let decoded: LeaseToken = serde_json::from_str(&encoded).expect("deserialize token");
    assert_eq!(decoded, token);
    assert!(encoded.contains("epoch_"));
    assert!(encoded.contains("lease_"));

    let mut invalid = serde_json::to_value(token).expect("token value");
    invalid["expires_at_monotonic_ms"] = serde_json::json!(0);
    let invalid: LeaseToken = serde_json::from_value(invalid).expect("wire token");
    assert_eq!(
        invalid.validate().expect_err("zero expiry").code().as_str(),
        "invalid_lease_expiry"
    );
}

#[test]
fn c3b_queue_policy_and_status_are_closed_bounded_and_strict() {
    let policy = LeaseQueuePolicy::new(LeasePriority::High, 1_000).expect("queue policy");
    assert_eq!(policy.priority(), LeasePriority::High);
    assert_eq!(policy.timeout_ms(), 1_000);
    assert_eq!(
        LeaseQueuePolicy::new(LeasePriority::Normal, 0)
            .expect_err("zero timeout")
            .code()
            .as_str(),
        "invalid_lease_queue_timeout"
    );
    assert_eq!(
        LeaseQueuePolicy::new(LeasePriority::Normal, MAX_LEASE_QUEUE_TIMEOUT_MS + 1)
            .expect_err("unbounded timeout")
            .code()
            .as_str(),
        "invalid_lease_queue_timeout"
    );

    let ids = issuer();
    let status = LeaseQueueStatus::new(
        *ids.mint_request_id().expect("request").transport(),
        *ids.mint_instance_id().expect("instance").transport(),
        LeasePriority::High,
        1,
        500,
        true,
    )
    .expect("queue status");
    let encoded = serde_json::to_string(&status).expect("status JSON");
    let decoded: LeaseQueueStatus = serde_json::from_str(&encoded).expect("strict status");
    assert_eq!(decoded, status);
    assert!(decoded.preempt_requested());

    let mut unknown = serde_json::to_value(&status).expect("status value");
    unknown["smuggled"] = serde_json::json!(true);
    assert!(serde_json::from_value::<LeaseQueueStatus>(unknown).is_err());
    assert_eq!(
        LeaseQueueStatus::new(
            status.request_id(),
            status.instance_id(),
            LeasePriority::Normal,
            0,
            500,
            false,
        )
        .expect_err("zero queue position")
        .code()
        .as_str(),
        "invalid_lease_queue_status"
    );
    assert!(serde_json::from_str::<LeasePriority>("\"urgent\"").is_err());
}

#[test]
fn runtime_status_is_sorted_strict_and_state_aware() {
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let first = RuntimeInstanceStatus::new(
        "node.a",
        *ids.mint_instance_id().expect("first instance").transport(),
        true,
        1,
        false,
        true,
        true,
    )
    .expect("first status");
    let second = RuntimeInstanceStatus::new(
        "node.c",
        *ids.mint_instance_id().expect("second instance").transport(),
        false,
        0,
        true,
        false,
        false,
    )
    .expect("second status");
    let status = RuntimeControlPlaneStatus::new(owner_epoch, vec![second, first]).expect("status");

    assert_eq!(status.owner_epoch(), owner_epoch);
    assert_eq!(status.instances()[0].instance_alias(), "node.a");
    assert!(status.instances()[0].lease_active());
    assert_eq!(status.instances()[0].queued_request_count(), 1);
    assert!(status.instances()[0].destructive_step_active());
    assert!(status.instances()[0].preempt_requested());
    assert!(status.instances()[1].takeover_cooldown_active());

    let encoded = serde_json::to_value(&status).expect("status JSON");
    let decoded: RuntimeControlPlaneStatus =
        serde_json::from_value(encoded.clone()).expect("status decode");
    decoded.validate().expect("status validation");
    assert_eq!(serde_json::to_value(&decoded).unwrap(), encoded);
    assert!(
        decoded
            .instances()
            .iter()
            .all(|row| row.capabilities().is_none() && row.backend_provenance().is_none())
    );

    let profile = crate::EmulatorCapabilityProfile::new(
        "neutral.fixture",
        crate::EmulatorVersionEvidence::Unavailable {
            reason: crate::EmulatorVersionUnavailableReason::NotProbed,
        },
        crate::EmulatorCapability::ALL
            .into_iter()
            .map(|capability| {
                crate::EmulatorCapabilityEvidence::new(
                    capability,
                    crate::EmulatorCapabilityAvailability::Unverified,
                    "availability not verified",
                    "fixture specification",
                )
                .unwrap()
                .with_implementation(crate::EmulatorCapabilityImplementation::Supported)
                .unwrap()
            })
            .collect(),
    )
    .unwrap();
    let row = decoded.instances()[0].clone().with_backend_metadata(
        crate::ExecutionBackendProvenance::FixtureSimulation,
        Some(profile.clone()),
    );
    let row_json = serde_json::to_value(&row).unwrap();
    let parsed: RuntimeInstanceStatus = serde_json::from_value(row_json.clone()).unwrap();
    parsed.validate().unwrap();
    assert_eq!(parsed, row);
    for (pointer, invalid) in [
        ("/backend_provenance", serde_json::json!("unknown")),
        ("/capabilities/schema_version", serde_json::json!("unknown")),
        ("/capabilities/provider_id", serde_json::json!("Invalid")),
        ("/capabilities/version/reason", serde_json::json!("unknown")),
        (
            "/capabilities/capabilities/input_tap/capability",
            serde_json::json!("input_swipe"),
        ),
        (
            "/capabilities/capabilities/input_tap/availability",
            serde_json::json!("unknown"),
        ),
        (
            "/capabilities/capabilities/input_tap/implementation",
            serde_json::json!("unknown"),
        ),
        (
            "/capabilities/capabilities/input_tap/implementation",
            serde_json::json!("unsupported"),
        ),
        (
            "/capabilities/capabilities/input_tap/failure_semantics",
            serde_json::json!(""),
        ),
    ] {
        let mut invalid_row = row_json.clone();
        *invalid_row.pointer_mut(pointer).unwrap() = invalid;
        assert!(
            serde_json::from_value::<RuntimeInstanceStatus>(invalid_row).is_err(),
            "{pointer}"
        );
    }
    let mut missing_provenance = row_json.clone();
    missing_provenance
        .as_object_mut()
        .unwrap()
        .remove("backend_provenance");
    assert!(
        serde_json::from_value::<RuntimeInstanceStatus>(missing_provenance)
            .unwrap()
            .validate()
            .is_err()
    );
    let mut missing_capability = row_json.clone();
    missing_capability["capabilities"]["capabilities"]
        .as_object_mut()
        .unwrap()
        .remove("input_tap");
    assert!(serde_json::from_value::<RuntimeInstanceStatus>(missing_capability).is_err());
    let duplicate = format!(
        "\"input_tap\":{},",
        serde_json::to_string(profile.evidence(crate::EmulatorCapability::InputTap)).unwrap()
    );
    let duplicate_json = serde_json::to_string(&row).unwrap().replacen(
        "\"input_tap\":",
        &format!("{duplicate}\"input_tap\":"),
        1,
    );
    assert!(serde_json::from_str::<RuntimeInstanceStatus>(&duplicate_json).is_err());
    let request = request(RuntimeOperation::status());
    RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::Status {
            status: status.clone(),
        },
    )
    .expect("status receipt")
    .validate()
    .expect("status receipt validation");

    let mut unknown = encoded;
    unknown["unexpected"] = serde_json::json!(true);
    assert!(serde_json::from_value::<RuntimeControlPlaneStatus>(unknown).is_err());
    assert_eq!(
        RuntimeInstanceStatus::new(
            "node.a",
            status.instances()[0].instance_id(),
            false,
            0,
            false,
            true,
            false,
        )
        .expect_err("destructive state without lease")
        .code()
        .as_str(),
        "invalid_runtime_instance_status"
    );
}

#[test]
fn runtime_monitor_operations_and_receipts_are_strict() {
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let policy = RuntimeMonitorPolicy::new(1_000, "home", true).expect("policy");
    let configure = request(RuntimeOperation::ConfigureMonitor {
        instance_alias: "node.a".to_string(),
        policy: policy.clone(),
    });
    configure.validate().expect("configure request");
    request(RuntimeOperation::ClearMonitor {
        instance_alias: "node.a".to_string(),
    })
    .validate()
    .expect("clear request");

    let configured = RuntimeMonitorInstanceStatus::configured(
        "node.a",
        policy,
        RuntimeMonitorState::scheduled(10).expect("state"),
    )
    .expect("configured status");
    RuntimeReceipt::success(
        &configure,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::MonitorConfigured {
            status: configured.clone(),
        },
    )
    .expect("configured receipt")
    .validate()
    .expect("configured receipt validation");

    let status_request = request(RuntimeOperation::MonitorStatus);
    let registry =
        RuntimeMonitorRegistryStatus::new(owner_epoch, vec![configured]).expect("monitor registry");
    RuntimeReceipt::success(
        &status_request,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::MonitorStatus { status: registry },
    )
    .expect("monitor status receipt")
    .validate()
    .expect("monitor status receipt validation");

    let mut encoded = serde_json::to_value(configure.operation()).expect("operation JSON");
    encoded["policy"]["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<RuntimeOperation>(encoded).is_err());
}

#[test]
fn receipt_requires_exactly_one_typed_outcome() {
    let request = request(RuntimeOperation::Health);
    let epoch = *issuer().mint_owner_epoch().expect("epoch").transport();
    let receipt = RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::Health { owner_epoch: epoch },
    )
    .expect("success receipt");
    let encoded = serde_json::to_string(&receipt).expect("serialize receipt");
    let decoded: RuntimeReceipt = serde_json::from_str(&encoded).expect("deserialize receipt");
    decoded.validate().expect("validate receipt");

    let mut invalid = serde_json::to_value(receipt).expect("receipt value");
    invalid["state"] = serde_json::json!("failed");
    let invalid: RuntimeReceipt = serde_json::from_value(invalid).expect("wire receipt");
    assert_eq!(
        invalid
            .validate()
            .expect_err("outcome mismatch")
            .code()
            .as_str(),
        "invalid_receipt_outcome"
    );
}

#[test]
fn queued_receipt_is_successful_but_distinct_from_granted_authority() {
    let request = request(RuntimeOperation::Health);
    let ids = issuer();
    let status = LeaseQueueStatus::new(
        request.request_id(),
        *ids.mint_instance_id().expect("instance").transport(),
        LeasePriority::Normal,
        1,
        100,
        false,
    )
    .expect("queue status");
    let receipt = RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Queued,
        None,
        RuntimeResult::LeaseQueued {
            status: status.clone(),
        },
    )
    .expect("queued receipt");
    assert_eq!(receipt.state(), RuntimeReceiptState::Queued);
    assert!(matches!(
        receipt.result(),
        Some(RuntimeResult::LeaseQueued { status: actual }) if actual == &status
    ));

    let mut invalid = serde_json::to_value(&receipt).expect("receipt value");
    invalid["result"]["status"]["position"] = serde_json::json!(0);
    let invalid: RuntimeReceipt = serde_json::from_value(invalid).expect("wire receipt");
    assert_eq!(
        invalid
            .validate()
            .expect_err("invalid queue status")
            .code()
            .as_str(),
        "invalid_lease_queue_status"
    );
}

#[test]
fn c3b_queue_operations_and_cancelled_receipt_are_strict_typed_contracts() {
    let ids = issuer();
    let queued_request_id = *ids.mint_request_id().expect("queued request").transport();
    let operations = [
        RuntimeOperation::queue_lease(
            "node.a",
            ids.mint_holder_id().expect("holder"),
            LeaseQueuePolicy::new(LeasePriority::High, 1_000).expect("policy"),
        ),
        RuntimeOperation::PollQueuedLease { queued_request_id },
        RuntimeOperation::CancelQueuedLease { queued_request_id },
    ];
    for operation in operations {
        operation.validate().expect("operation");
        let encoded = serde_json::to_string(&operation).expect("operation JSON");
        let decoded: RuntimeOperation = serde_json::from_str(&encoded).expect("operation decode");
        assert_eq!(decoded, operation);
    }

    let request = request(RuntimeOperation::CancelQueuedLease { queued_request_id });
    let instance_id = *ids.mint_instance_id().expect("instance").transport();
    let receipt = RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Cancelled,
        None,
        RuntimeResult::LeaseQueueCancelled {
            request_id: queued_request_id,
            instance_id,
        },
    )
    .expect("cancelled receipt");
    assert_eq!(receipt.state(), RuntimeReceiptState::Cancelled);
    receipt.validate().expect("cancelled receipt validation");
}

#[test]
fn runtime_info_accepts_only_live_loopback_shape() {
    let epoch = *issuer().mint_owner_epoch().expect("epoch").transport();
    let info = RuntimeInfo::new(1, "127.0.0.1", 48761, epoch, 1).expect("runtime info");
    assert!(info.socket_addr().expect("socket").ip().is_loopback());
    assert_eq!(info.started_at_unix_ms(), 1);
    assert_eq!(
        RuntimeInfo::new(1, "0.0.0.0", 48761, epoch, 1)
            .expect_err("non-loopback host")
            .code()
            .as_str(),
        "invalid_runtime_info"
    );
}

#[test]
fn readonly_capability_is_issuer_owned_and_binds_observation_context() {
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("epoch").transport();
    let instance_id = *ids.mint_instance_id().expect("instance").transport();
    let issued = ids
        .issue_readonly_capture_capability(owner_epoch, instance_id)
        .expect("read-only capability");
    let capability = issued.transport();
    let value = serde_json::to_value(capability).expect("capability json");

    assert_eq!(value.as_object().expect("object").len(), 4);
    assert_eq!(capability.instance_id(), instance_id);
    assert_eq!(
        value["owner_epoch"],
        serde_json::to_value(owner_epoch).expect("owner epoch JSON")
    );
    assert!(
        value["frame_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("frame_"))
    );
    assert!(
        value["recognition_id"]
            .as_str()
            .is_some_and(|id| id.starts_with("recognition_"))
    );

    let request = request(RuntimeOperation::ObserveReadonly {
        instance_alias: "node.a".to_string(),
    });
    let links = issued.event_links(&request.validate().expect("validated request"));
    assert_eq!(links.instance_id(), Some(&instance_id));
    assert_eq!(
        links
            .frame_id()
            .map(|value| serde_json::to_value(value).expect("frame JSON")),
        Some(value["frame_id"].clone())
    );
    assert_eq!(links.recognition_id(), Some(&capability.recognition_id()));
}

#[test]
fn readonly_observation_is_closed_typed_and_nonzero() {
    let artifact = observation_artifact();
    let observation = ReadonlyObservation::new(
        1280,
        720,
        RecognitionVerdict::FrameDecoded,
        RuntimeCaptureBackend::NemuIpc,
        artifact.clone(),
    )
    .expect("observation");
    assert_eq!(observation.width(), 1280);
    assert_eq!(observation.height(), 720);
    assert_eq!(observation.verdict(), RecognitionVerdict::FrameDecoded);
    assert_eq!(
        observation.capture_backend(),
        RuntimeCaptureBackend::NemuIpc
    );
    assert_eq!(observation.artifact(), &artifact);
    assert!(!format!("{observation:?}").contains(artifact.object_key.as_deref().unwrap()));

    assert_eq!(
        ReadonlyObservation::new(
            0,
            720,
            RecognitionVerdict::FrameDecoded,
            RuntimeCaptureBackend::NemuIpc,
            artifact.clone(),
        )
        .expect_err("zero width")
        .code()
        .as_str(),
        "invalid_observation_dimensions"
    );

    let mut missing_object = artifact.clone();
    missing_object.object_key = None;
    assert_eq!(
        ReadonlyObservation::new(
            1280,
            720,
            RecognitionVerdict::FrameDecoded,
            RuntimeCaptureBackend::NemuIpc,
            missing_object,
        )
        .expect_err("missing artifact object key")
        .code()
        .as_str(),
        "invalid_observation_artifact"
    );

    let mut value = serde_json::to_value(&observation).expect("observation json");
    value["smuggled"] = serde_json::json!(true);
    assert!(serde_json::from_value::<ReadonlyObservation>(value).is_err());
    assert!(serde_json::from_str::<RecognitionVerdict>("\"runtime-value\"").is_err());

    let captured = ReadonlyFrame::new(1280, 720).expect("captured frame");
    assert_eq!(captured.width(), 1280);
    assert_eq!(captured.height(), 720);
    assert_eq!(
        ReadonlyFrame::new(1280, 0)
            .expect_err("zero frame height")
            .code()
            .as_str(),
        "invalid_frame_dimensions"
    );

    ReadonlyObservationOutcome::Failed {
        stage: ReadonlyObservationStage::Capture,
        captured_frame: None,
    }
    .validate()
    .expect("capture failure has no frame");
    ReadonlyObservationOutcome::Failed {
        stage: ReadonlyObservationStage::Recognition,
        captured_frame: Some(captured),
    }
    .validate()
    .expect("recognition failure preserves captured frame");
    assert_eq!(
        ReadonlyObservationOutcome::Failed {
            stage: ReadonlyObservationStage::Capture,
            captured_frame: Some(captured),
        }
        .validate()
        .expect_err("capture failure cannot claim a frame")
        .code()
        .as_str(),
        "invalid_observation_failure_context"
    );
    assert_eq!(
        ReadonlyObservationOutcome::Failed {
            stage: ReadonlyObservationStage::Recognition,
            captured_frame: None,
        }
        .validate()
        .expect_err("recognition failure requires captured frame")
        .code()
        .as_str(),
        "invalid_observation_failure_context"
    );
}

fn observation_artifact() -> ProjectedArtifactReference {
    let identifiers = IdentifierIssuer::new().expect("identifiers");
    let frame = identifiers.mint_frame_id().expect("frame");
    ArtifactStoreIssuer::new()
        .expect("artifact issuer")
        .issue(
            ArtifactKind::CaptureFrame,
            ArtifactLinksDraft::default().with_frame_id(frame),
            b"observation-png",
            1_752_147_200_000,
            ArtifactIssuePolicy::new(
                ArtifactProducer::CaptureStore,
                RetentionClass::DebugFull,
                ArtifactRedactionState::NotRequired,
            ),
        )
        .expect("artifact")
        .reference()
        .project(true)
}

fn readonly_observation() -> ReadonlyObservation {
    ReadonlyObservation::new(
        1280,
        720,
        RecognitionVerdict::FrameDecoded,
        RuntimeCaptureBackend::NemuIpc,
        observation_artifact(),
    )
    .expect("observation")
}

#[test]
fn capture_sequence_contract_is_bounded_exact_and_strict() {
    let spec = CaptureSequenceSpec::new(60, 1_000).expect("maximum bounded sequence");
    assert_eq!(spec.frame_count(), 60);
    assert_eq!(spec.interval_ms(), 1_000);
    assert_eq!(spec.planned_wait_ms().expect("planned wait"), 59_000);

    for (frame_count, interval_ms) in [(0, 0), (61, 0), (2, 5_001), (60, 5_000)] {
        assert!(
            CaptureSequenceSpec::new(frame_count, interval_ms).is_err(),
            "invalid sequence bounds must fail: {frame_count} frames at {interval_ms} ms"
        );
    }

    let pair_spec = CaptureSequenceSpec::new(2, 25).expect("pair spec");
    let first = readonly_observation();
    let second = readonly_observation();
    let sequence =
        CaptureSequence::new(pair_spec, vec![first.clone(), second]).expect("capture sequence");
    assert_eq!(sequence.spec(), pair_spec);
    assert_eq!(sequence.observations().len(), 2);
    assert_ne!(
        sequence.observations()[0].artifact().artifact_id,
        sequence.observations()[1].artifact().artifact_id
    );

    assert_eq!(
        CaptureSequence::new(pair_spec, vec![first.clone()])
            .expect_err("exact observation count")
            .code()
            .as_str(),
        "invalid_capture_sequence_observation_count"
    );
    assert_eq!(
        CaptureSequence::new(pair_spec, vec![first.clone(), first])
            .expect_err("duplicate artifact identity")
            .code()
            .as_str(),
        "duplicate_capture_sequence_artifact_identity"
    );

    let operation = RuntimeOperation::CaptureSequence {
        instance_alias: "node.a".to_string(),
        spec: pair_spec,
    };
    request(operation.clone())
        .validate()
        .expect("capture sequence request");
    let encoded = serde_json::to_value(operation).expect("capture sequence operation JSON");
    assert_eq!(encoded["operation"], "capture_sequence");
    assert!(encoded.get("token").is_none());
    assert!(encoded.get("action").is_none());
    let mut unknown = encoded;
    unknown["spec"]["unexpected"] = serde_json::json!(true);
    assert!(serde_json::from_value::<RuntimeOperation>(unknown).is_err());

    RuntimeReceipt::success(
        &request(RuntimeOperation::CaptureSequence {
            instance_alias: "node.a".to_string(),
            spec: pair_spec,
        }),
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::CaptureSequenceCompleted { sequence },
    )
    .expect("capture sequence receipt")
    .validate()
    .expect("capture sequence receipt validation");
}

#[test]
fn c4_operations_round_trip_without_generic_payloads() {
    let ids = issuer();
    let operations = [
        RuntimeOperation::ObserveReadonly {
            instance_alias: "node.a".to_string(),
        },
        RuntimeOperation::SafeReset {
            instance_alias: "node.a".to_string(),
            holder_id: *ids.mint_holder_id().expect("holder").transport(),
        },
    ];

    for operation in operations {
        let request = request(operation);
        let encoded = serde_json::to_string(&request).expect("request JSON");
        let decoded = serde_json::from_str::<RuntimeRequest>(&encoded).expect("request round trip");
        decoded.validate().expect("valid C4 request");
        assert!(!encoded.contains("serde_json::Value"));
        assert!(!encoded.contains("capability"));
    }

    assert!(
        serde_json::from_str::<RuntimeOperation>(
            r#"{"operation":"begin_readonly_observation","instance_alias":"node.a"}"#,
        )
        .is_err()
    );
}

// Workflow #434 LAB-6S4a (0.12.63): the approval request is gone; the client action stays.
#[test]
fn client_action_operations_are_closed_typed_contracts() {
    let client_action = ClientActionRecord::new(
        "overview",
        "refresh",
        ClientActionKind::Button,
        Some("node.alpha".to_owned()),
        None,
    )
    .expect("client action");
    let request = request(RuntimeOperation::RecordClientAction {
        action: client_action,
    });
    let encoded = serde_json::to_value(&request).expect("request JSON");
    let decoded = serde_json::from_value::<RuntimeRequest>(encoded.clone())
        .expect("typed interaction request");
    decoded.validate().expect("valid interaction request");
    let mut smuggled = encoded;
    smuggled["operation"]["raw_text"] = serde_json::json!("secret");
    assert!(serde_json::from_value::<RuntimeRequest>(smuggled).is_err());
}

// Workflow #434 LAB-6S4a (0.12.63): the request that declared the card is gone; the card stays
// the shape of the `governance.identity_declared` records a ledger holds, and its own check is
// what reading such a record runs.
#[test]
fn governance_identity_cards_require_a_valid_card() {
    let card = GovernanceIdentityCard {
        client: "ui.console-1_a".to_owned(),
        client_version: Some("1.2.3".to_owned()),
        instance: None,
    };
    card.validate().expect("valid governance identity card");

    for (invalid, code) in [
        (
            GovernanceIdentityCard {
                client: "ui console".to_owned(),
                ..card.clone()
            },
            "invalid_governance_client",
        ),
        (
            GovernanceIdentityCard {
                client_version: Some("v".repeat(MAX_GOVERNANCE_CLIENT_VERSION_BYTES + 1)),
                ..card.clone()
            },
            "invalid_governance_client_version",
        ),
        (
            GovernanceIdentityCard {
                instance: Some(String::new()),
                ..card.clone()
            },
            "invalid_governance_instance",
        ),
    ] {
        assert_eq!(
            invalid
                .validate()
                .expect_err("invalid governance identity card")
                .code()
                .as_str(),
            code
        );
    }
}

#[test]
fn publish_fact_and_policy_input_identity_requests_are_typed_and_strict() {
    let record = crate::FactRecord {
        scope: crate::FactScope::Server {
            server_id: "fixture-server-a".to_owned(),
        },
        key: "env.ui_theme".to_owned(),
        content: crate::FactContent::Inline {
            value: crate::FactValue::String("Neutral".to_owned()),
        },
        observed_at_unix_ms: 1,
        expires_at_unix_ms: None,
        ttl_policy: None,
        confidence_milli: 1_000,
        source_detector: "detector.fixture".to_owned(),
        source_snapshot_id: "snapshot:publish-fact".to_owned(),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: "a".repeat(64),
        invalidate_on: Vec::new(),
    };
    let operation = RuntimeOperation::PublishFact {
        record: record.clone(),
    };
    assert_eq!(
        format!("{operation:?}"),
        "RuntimeOperation::PublishFact(<typed-fact>)"
    );
    assert!(!format!("{operation:?}").contains(&record.source_snapshot_id));

    let mut observation = crate::FactObservation {
        records: vec![record.clone(), record.clone()],
    };
    assert!(observation.validate().is_err());
    observation.records[1].key = "resource.current".to_owned();
    observation.validate().expect("complete observation");
    observation.records[1].observed_at_unix_ms += 1;
    assert!(observation.validate().is_err());
    observation.records.clear();
    assert!(observation.validate().is_err());

    let ids = issuer();
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Agent,
        EventSource::Adapter,
        1,
        operation,
    )
    .expect("agent fact publication request");
    let encoded = serde_json::to_value(&request).expect("fact publication request JSON");
    // Workflow #378 A4: requests are v4 (runtime-client revision 2); every older version fails.
    assert_eq!(
        encoded["schema_version"],
        "actingcommand.runtime.request.v4"
    );
    assert_eq!(encoded["operation"]["operation"], "publish_fact");
    assert_eq!(encoded["operation"]["record"]["key"], "env.ui_theme");

    for version in [
        "actingcommand.runtime.request.v1",
        "actingcommand.runtime.request.v2",
        "actingcommand.runtime.request.v3",
    ] {
        let mut older = encoded.clone();
        older["schema_version"] = serde_json::json!(version);
        let older: RuntimeRequest =
            serde_json::from_value(older).expect("older request wire shape");
        assert_eq!(
            older
                .validate()
                .expect_err("older schema must fail loud")
                .code()
                .as_str(),
            "unsupported_request_schema"
        );
    }

    let identity_operation = RuntimeOperation::ProjectPolicyInputIdentity {
        as_of_ledger_position: 17,
    };
    assert_eq!(
        format!("{identity_operation:?}"),
        "RuntimeOperation::ProjectPolicyInputIdentity(<ledger-position>)"
    );
    let identity_request = RuntimeRequest::new(
        ids.mint_request_id().expect("identity request"),
        ids.mint_correlation_id().expect("identity correlation"),
        None,
        EventActor::Agent,
        EventSource::Adapter,
        1,
        identity_operation,
    )
    .expect("agent policy input identity request");
    let identity_json =
        serde_json::to_value(&identity_request).expect("policy input identity request JSON");
    assert_eq!(
        identity_json["schema_version"],
        RUNTIME_REQUEST_SCHEMA_VERSION
    );
    assert_eq!(
        identity_json["operation"]["operation"],
        "project_policy_input_identity"
    );
    assert_eq!(identity_json["operation"]["as_of_ledger_position"], 17);
    assert_eq!(
        RuntimeOperation::ProjectPolicyInputIdentity {
            as_of_ledger_position: 0,
        }
        .validate()
        .expect_err("zero policy input position must fail loud")
        .code()
        .as_str(),
        "invalid_policy_input_position"
    );

    let mut invalid_record = record;
    invalid_record.key = "unsupported".to_owned();
    assert_eq!(
        RuntimeOperation::PublishFact {
            record: invalid_record
        }
        .validate()
        .expect_err("FactRecord validation must be delegated")
        .code()
        .as_str(),
        "invalid_fact_key"
    );

    let event_id = *issuer().mint_event_id().expect("event id").transport();
    let result = RuntimeResult::FactPublished { event_id };
    let result_json = serde_json::to_value(&result).expect("fact publication result JSON");
    assert_eq!(result_json["kind"], "fact_published");
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(result_json).expect("fact publication result"),
        result
    );

    let identity =
        RuntimePolicyInputIdentity::new(17, format!("snapshot:policy-fact:{}", "a".repeat(64)))
            .expect("policy input identity");
    let result = RuntimeResult::PolicyInputIdentityProjected {
        identity: identity.clone(),
    };
    let result_json = serde_json::to_value(&result).expect("policy input identity result JSON");
    assert_eq!(result_json["kind"], "policy_input_identity_projected");
    assert_eq!(result_json["identity"]["ledger_position"], 17);
    assert_eq!(
        result_json["identity"]["fact_snapshot_id"],
        identity.fact_snapshot_id()
    );
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(result_json).expect("policy input identity result"),
        result
    );
}

#[test]
fn planning_document_is_bounded_content_addressed_and_typed() {
    let document = RuntimePlanningDocument::encode(
        RuntimePlanningDocumentKind::EvaluationTime,
        &serde_json::json!({"unix_ms": 10, "monotonic_ms": 20}),
    )
    .expect("planning document");
    let decoded: serde_json::Value = document
        .decode(RuntimePlanningDocumentKind::EvaluationTime)
        .expect("typed decode");
    assert_eq!(decoded["unix_ms"], 10);

    let encoded = serde_json::to_value(&document).expect("document JSON");
    let mut tampered = encoded.clone();
    tampered["document"]["unix_ms"] = serde_json::json!(11);
    let tampered: RuntimePlanningDocument = serde_json::from_value(tampered).expect("wire shape");
    assert_eq!(
        tampered
            .validate()
            .expect_err("hash mismatch")
            .code()
            .as_str(),
        "planning_document_hash_mismatch"
    );

    let wrong_kind: RuntimePlanningDocument =
        serde_json::from_value(encoded).expect("planning document");
    assert_eq!(
        wrong_kind
            .decode::<serde_json::Value>(RuntimePlanningDocumentKind::EvaluationFacts)
            .expect_err("kind mismatch")
            .code()
            .as_str(),
        "planning_document_kind_mismatch"
    );

    assert_eq!(
        RuntimePlanningDocument::encode(
            RuntimePlanningDocumentKind::EvaluationFacts,
            &vec![1_u8, 2, 3],
        )
        .expect_err("array documents are not allowed")
        .code()
        .as_str(),
        "planning_document_not_object"
    );
    assert_eq!(
        RuntimePlanningDocument::encode(
            RuntimePlanningDocumentKind::EvaluationFacts,
            &serde_json::json!({"padding": "x".repeat(MAX_RUNTIME_PLANNING_DOCUMENT_BYTES)}),
        )
        .expect_err("oversized document")
        .code()
        .as_str(),
        "planning_document_size_invalid"
    );
}

#[test]
fn planning_operations_are_strict() {
    let report = RuntimePlanningDocument::encode(
        RuntimePlanningDocumentKind::StrategicReport,
        &serde_json::json!({"report_id": "report:a"}),
    )
    .expect("report document");
    let evidence = observation_artifact();
    let request = RuntimeStrategicReportRequest::new(report, vec![evidence])
        .expect("strategic report request");
    let operation = RuntimeOperation::PrepareStrategicReport {
        request: Box::new(request),
    };
    let ids = issuer();
    RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Agent,
        EventSource::Adapter,
        1,
        operation,
    )
    .expect("agent planning request");

    let trend = RuntimePlanningDocument::encode(
        RuntimePlanningDocumentKind::MaintenanceTrendPolicy,
        &serde_json::json!({"minimum_duration_samples": 4}),
    )
    .expect("trend policy");
    let query = RuntimeMaintenanceQuery::new(
        "node.a",
        "task.a",
        crate::FactScope::Instance {
            instance_id: "node.a".to_owned(),
        },
        "resource.primary",
        9,
        10,
        trend,
    )
    .expect("maintenance query");
    query.validate().expect("valid maintenance query");
}

#[test]
fn query_result_remains_typed_without_generic_value_payload() {
    let result = RuntimeResult::EventPage {
        page: RuntimeEventQueryPage::new(
            Vec::new(),
            0,
            DEFAULT_RUNTIME_EVENT_QUERY_EVENTS,
            false,
            None,
        )
        .expect("event page"),
    };
    let value = serde_json::to_value(result).expect("result json");
    assert_eq!(value["kind"], "event_page");
}

#[test]
fn runtime_event_query_pages_are_bounded_and_cursor_bound_to_the_query() {
    assert_eq!(
        RuntimeEventQueryPageRequest::default().limit(),
        DEFAULT_RUNTIME_EVENT_QUERY_EVENTS
    );
    assert!(RuntimeEventQueryPageRequest::new(0, None).is_err());
    assert!(RuntimeEventQueryPageRequest::new(MAX_RUNTIME_EVENT_QUERY_EVENTS + 1, None).is_err());

    let query = EventQuery {
        event_type: Some(EventType::PolicyPlanningSignalObserved),
        ..EventQuery::default()
    };
    let cursor = RuntimeEventQueryCursor::new(50, 17, &query, ProjectionProfile::Forensic)
        .expect("event cursor");
    let old_wire = serde_json::to_value(&query).unwrap();
    assert!(old_wire.get("origin_module").is_none());
    assert!(old_wire.get("diagnostic_code").is_none());
    assert_eq!(
        serde_json::from_value::<EventQuery>(old_wire).unwrap(),
        query
    );
    for added in [
        EventQuery {
            origin_module: Some(OriginModule::Runtime),
            ..query.clone()
        },
        EventQuery {
            diagnostic_code: Some(crate::DiagnosticCode::RuntimeDiagnostic),
            ..query.clone()
        },
        EventQuery {
            view: Some(crate::LedgerView::Errors),
            ..query.clone()
        },
        EventQuery {
            maximum_severity: Some(crate::EventSeverity::Error),
            ..query.clone()
        },
        EventQuery {
            from_timestamp_unix_ms: Some(10),
            ..query.clone()
        },
        EventQuery {
            to_timestamp_unix_ms: Some(20),
            ..query.clone()
        },
    ] {
        assert!(!cursor.matches(&added, ProjectionProfile::Forensic).unwrap());
        assert_eq!(
            serde_json::from_value::<EventQuery>(serde_json::to_value(&added).unwrap()).unwrap(),
            added
        );
    }
    assert!(
        cursor
            .matches(&query, ProjectionProfile::Forensic)
            .expect("matching cursor")
    );
    assert!(
        !cursor
            .matches(&EventQuery::default(), ProjectionProfile::Forensic)
            .expect("different query")
    );
    assert!(
        !cursor
            .matches(&query, ProjectionProfile::Ui)
            .expect("different projection")
    );
    assert!(RuntimeEventQueryCursor::new(0, 0, &query, ProjectionProfile::Forensic).is_err());
    assert!(RuntimeEventQueryCursor::new(10, 11, &query, ProjectionProfile::Forensic).is_err());
    assert!(
        RuntimeEventQueryPageRequest::new(8, Some(cursor.clone()))
            .unwrap()
            .at_snapshot(49)
            .is_err()
    );
    assert_eq!(
        RuntimeEventQueryPageRequest::new(8, Some(cursor.clone()))
            .unwrap()
            .at_snapshot(50)
            .unwrap()
            .snapshot_position(),
        Some(50)
    );
    assert!(RuntimeEventQueryPage::new(Vec::new(), 50, 8, true, Some(cursor)).is_err());
    assert!(
        EventQuery {
            from_timestamp_unix_ms: Some(20),
            to_timestamp_unix_ms: Some(10),
            ..query.clone()
        }
        .validate()
        .is_err()
    );
    assert!(
        EventQuery {
            minimum_severity: Some(crate::EventSeverity::Error),
            maximum_severity: Some(crate::EventSeverity::Warning),
            ..query.clone()
        }
        .validate()
        .is_err()
    );
    assert!(
        EventQuery {
            from_timestamp_unix_ms: Some(10),
            to_timestamp_unix_ms: Some(10),
            ..query
        }
        .validate()
        .is_ok()
    );
}

#[test]
fn runtime_subscription_contract_is_bounded_and_strict() {
    let request = RuntimeSubscriptionRequest::new(
        EventQuery::default(),
        ProjectionProfile::Lab,
        SubscriptionCursor { after_sequence: 7 },
        1_000,
        64,
    )
    .expect("subscription request");
    let operation = RuntimeOperation::SubscribeEvents {
        request: request.clone(),
    };
    let encoded = serde_json::to_string(&operation).expect("subscription request JSON");
    let decoded: RuntimeOperation = serde_json::from_str(&encoded).expect("subscription request");
    decoded.validate().expect("valid subscription request");
    assert_eq!(request.cursor().after_sequence, 7);
    assert_eq!(request.wait_ms(), 1_000);
    assert_eq!(request.max_events(), 64);

    assert!(
        RuntimeSubscriptionRequest::new(
            EventQuery::default(),
            ProjectionProfile::Lab,
            SubscriptionCursor::default(),
            MAX_RUNTIME_SUBSCRIPTION_WAIT_MS + 1,
            1,
        )
        .is_err()
    );
    assert!(
        RuntimeSubscriptionRequest::new(
            EventQuery::default(),
            ProjectionProfile::Lab,
            SubscriptionCursor::default(),
            0,
            0,
        )
        .is_err()
    );
}

#[test]
fn runtime_subscription_timeout_batch_round_trips_without_fake_progress() {
    let batch = RuntimeEventBatch::new(Vec::new(), SubscriptionCursor { after_sequence: 9 }, true)
        .expect("timeout batch");
    let result = RuntimeResult::EventBatch {
        batch: batch.clone(),
    };
    let encoded = serde_json::to_string(&result).expect("event batch JSON");
    let decoded: RuntimeResult = serde_json::from_str(&encoded).expect("event batch");
    assert_eq!(decoded, result);
    assert!(batch.events().is_empty());
    assert!(batch.timed_out());
    assert!(RuntimeEventBatch::new(Vec::new(), SubscriptionCursor::default(), false).is_err());
}

#[test]
fn resource_authoring_event_is_strict() {
    let event = ResourceAuthoringEvent::new(
        ResourceAuthoringPhase::PromoteIntent,
        "draft-a",
        "resource-root",
        "b".repeat(64),
        vec!["operations/task-a/task.json".to_string()],
        None,
    )
    .expect("authoring event");
    let operation = RuntimeOperation::RecordAuthoringEvent {
        event: event.clone(),
    };
    let ids = issuer();
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        operation.clone(),
    )
    .expect("Lab authoring request");
    let encoded = serde_json::to_string(&request).expect("authoring request JSON");
    let decoded: RuntimeRequest = serde_json::from_str(&encoded).expect("authoring request wire");
    decoded.validate().expect("valid authoring request");
    assert_eq!(event.phase(), ResourceAuthoringPhase::PromoteIntent);
    assert_eq!(event.changed_paths(), ["operations/task-a/task.json"]);
    assert!(!format!("{operation:?}").contains("operations/task-a"));
}

#[test]
fn resource_authoring_event_revalidates_deserialized_fields_and_receipt_phase() {
    let valid = ResourceAuthoringEvent::new(
        ResourceAuthoringPhase::Promoted,
        "draft-a",
        "resource-root",
        "b".repeat(64),
        vec!["operations/task-a/task.json".to_string()],
        None,
    )
    .expect("authoring event");
    let mut forged = serde_json::to_value(&valid).expect("authoring event JSON");
    forged["changed_paths"] = serde_json::json!(["../outside.json"]);
    let forged: ResourceAuthoringEvent =
        serde_json::from_value(forged).expect("transport shape remains valid");
    assert_eq!(
        forged
            .validate()
            .expect_err("path escape must fail")
            .code()
            .as_str(),
        "invalid_resource_authoring_event"
    );

    let ids = issuer();
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Lab,
        EventSource::Lab,
        1,
        RuntimeOperation::RecordAuthoringEvent { event: valid },
    )
    .expect("authoring request");
    let receipt = RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::AuthoringEventRecorded {
            phase: ResourceAuthoringPhase::Promoted,
        },
    )
    .expect("authoring receipt");
    let value = serde_json::to_value(receipt).expect("authoring receipt JSON");
    assert_eq!(value["result"]["kind"], "authoring_event_recorded");
    assert_eq!(value["result"]["phase"], "promoted");
}

#[test]
fn c3a_runtime_and_lease_renewal_events_are_typed() {
    let ids = issuer();
    let cases: [(EventPayloadDraft, EventType); 4] = [
        (
            RuntimePayloadDraft::started(crate::EventAction::RuntimeStart, AuditInput::new())
                .into(),
            EventType::RuntimeStarted,
        ),
        (
            RuntimePayloadDraft::takeover(crate::EventAction::RuntimeTakeover, AuditInput::new())
                .into(),
            EventType::RuntimeTakeover,
        ),
        (
            RuntimePayloadDraft::failed(
                crate::DiagnosticCode::RuntimeProtocolInvalid,
                EffectDisposition::Indeterminate,
                crate::outcome::Outcome::new(RuntimeErrorCode::ProtocolInvalid),
                crate::DiagnosticDetailDraft::new(
                    "runtime_connection",
                    crate::codes::ContractLocation::ControlInstance,
                    "local_ipc",
                    "runtime_local_ipc",
                ),
                AuditInput::new(),
            )
            .into(),
            EventType::RuntimeFailed,
        ),
        (
            LeasePayloadDraft::renewed(
                crate::EventAction::LeaseRenew,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
            EventType::LeaseRenewed,
        ),
    ];
    for (payload, expected) in cases {
        let draft = EventDraft::new(
            ids.mint_event_id().expect("event id"),
            1,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            payload,
        )
        .sanitize(&RejectSecrets)
        .expect("sanitize typed event");
        assert_eq!(draft.event_type(), expected);
        serde_json::to_string(&draft).expect("serialize typed event");
        if expected == EventType::RuntimeFailed {
            assert_eq!(draft.payload().sensitivity(), crate::Sensitivity::Internal);
            let crate::EventPayload::Runtime(crate::RuntimePayload::Failed(outcome)) =
                draft.payload()
            else {
                panic!("typed runtime failure")
            };
            assert_eq!(outcome.action(), crate::EventAction::RuntimeAction);
            assert_eq!(
                outcome.diagnostic_code(),
                crate::DiagnosticCode::RuntimeProtocolInvalid
            );
            assert_eq!(
                outcome.effect_disposition(),
                EffectDisposition::Indeterminate
            );
            let detail = outcome.detail().expect("runtime failure detail");
            assert_eq!(detail.category(), "runtime_connection");
            assert_eq!(detail.stage(), "control_instance");
            assert_eq!(detail.backend(), "local_ipc");
            assert_eq!(detail.operation(), "runtime_local_ipc");
            assert_eq!(
                outcome.outcome().code(),
                &RuntimeErrorCode::ProtocolInvalid.code()
            );
            let stored = serde_json::to_value(draft.payload()).expect("runtime failure JSON");
            let restored: crate::EventPayload =
                serde_json::from_value(stored).expect("runtime failure round trip");
            assert_eq!(&restored, draft.payload());
            let public = serde_json::to_string(&draft.payload().public_projection())
                .expect("runtime failure public projection");
            assert!(public.contains("runtime.failed"));
            assert!(!public.contains("runtime_connection"));
            assert!(public.contains("protocol_invalid"));
        }
    }

    let owner_epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let forward_entered = ids.mint_event_id().expect("forward entered event");
    let strategic_entered = ids.mint_event_id().expect("strategic entered event");
    let causation = ids.mint_causation_id().expect("causation");
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request id"),
        ids.mint_correlation_id().expect("correlation id"),
        Some(causation),
        EventActor::Cli,
        EventSource::Cli,
        1,
        RuntimeOperation::Health,
    )
    .expect("runtime request");
    let validated = request.validate().expect("validated request");
    for phase in [
        crate::RuntimeLifecyclePhase::PolicyForwardEntered,
        crate::RuntimeLifecyclePhase::PolicyForwardReturned {
            entered_event_id: *forward_entered.transport(),
        },
        crate::RuntimeLifecyclePhase::StrategicReportEntered,
        crate::RuntimeLifecyclePhase::StrategicReportReturned {
            entered_event_id: *strategic_entered.transport(),
        },
        crate::RuntimeLifecyclePhase::ShutdownRequested,
        crate::RuntimeLifecyclePhase::ShutdownRequest {
            target: RuntimeShutdownTarget {
                owner_epoch,
                pid: 42,
                started_at_unix_ms: 1,
            },
            decision: RuntimeShutdownDecision::Accepted,
        },
    ] {
        let event_id = match phase {
            crate::RuntimeLifecyclePhase::PolicyForwardEntered => forward_entered,
            crate::RuntimeLifecyclePhase::StrategicReportEntered => strategic_entered,
            _ => ids.mint_event_id().expect("lifecycle event"),
        };
        let shutdown = phase == crate::RuntimeLifecyclePhase::ShutdownRequested;
        let draft = EventDraft::new(
            event_id,
            1,
            EventSeverity::Info,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            if shutdown {
                EventLinksDraft::default()
            } else {
                validated.event_links(None, None, None)
            },
            RuntimePayloadDraft::lifecycle_observed(owner_epoch, phase.clone(), AuditInput::new())
                .into(),
        )
        .sanitize(&RejectSecrets)
        .expect("sanitize lifecycle event");
        assert_eq!(draft.event_type(), EventType::RuntimeLifecycleObserved);
        assert_eq!(draft.event_type().family(), crate::EventFamily::Runtime);
        assert_eq!(draft.payload().schema(), crate::RUNTIME_PAYLOAD_SCHEMA);
        assert_eq!(draft.payload().sensitivity(), crate::Sensitivity::Internal);
        assert_eq!(draft.payload().action(), crate::EventAction::RuntimeAction);
        draft.payload().validate().expect("valid lifecycle payload");
        if shutdown {
            assert_eq!(draft.links(), &crate::EventLinks::default());
        } else {
            assert_eq!(draft.links().request_id(), Some(&request.request_id()));
            assert_eq!(
                draft.links().correlation_id(),
                Some(&request.correlation_id())
            );
            assert_eq!(draft.links().causation_id(), Some(causation.transport()));
        }
        let crate::EventPayload::Runtime(crate::RuntimePayload::LifecycleObserved(payload)) =
            draft.payload()
        else {
            panic!("typed lifecycle payload")
        };
        assert_eq!(payload.owner_epoch(), owner_epoch);
        assert_eq!(payload.phase(), phase);
        let wire = serde_json::to_value(&draft).expect("lifecycle event JSON");
        assert_eq!(wire["event_type"], "runtime.lifecycle_observed");
        assert_eq!(wire["severity"], "info");
        let restored: crate::EventPayload =
            serde_json::from_value(wire["payload"].clone()).expect("lifecycle round trip");
        assert_eq!(&restored, draft.payload());
        match phase {
            crate::RuntimeLifecyclePhase::PolicyForwardReturned { entered_event_id }
            | crate::RuntimeLifecyclePhase::StrategicReportReturned { entered_event_id } => {
                assert_eq!(
                    wire["payload"]["payload"]["data"]["phase"]["entered_event_id"],
                    serde_json::to_value(entered_event_id).expect("entered id JSON"),
                );
            }
            _ => {}
        }
        let public = serde_json::to_string(&draft.payload().public_projection())
            .expect("lifecycle public projection");
        assert!(public.contains("runtime.lifecycle_observed"));
        assert!(!public.contains("owner_epoch"));
        assert!(!public.contains("phase"));
        assert!(!public.contains("entered_event_id"));
    }
}

// Workflow #378 A4 (model sections 7.1 and 7.2, slice row M378:493): runtime-client revision 2,
// request v4 with `detail` and receipt v2 with `outcome`.

/// Every receipt state carries its code: admitted, observed, queued and cancelled their info
/// codes, completed the success code of the request kind; a denied or failed receipt carries its
/// refusal or failure, so its state has no code of its own.
#[test]
fn a4_every_receipt_state_carries_its_outcome_code() {
    use crate::outcome::Category;
    let health = request(RuntimeOperation::Health);
    let completed = RuntimeOperationKind::Health
        .success_code()
        .expect("health success code");
    for (state, code, category) in [
        (
            RuntimeReceiptState::Admitted,
            "request_admitted",
            Category::Info,
        ),
        (
            RuntimeReceiptState::Observed,
            "request_observed",
            Category::Info,
        ),
        (
            RuntimeReceiptState::Queued,
            "request_queued",
            Category::Info,
        ),
        (
            RuntimeReceiptState::Cancelled,
            "request_cancelled",
            Category::Info,
        ),
        (
            RuntimeReceiptState::Completed,
            completed.as_str(),
            Category::Success,
        ),
    ] {
        let outcome = receipt_state_outcome(&health, state).expect("state outcome");
        assert_eq!(outcome.code().as_str(), code, "{state:?}");
        assert_eq!(outcome.category(), category, "{state:?}");
        assert!(outcome.values().is_empty(), "{state:?}");
    }
    for state in [RuntimeReceiptState::Denied, RuntimeReceiptState::Failed] {
        assert_eq!(
            receipt_state_outcome(&health, state)
                .expect_err("a refusal carries its own outcome")
                .code()
                .as_str(),
            "invalid_receipt_outcome",
            "{state:?}"
        );
    }
}

/// One success code per request kind that completes (review L1): each is a success and no two
/// kinds share one. A kind that never answers completed carries its state's info code instead,
/// and the kinds of #389 section 2.3 get theirs with their behaviour: BindChannel with U-2, the
/// other four with U-3 and U-4.
#[test]
fn a4_each_request_kind_that_completes_has_its_own_success_code() {
    use crate::outcome::Category;
    use RuntimeOperationKind as Kind;
    let never_completed = [
        Kind::RequestShutdown,
        Kind::AcquireLease,
        Kind::QueueLease,
        Kind::PollQueuedLease,
        Kind::CancelQueuedLease,
        Kind::ObserveContainedPage,
        Kind::LoadPack,
        Kind::UnloadPack,
        // Workflow #429 R-0: refused `not_implemented` until their slices add the behaviour
        // (`RoutineSummary` completes since R-12, register §1.264, `StopInstanceRun` since R-6,
        // register §1.302, and `EditPackSchedule` and R-0c's `PackScheduleView` since R-8,
        // register §1.308).
        Kind::RunInstanceTask,
        Kind::EditResourceTarget,
        // The console's live view's four requests complete since S2 (0.12.182), each with its own
        // success code.
    ];
    let mut seen = std::collections::BTreeSet::new();
    for kind in RuntimeOperationKind::ALL {
        match kind.success_code() {
            Some(code) => {
                assert!(!never_completed.contains(kind), "{kind:?}");
                assert_eq!(code.category(), Category::Success, "{kind:?}");
                assert!(seen.insert(code.as_str()), "{kind:?} shares {code}");
            }
            None => assert!(
                never_completed.contains(kind),
                "{kind:?} completes without a success code"
            ),
        }
    }
}

/// Receipt v2 on the wire: `outcome` on every receipt and no `error` member; a refusal's top is
/// the Runtime's specific code with the Runtime error code, the operation and the halt as values,
/// and a busy refusal names the holder.
#[test]
fn a4_receipt_v2_carries_its_outcome_on_the_wire() {
    use crate::codes::ContractLocation;
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("epoch").transport();
    let health = request(RuntimeOperation::Health);
    let completed = RuntimeReceipt::success(
        &health,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::Health { owner_epoch },
    )
    .expect("completed receipt");
    assert_eq!(
        serde_json::to_value(&completed).expect("completed receipt JSON"),
        serde_json::json!({
            "schema_version": "actingcommand.runtime.receipt.v2",
            "request_id": serde_json::to_value(health.request_id()).expect("request id"),
            "correlation_id": serde_json::to_value(health.correlation_id()).expect("correlation id"),
            "state": "completed",
            "result": {"kind": "health", "owner_epoch": serde_json::to_value(owner_epoch).expect("epoch")},
            "outcome": {
                "schema_version": "actingcommand.outcome.v1",
                "code": "request_health_completed",
                "category": "success",
                "values": {}
            }
        })
    );

    let cancel = request(RuntimeOperation::CancelContainedTask {
        task_request_id: *ids.mint_request_id().expect("task request").transport(),
    });
    let refusal = RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false);
    let denied = RuntimeReceipt::failure(
        &cancel,
        RuntimeReceiptState::Denied,
        None,
        refusal.receipt_outcome(
            Some(SharedCode::ScheduledContainedTaskNotClientCancellable.code()),
            Some(ContractLocation::CancelContainedTask.location()),
        ),
    )
    .expect("denied receipt");
    assert_eq!(
        serde_json::to_value(&denied).expect("denied receipt JSON"),
        serde_json::json!({
            "schema_version": "actingcommand.runtime.receipt.v2",
            "request_id": serde_json::to_value(cancel.request_id()).expect("request id"),
            "correlation_id": serde_json::to_value(cancel.correlation_id()).expect("correlation id"),
            "state": "denied",
            "outcome": {
                "schema_version": "actingcommand.outcome.v1",
                "code": "scheduled_contained_task_not_client_cancellable",
                "category": "error",
                "values": {
                    "runtime_code": "invalid_request",
                    "operation": "cancel_contained_task",
                    "host_halted": false
                }
            }
        })
    );
    assert_eq!(denied.error_projection(), Some(refusal));

    let holder_id = *ids.mint_holder_id().expect("holder").transport();
    let lease_id = *ids.mint_lease_id().expect("lease").transport();
    let busy = RuntimeErrorProjection::new(RuntimeErrorCode::LeaseBusy, false)
        .with_holder(holder_id, lease_id);
    let acquire = request(RuntimeOperation::acquire_lease(
        "node.a",
        ids.mint_holder_id().expect("requesting holder"),
    ));
    let refused = RuntimeReceipt::failure(
        &acquire,
        RuntimeReceiptState::Denied,
        None,
        busy.receipt_outcome(
            Some(RuntimeErrorCode::LeaseBusy.code()),
            Some(ContractLocation::AcquireLease.location()),
        ),
    )
    .expect("busy receipt");
    assert_eq!(
        serde_json::to_value(&refused).expect("busy receipt JSON")["outcome"],
        serde_json::json!({
            "schema_version": "actingcommand.outcome.v1",
            "code": "lease_busy",
            "category": "error",
            "values": {
                "operation": "acquire_lease",
                "host_halted": false,
                "holder_id": serde_json::to_value(holder_id).expect("holder id"),
                "lease_id": serde_json::to_value(lease_id).expect("lease id")
            }
        })
    );
    assert_eq!(refused.error_projection(), Some(busy));

    for receipt in [completed, denied, refused] {
        let decoded: RuntimeReceipt =
            serde_json::from_str(&serde_json::to_string(&receipt).expect("receipt JSON"))
                .expect("receipt v2 decodes");
        decoded.validate().expect("decoded receipt validates");
        assert_eq!(decoded, receipt);
    }
}

/// Request v4: `detail` is optional; absent, the class default of the source applies, codes
/// only for the console (`source: ui`) and the full outcome for every other source.
#[test]
fn a4_request_v4_names_its_receipt_detail_or_takes_its_class_default() {
    use crate::outcome::Detail;
    let ids = issuer();
    let from = |actor, source| {
        RuntimeRequest::new(
            ids.mint_request_id().expect("request id"),
            ids.mint_correlation_id().expect("correlation id"),
            None,
            actor,
            source,
            1,
            RuntimeOperation::status(),
        )
        .expect("status request")
    };
    for (actor, source, class_default) in [
        (EventActor::User, EventSource::Ui, Detail::Codes),
        (EventActor::Cli, EventSource::Cli, Detail::Full),
        (EventActor::Lab, EventSource::Lab, Detail::Full),
        (EventActor::Agent, EventSource::Adapter, Detail::Full),
    ] {
        let request = from(actor, source);
        assert_eq!(request.detail(), None, "{source:?}");
        assert_eq!(request.receipt_detail(), class_default, "{source:?}");
        let wire = serde_json::to_value(&request).expect("request JSON");
        assert_eq!(wire["schema_version"], "actingcommand.runtime.request.v4");
        assert!(wire.get("detail").is_none(), "{source:?}");
        for detail in [Detail::Codes, Detail::Full] {
            let asked = request.clone().with_detail(detail);
            assert_eq!(asked.detail(), Some(detail), "{source:?}");
            assert_eq!(asked.receipt_detail(), detail, "{source:?}");
            let wire = serde_json::to_value(&asked).expect("request JSON");
            assert_eq!(
                wire["detail"],
                serde_json::to_value(detail).expect("detail JSON"),
                "{source:?}"
            );
            let decoded: RuntimeRequest = serde_json::from_value(wire).expect("request v4 decodes");
            decoded.validate().expect("decoded request validates");
            assert_eq!(decoded, asked, "{source:?}");
        }
    }
}

/// Codes mode keeps the registered names (the code, the operation, the Runtime error code) and
/// withholds the data values, except `host_halted`, which every denied or failed receipt carries
/// in every detail mode (coordinator ruling A-M1); it is filtered once, where the receipt leaves,
/// and a halted refusal reads back as fatal with its Runtime error code.
#[test]
fn a4_codes_mode_keeps_the_registered_names_and_withholds_the_data() {
    use crate::codes::ContractLocation;
    use crate::outcome::Detail;
    let ids = issuer();
    let operation = RuntimeOperation::CancelContainedTask {
        task_request_id: *ids.mint_request_id().expect("task request").transport(),
    };
    let ui = governance_request(operation.clone());
    let cli = request(operation);
    let refusal = RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, true);
    let full = RuntimeReceipt::failure(
        &ui,
        RuntimeReceiptState::Denied,
        None,
        refusal.receipt_outcome(
            Some(SharedCode::ScheduledContainedTaskNotClientCancellable.code()),
            Some(ContractLocation::CancelContainedTask.location()),
        ),
    )
    .expect("denied receipt");
    assert_eq!(full.outcome_envelope().detail(), Detail::Full);
    assert_eq!(full.clone().for_request_detail(&cli), full);

    let codes = full.clone().for_request_detail(&ui);
    assert_eq!(codes.outcome_envelope().detail(), Detail::Codes);
    assert_eq!(
        codes.outcome().code().as_str(),
        "scheduled_contained_task_not_client_cancellable"
    );
    assert_eq!(
        serde_json::Value::Object(codes.outcome().values().clone()),
        serde_json::json!({
            "operation": "cancel_contained_task",
            "runtime_code": "invalid_request",
            "host_halted": true
        })
    );
    let wire = serde_json::to_value(&codes).expect("codes receipt JSON");
    assert_eq!(wire["outcome"]["detail"], "codes");
    assert_eq!(wire["outcome"]["values"]["host_halted"], true);
    let decoded: RuntimeReceipt = serde_json::from_value(wire).expect("codes receipt decodes");
    decoded.validate().expect("codes receipt validates");
    assert_eq!(decoded, codes);
    assert_eq!(
        decoded.error_projection(),
        Some(RuntimeErrorProjection::new(
            RuntimeErrorCode::InvalidRequest,
            true
        ))
    );
    assert_eq!(full.error_projection(), Some(refusal));
}

/// The outcome must match the receipt's state (A4 review A-L2): an admitted receipt carries
/// `request_admitted`, not another state's info code; a completed receipt carries a success
/// code, not an info code; and a denied receipt names its Runtime error code, so a top that is
/// not one needs `runtime_code`.
#[test]
fn a4_a_receipt_outcome_that_does_not_match_its_state_is_refused() {
    use crate::codes::ContractLocation;
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("epoch").transport();
    let health = request(RuntimeOperation::Health);
    let info_envelope = |code: &str| {
        serde_json::json!({
            "schema_version": "actingcommand.outcome.v1",
            "code": code,
            "category": "info",
            "values": {}
        })
    };
    let admitted = RuntimeReceipt::success(
        &health,
        RuntimeReceiptState::Admitted,
        None,
        RuntimeResult::Health { owner_epoch },
    )
    .expect("admitted receipt");
    let completed = RuntimeReceipt::success(
        &health,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::Health { owner_epoch },
    )
    .expect("completed receipt");
    let cancel = request(RuntimeOperation::CancelContainedTask {
        task_request_id: *ids.mint_request_id().expect("task request").transport(),
    });
    let denied = RuntimeReceipt::failure(
        &cancel,
        RuntimeReceiptState::Denied,
        None,
        RuntimeErrorProjection::new(RuntimeErrorCode::InvalidRequest, false).receipt_outcome(
            Some(SharedCode::ScheduledContainedTaskNotClientCancellable.code()),
            Some(ContractLocation::CancelContainedTask.location()),
        ),
    )
    .expect("denied receipt");

    let mut admitted_as_queued = serde_json::to_value(&admitted).expect("admitted JSON");
    admitted_as_queued["outcome"] = info_envelope("request_queued");
    let mut completed_as_info = serde_json::to_value(&completed).expect("completed JSON");
    completed_as_info["outcome"] = info_envelope("request_admitted");
    let mut denied_unnamed = serde_json::to_value(&denied).expect("denied JSON");
    denied_unnamed["outcome"]["values"]
        .as_object_mut()
        .expect("denied values")
        .remove("runtime_code")
        .expect("denied runtime_code");
    for (case, wire) in [
        ("admitted with request_queued", admitted_as_queued),
        ("completed with an info code", completed_as_info),
        ("denied without a Runtime error code", denied_unnamed),
    ] {
        let receipt: RuntimeReceipt = serde_json::from_value(wire).expect("wire receipt");
        assert_eq!(
            receipt.validate().expect_err(case).code().as_str(),
            "invalid_receipt_outcome",
            "{case}"
        );
    }
}

/// Receipt v2 reserves `outcome` for the envelope: the contained run's result and the
/// cancellation status name how the run ended `task_result` (model section 8.1).
#[test]
fn a4_contained_task_results_name_their_end_task_result() {
    let ids = issuer();
    let completed = RuntimeResult::ContainedTaskCompleted {
        run_id: *ids.mint_run_id().expect("run").transport(),
        task_id: *ids.mint_task_id().expect("task").transport(),
        task_request_id: *ids.mint_request_id().expect("task request").transport(),
        response_deadline_monotonic_ms: None,
        task_result: TaskOutcome::Success,
        final_page: None,
        executed_steps: 1,
    };
    let wire = serde_json::to_value(&completed).expect("completed result JSON");
    assert_eq!(wire["task_result"], "success");
    assert!(wire.get("outcome").is_none());
    assert_eq!(
        serde_json::from_value::<RuntimeResult>(wire).expect("completed result decodes"),
        completed
    );

    let cancelled = ContainedTaskCancellationStatus::Terminal {
        deadline_monotonic_ms: None,
        task_result: TaskOutcome::Cancelled,
        reason: Some(ContainedTaskCancellationReason::ClientRequested),
        task_terminal: TerminalEvent {
            sequence: 1,
            event_id: *ids.mint_event_id().expect("task terminal").transport(),
        },
        lease_terminal: TerminalEvent {
            sequence: 2,
            event_id: *ids.mint_event_id().expect("lease terminal").transport(),
        },
        lease_disposition: ContainedTaskLeaseTerminal::Released,
    };
    cancelled.validate().expect("cancellation status");
    let wire = serde_json::to_value(&cancelled).expect("cancellation status JSON");
    assert_eq!(wire["task_result"], "cancelled");
    assert!(wire.get("outcome").is_none());
    assert_eq!(
        serde_json::from_value::<ContainedTaskCancellationStatus>(wire)
            .expect("cancellation status decodes"),
        cancelled
    );
}

/// Workflow #437 G1 fix round 2 (register §1.433; `runtime-client` 10): the status member
/// `device_held` round-trips in its instance's row of a `Status` result, and a row without it has
/// no `device_held` key; an unknown member of it, and a word other than `close_unconfirmed`, are
/// refused.
#[test]
fn g1_status_device_held_round_trips_and_is_strict() {
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let instance = |alias: &str| {
        RuntimeInstanceStatus::new(
            alias,
            *ids.mint_instance_id().expect("instance id").transport(),
            false,
            0,
            false,
            false,
            false,
        )
        .expect("instance status")
    };
    let held = InstanceDeviceHeld {
        device_group_wait: DeviceHeldWait::CloseUnconfirmed,
        alias: "node.a".to_owned(),
    };
    let status = RuntimeControlPlaneStatus::new(
        owner_epoch,
        vec![
            instance("node.a"),
            instance("node.b").with_device_held(Some(held.clone())),
        ],
    )
    .expect("status");
    let result = RuntimeResult::Status { status };
    let encoded = serde_json::to_value(&result).expect("status encodes");
    let decoded: RuntimeResult = serde_json::from_value(encoded.clone()).expect("status decodes");
    assert_eq!(decoded, result);
    let rows = encoded["status"]["instances"]
        .as_array()
        .expect("instance rows");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["instance_alias"], serde_json::json!("node.a"));
    assert!(rows[0].get("device_held").is_none(), "{encoded}");
    assert_eq!(rows[1]["instance_alias"], serde_json::json!("node.b"));
    assert_eq!(
        rows[1]["device_held"],
        serde_json::json!({"device_group_wait": "close_unconfirmed", "alias": "node.a"})
    );
    let RuntimeResult::Status { status } = decoded else {
        panic!("a status result");
    };
    status.validate().expect("status validates");
    assert_eq!(status.instances()[0].device_held(), None);
    assert_eq!(status.instances()[1].device_held(), Some(&held));

    let mut unknown = encoded.clone();
    unknown["status"]["instances"][1]["device_held"]["unknown_member"] = serde_json::json!(1);
    assert!(serde_json::from_value::<RuntimeResult>(unknown).is_err());
    let mut word = encoded;
    word["status"]["instances"][1]["device_held"]["device_group_wait"] =
        serde_json::json!("fenced");
    assert!(serde_json::from_value::<RuntimeResult>(word).is_err());

    // The two members of a phone's group each have a binding. A third, unbound handset is
    // still in the registry. An ordinary status never carries the extra member.
    let empty = RuntimeControlPlaneStatus::new(owner_epoch, Vec::new()).expect("no instances");
    assert_eq!(
        serde_json::to_string(&empty).expect("ordinary status"),
        format!(
            r#"{{"owner_epoch":{},"instances":[]}}"#,
            serde_json::to_string(&owner_epoch).unwrap()
        )
    );
    let physical = |alias| {
        instance(alias)
            .with_backend_metadata(crate::ExecutionBackendProvenance::PhysicalDevice, None)
    };
    let plain = RuntimeControlPlaneStatus::new(
        owner_epoch,
        vec![physical("node.b"), physical("node.a"), physical("node.c")],
    )
    .expect("three applications");
    let before = serde_json::to_value(&plain).expect("ordinary status");
    assert!(before.get("handset_bindings").is_none());
    let rows = plain
        .instances()
        .iter()
        .map(|instance| {
            let grouped = instance.instance_alias() != "node.c";
            RuntimeHandsetBinding {
                instance_id: instance.instance_id(),
                instance_alias: instance.instance_alias().to_owned(),
                system: if grouped {
                    crate::DeviceSystem::Android
                } else {
                    crate::DeviceSystem::Ios
                },
                device_group: grouped.then(|| "device.one".to_owned()),
                device_key: grouped.then(|| format!("sha256:{}", "1".repeat(64))),
            }
        })
        .collect::<Vec<_>>();
    let with = plain
        .clone()
        .with_handset_bindings(rows.iter().rev().cloned().collect())
        .expect("one binding per member");
    assert_eq!(with.handset_bindings(), Some(rows.as_slice()));
    let wire = serde_json::to_value(&with).expect("bindings on request");
    let unbound = &wire["handset_bindings"][2];
    assert_eq!(unbound.get("device_key"), Some(&serde_json::Value::Null));
    assert_eq!(unbound.get("device_group"), Some(&serde_json::Value::Null));
    let read: RuntimeControlPlaneStatus = serde_json::from_value(wire.clone()).expect("bindings");
    read.validate().expect("matching registry");
    assert_eq!(read, with);
    for field in ["device_group", "device_key"] {
        let mut incomplete = wire.clone();
        incomplete["handset_bindings"][2]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert!(serde_json::from_value::<RuntimeControlPlaneStatus>(incomplete).is_err());
    }
    let mut missing = wire.clone();
    missing["handset_bindings"] = serde_json::Value::Null;
    assert!(serde_json::from_value::<RuntimeControlPlaneStatus>(missing).is_err());
    for (index, field, invalid) in [
        (
            1,
            "instance_id",
            wire["handset_bindings"][0]["instance_id"].clone(),
        ),
        (1, "instance_alias", serde_json::json!("node.a")),
        (2, "device_key", serde_json::json!("not-a-key")),
        (1, "device_key", serde_json::Value::Null),
        (1, "device_group", serde_json::json!("another.group")),
        (1, "system", serde_json::json!("ios")),
    ] {
        let mut invalid_wire = wire.clone();
        invalid_wire["handset_bindings"][index][field] = invalid;
        let invalid: RuntimeControlPlaneStatus =
            serde_json::from_value(invalid_wire).expect("typed row");
        assert!(invalid.validate().is_err(), "{field}");
    }
    let mut original = wire;
    original.as_object_mut().unwrap().remove("handset_bindings");
    assert_eq!(original, before);
    for (operation, status) in [
        (RuntimeOperation::status(), with),
        (RuntimeOperation::status_with_handset_bindings(), plain),
    ] {
        assert!(
            RuntimeReceipt::success(
                &request(operation),
                RuntimeReceiptState::Completed,
                None,
                RuntimeResult::Status { status }
            )
            .is_err()
        );
    }
}

/// #480 PG-2c (register §1.472; `runtime-client` 12): `PauseScheduling.pause_mode` is `stand` when
/// absent (the request of a client of revision 11 or lower), each of its two words decodes, it is
/// written on every request, and a word outside the pair is refused.
#[test]
fn pg2c_pause_mode_is_stand_when_absent_and_a_closed_pair() {
    let operation = |mode: Option<&str>| {
        let mut wire = serde_json::json!({
            "operation": "pause_scheduling",
            "scope": {"kind": "instance", "instance_alias": "node.a"},
            "pause_reason": "operator",
            "drain_timeout_ms": 1_000,
        });
        if let Some(mode) = mode {
            wire["pause_mode"] = serde_json::json!(mode);
        }
        serde_json::from_value::<RuntimeOperation>(wire)
    };
    let mode_of = |decoded: RuntimeOperation| match decoded {
        RuntimeOperation::PauseScheduling { pause_mode, .. } => pause_mode,
        other => panic!("a pause: {other:?}"),
    };
    assert_eq!(
        mode_of(operation(None).expect("absent")),
        SchedulingPauseMode::Stand
    );
    assert_eq!(
        mode_of(operation(Some("stand")).expect("stand")),
        SchedulingPauseMode::Stand
    );
    let hold = operation(Some("quiet_or_lift")).expect("quiet_or_lift");
    hold.validate().expect("a valid pause");
    assert_eq!(
        serde_json::to_value(&hold).expect("encodes")["pause_mode"],
        serde_json::json!("quiet_or_lift")
    );
    assert_eq!(mode_of(hold), SchedulingPauseMode::QuietOrLift);
    assert!(operation(Some("lift")).is_err(), "a word outside the pair");
}

/// HOLD-WAIT T5 (`runtime-client` 24; `contracts/scheduling-pause.md`, "Operations and origin
/// gate"): the Runtime takes every drain the configuration key `install.stop.drain_timeout_ms`
/// allows (`1_000..=3_600_000`), in either mode, and refuses one millisecond past either bound;
/// the mode's two words are revision 12's, written as before, so a client of revision 12 to 23
/// reads and writes them unchanged. The player hold keeps its own bound, `600_000`.
#[test]
fn hold_wait_t5_the_runtime_takes_every_drain_the_install_key_allows() {
    assert_eq!(MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, 1_000);
    assert_eq!(MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS, 3_600_000);
    assert_eq!(
        super::player_hold::MAX_PLAYER_HOLD_DRAIN_TIMEOUT_MS,
        600_000,
        "the player hold's bound stays"
    );
    let operation = |drain_timeout_ms: u64, mode: &str| {
        serde_json::from_value::<RuntimeOperation>(serde_json::json!({
            "operation": "pause_scheduling",
            "scope": {"kind": "instance", "instance_alias": "node.a"},
            "pause_reason": "lab-place-1",
            "drain_timeout_ms": drain_timeout_ms,
            "pause_mode": mode,
        }))
        .expect("a pause decodes")
    };
    for mode in ["stand", "quiet_or_lift"] {
        for taken in [
            MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS,
            600_001,
            MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS,
        ] {
            let pause = operation(taken, mode);
            pause
                .validate()
                .unwrap_or_else(|error| panic!("{mode} {taken}: {error:?}"));
            assert_eq!(
                serde_json::to_value(&pause).expect("encodes")["pause_mode"],
                serde_json::json!(mode),
                "the word as revision 12 writes it"
            );
        }
        for refused in [
            MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS - 1,
            MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS + 1,
        ] {
            assert_eq!(
                operation(refused, mode)
                    .validate()
                    .expect_err("out of bounds")
                    .code()
                    .as_str(),
                "invalid_scheduling_pause_drain_timeout",
                "{mode} {refused}"
            );
        }
    }
}

/// #480 PG-2c (register §1.472; `runtime-client` 12): a reader of revision 12 reads the instance
/// pause's `pause_mode` and `in_the_way` in a `Status` result; a pause without them has neither
/// key (what a reader of revision 11 reads); a word outside `pause_obstacle` is refused at the
/// decode, a word twice and anything in the way of a `released` pause by the check.
#[test]
fn pg2c_status_pause_members_round_trip_and_are_strict() {
    let ids = issuer();
    let owner_epoch = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let pause = |stage: InstancePauseStage, in_the_way: Vec<PauseObstacle>| InstancePauseState {
        revision: 1,
        pause_reason: SchedulingPauseReason::new("operator").expect("reason"),
        since_unix_ms: 10,
        stage,
        pause_mode: (!in_the_way.is_empty()).then_some(SchedulingPauseMode::Stand),
        in_the_way,
        expires_at_unix_ms: None,
    };
    let instance = |alias: &str, held: InstancePauseState| {
        RuntimeInstanceStatus::new(
            alias,
            *ids.mint_instance_id().expect("instance id").transport(),
            false,
            0,
            false,
            false,
            false,
        )
        .and_then(|status| status.with_pause(Some(held)))
        .expect("instance status")
    };
    let standing = pause(
        InstancePauseStage::Paused,
        vec![PauseObstacle::Lease, PauseObstacle::QueuedEntry],
    );
    let status = RuntimeControlPlaneStatus::new(
        owner_epoch,
        vec![
            instance("node.a", pause(InstancePauseStage::Released, Vec::new())),
            instance("node.b", standing.clone()),
        ],
    )
    .expect("status");
    let result = RuntimeResult::Status { status };
    let encoded = serde_json::to_value(&result).expect("status encodes");
    let decoded: RuntimeResult = serde_json::from_value(encoded.clone()).expect("status decodes");
    assert_eq!(decoded, result);
    let rows = encoded["status"]["instances"]
        .as_array()
        .expect("instance rows");
    let quiet = rows[0]["pause"].as_object().expect("node.a's pause");
    assert!(
        !quiet.contains_key("pause_mode") && !quiet.contains_key("in_the_way"),
        "{encoded}"
    );
    assert_eq!(rows[1]["pause"]["pause_mode"], serde_json::json!("stand"));
    assert_eq!(
        rows[1]["pause"]["in_the_way"],
        serde_json::json!(["lease", "queued_entry"])
    );

    let mut word = encoded;
    word["status"]["instances"][1]["pause"]["in_the_way"] = serde_json::json!(["in_the_way"]);
    assert!(serde_json::from_value::<RuntimeResult>(word).is_err());
    let twice = pause(
        InstancePauseStage::Paused,
        vec![PauseObstacle::Lease, PauseObstacle::Lease],
    );
    assert!(twice.validate().is_err(), "a word twice");
    let released = pause(
        InstancePauseStage::Released,
        vec![PauseObstacle::ContainedRun],
    );
    assert!(
        released.validate().is_err(),
        "nothing in the way once released"
    );
    standing.validate().expect("a standing pause");
}

/// #480 PG-2c fix round 3: the completed receipt of a resume of `scope` with `selfcheck`, as the
/// Runtime builds it.
fn resumed_receipt(
    scope: &SchedulingPauseScope,
    selfcheck: Option<SchedulingResumeSelfCheck>,
) -> RuntimeContractResult<RuntimeReceipt> {
    RuntimeReceipt::success(
        &request(RuntimeOperation::ResumeScheduling {
            scope: scope.clone(),
            expected: None,
            person_dealt_with: false,
        }),
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::SchedulingResumed {
            scope: scope.clone(),
            revision: 2,
            selfcheck,
        },
    )
}

/// #480 PG-2c fix round 3 (the coordinator's ruling: the rule stays as v0.12.72 has it): an
/// instance resume always carries a self-check, so a completed receipt of one without it is still
/// refused (`invalid_scheduling_pause_receipt`), as every client of an earlier build refuses it.
#[test]
fn pg2c_fix3_an_instance_resume_without_a_selfcheck_is_still_refused() {
    let instance = SchedulingPauseScope::Instance {
        instance_alias: "node.a".to_owned(),
    };

    let refused = resumed_receipt(&instance, None).expect_err("an instance resume without one");

    assert_eq!(
        refused.code().as_str(),
        "invalid_scheduling_pause_receipt",
        "{refused:?}"
    );
}

/// #480 PG-2c fix round 3 (`contracts/scheduling-pause.md`, "Resume"): the self-check of a resume
/// that ran no reconnect, both sides `ok: false` with no values and no `failure_code`, validates;
/// the completed receipt of an instance resume that carries it with
/// `scheduling_resume_without_reconnect` as its success code's cause
/// (`RuntimeReceipt::scheduling_resumed`) validates and carries that cause.
#[test]
fn pg2c_fix3_a_resume_without_a_reconnect_says_so_on_its_receipt() {
    let instance = SchedulingPauseScope::Instance {
        instance_alias: "node.a".to_owned(),
    };
    let selfcheck = SchedulingResumeSelfCheck {
        capture: SchedulingResumeCaptureCheck {
            ok: false,
            width: None,
            height: None,
            capture_backend: None,
        },
        touch: SchedulingResumeTouchCheck {
            ok: false,
            backend: None,
            max_x: None,
            max_y: None,
            invasive: false,
        },
        failure_code: None,
    };

    selfcheck
        .validate()
        .expect("the self-check of no reconnect");
    let receipt = RuntimeReceipt::scheduling_resumed(
        &request(RuntimeOperation::ResumeScheduling {
            scope: instance.clone(),
            expected: None,
            person_dealt_with: false,
        }),
        RuntimeResult::SchedulingResumed {
            scope: instance,
            revision: 2,
            selfcheck: Some(selfcheck),
        },
        Some(crate::outcome::Outcome::relayed(
            "scheduling_resume_without_reconnect",
        )),
    )
    .expect("the receipt of a resume without a reconnect");
    let [cause] = receipt.outcome().causes() else {
        panic!("one cause: {receipt:?}");
    };
    assert_eq!(
        cause.outcome().code().as_str(),
        "scheduling_resume_without_reconnect",
        "{receipt:?}"
    );
    assert!(resumed_receipt(&SchedulingPauseScope::Global, None).is_ok());
}
