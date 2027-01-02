// SPDX-License-Identifier: AGPL-3.0-only

//! #382 C-1 (test plan C-1). G6, inventory key R3: the result class of a failed client call
//! (Workflow #338 R6). G3, inventory key R1: the receipt waits of existing operations, by their
//! contract values.

use crate::client::{
    INSTANCE_DISCOVERY_RESPONSE_TIMEOUT, contained_task_response_timeout,
    pause_scheduling_response_timeout, receipt_response_timeout,
};
use crate::{RuntimeClientConfig, RuntimeClientError, RuntimeClientErrorClass};
use actingcommand_contract::{
    ApplicationLifecycleAction, ArtifactKind, ArtifactMediaType, ArtifactProducer,
    ArtifactRedactionState, EventActor, EventSource, IdentifierIssuer, ProjectedArtifactReference,
    RetentionClass, RuntimeErrorCode, RuntimeErrorProjection, RuntimeOperation, RuntimeReceipt,
    RuntimeReceiptState, RuntimeRequest, RuntimeResult, SavedArtifactOcrRequest,
    SavedArtifactOcrSource, SchedulingPauseScope, TerminalEvent,
};
use std::time::Duration;

/// Workflow #338 R6: the class of each Runtime error code. No wildcard: a new code must be
/// classified here.
fn r6_class(code: RuntimeErrorCode) -> RuntimeClientErrorClass {
    use RuntimeClientErrorClass::{Device, Runtime, Safety, Usage};
    match code {
        RuntimeErrorCode::InvalidRequest
        | RuntimeErrorCode::InstanceUnknown
        | RuntimeErrorCode::PackageInvalid => Usage,
        RuntimeErrorCode::LeaseBusy
        | RuntimeErrorCode::LeaseCooldown
        | RuntimeErrorCode::LeaseExpired
        | RuntimeErrorCode::LeaseMissing
        | RuntimeErrorCode::LeaseMismatch
        | RuntimeErrorCode::HolderMismatch
        | RuntimeErrorCode::ConnectionMismatch
        | RuntimeErrorCode::InstanceMismatch
        | RuntimeErrorCode::QueueFull
        | RuntimeErrorCode::QueueExpired
        | RuntimeErrorCode::QueueMissing
        | RuntimeErrorCode::QueueConnectionMismatch
        | RuntimeErrorCode::TransferNotSafe
        | RuntimeErrorCode::ContainedTaskBusy
        | RuntimeErrorCode::RuntimeBusy => Safety,
        RuntimeErrorCode::CaptureFailed
        | RuntimeErrorCode::RecognitionFailed
        | RuntimeErrorCode::BackendOpenFailed
        | RuntimeErrorCode::BackendOperationFailed
        | RuntimeErrorCode::ContainedTaskDeadlineExceeded
        | RuntimeErrorCode::ContainedTaskCancelled
        | RuntimeErrorCode::ContainedTaskPaused => Device,
        RuntimeErrorCode::RuntimeUnavailable
        | RuntimeErrorCode::RuntimeHalted
        | RuntimeErrorCode::OwnerConflict
        | RuntimeErrorCode::StaleOwnerEpoch
        | RuntimeErrorCode::LedgerFailure
        | RuntimeErrorCode::RuntimeOwnerMismatch
        | RuntimeErrorCode::ProtocolInvalid
        | RuntimeErrorCode::EvidenceExportFailed => Runtime,
    }
}

#[test]
fn gate_every_runtime_error_code_has_its_r6_disposition() {
    for code in [
        RuntimeErrorCode::RuntimeBusy,
        RuntimeErrorCode::RuntimeOwnerMismatch,
        RuntimeErrorCode::InvalidRequest,
        RuntimeErrorCode::RuntimeUnavailable,
        RuntimeErrorCode::RuntimeHalted,
        RuntimeErrorCode::OwnerConflict,
        RuntimeErrorCode::ProtocolInvalid,
        RuntimeErrorCode::InstanceUnknown,
        RuntimeErrorCode::LeaseBusy,
        RuntimeErrorCode::LeaseCooldown,
        RuntimeErrorCode::LeaseExpired,
        RuntimeErrorCode::LeaseMissing,
        RuntimeErrorCode::StaleOwnerEpoch,
        RuntimeErrorCode::LeaseMismatch,
        RuntimeErrorCode::QueueFull,
        RuntimeErrorCode::QueueExpired,
        RuntimeErrorCode::QueueMissing,
        RuntimeErrorCode::QueueConnectionMismatch,
        RuntimeErrorCode::TransferNotSafe,
        RuntimeErrorCode::InstanceMismatch,
        RuntimeErrorCode::HolderMismatch,
        RuntimeErrorCode::ConnectionMismatch,
        RuntimeErrorCode::CaptureFailed,
        RuntimeErrorCode::RecognitionFailed,
        RuntimeErrorCode::BackendOpenFailed,
        RuntimeErrorCode::BackendOperationFailed,
        RuntimeErrorCode::PackageInvalid,
        RuntimeErrorCode::EvidenceExportFailed,
        RuntimeErrorCode::LedgerFailure,
        RuntimeErrorCode::ContainedTaskDeadlineExceeded,
        RuntimeErrorCode::ContainedTaskBusy,
        RuntimeErrorCode::ContainedTaskCancelled,
        RuntimeErrorCode::ContainedTaskPaused,
    ] {
        let projection = RuntimeErrorProjection::new(code, false);
        let error = RuntimeClientError::rejected(
            actingcommand_contract::codes::ContractLocation::RunContainedTask.location(),
            projection.clone(),
            projection.receipt_outcome(None, None),
        );
        assert_eq!(error.disposition(), r6_class(code), "{code:?}");
    }
}

#[test]
fn gate_failures_after_send_without_a_projection_are_uncertain() {
    for (code, operation) in [
        // The receipt timed out.
        (
            crate::ClientCode::RuntimeReceiptTimeout.code(),
            actingcommand_contract::codes::ContractLocation::RunContainedTask.location(),
        ),
        // The receipt was not read or not confirmed.
        (
            crate::ClientCode::RuntimeReceiptHeaderFailed.code(),
            actingcommand_contract::codes::ContractLocation::PauseScheduling.location(),
        ),
        (
            crate::ClientCode::RuntimeReceiptReadFailed.code(),
            actingcommand_contract::codes::ContractLocation::RequestRuntimeShutdown.location(),
        ),
        (
            crate::ClientCode::RuntimeShutdownReceiptUnconfirmed.code(),
            actingcommand_contract::codes::ContractLocation::RequestRuntimeShutdown.location(),
        ),
        (
            crate::ClientCode::RuntimeSchedulingResumeUnconfirmed.code(),
            actingcommand_contract::codes::ContractLocation::ResumeScheduling.location(),
        ),
        // The owner epoch changed while the request was out.
        (
            crate::ClientCode::RuntimeOwnerEpochChanged.code(),
            crate::ClientLocation::RecoverContainedTaskTimeout.location(),
        ),
        (
            crate::ClientCode::RuntimeOwnerEpochChanged.code(),
            actingcommand_contract::codes::ContractLocation::ResumeScheduling.location(),
        ),
        // `runtime_contained_task_recovery_*`.
        (
            crate::ClientCode::RuntimeContainedTaskRecoveryRequired.code(),
            crate::ClientLocation::CancelContainedTaskAndReset.location(),
        ),
        (
            crate::ClientCode::RuntimeContainedTaskRecoveryFailed.code(),
            crate::ClientLocation::RecoverContainedTaskTimeout.location(),
        ),
    ] {
        assert_eq!(
            RuntimeClientError::fatal(code, operation).disposition(),
            RuntimeClientErrorClass::Uncertain,
            "{code} during {operation}"
        );
    }

    // The same epoch change found while connecting, before any request was sent.
    assert_ne!(
        RuntimeClientError::fatal(
            crate::ClientCode::RuntimeOwnerEpochChanged.code(),
            crate::ClientLocation::ConnectRuntime.location()
        )
        .disposition(),
        RuntimeClientErrorClass::Uncertain
    );
}

#[test]
fn gate_a_failure_chained_to_an_after_send_failure_is_uncertain() {
    // The chain `run_contained_task` raises when the receipt of a contained run times out.
    let error = RuntimeClientError::fatal(
        crate::ClientCode::RuntimeContainedTaskResponseTimeout.code(),
        actingcommand_contract::codes::ContractLocation::RunContainedTask.location(),
    )
    .with_related(RuntimeClientError::fatal(
        crate::ClientCode::RuntimeReceiptTimeout.code(),
        actingcommand_contract::codes::ContractLocation::RunContainedTask.location(),
    ));
    assert_eq!(error.disposition(), RuntimeClientErrorClass::Uncertain);
}

#[test]
fn gate_settled_failures_are_not_uncertain() {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let request = RuntimeRequest::new(
        ids.mint_request_id().expect("request"),
        ids.mint_correlation_id().expect("correlation"),
        None,
        EventActor::Cli,
        EventSource::Cli,
        1,
        RuntimeOperation::Health,
    )
    .expect("request");
    let receipt = RuntimeReceipt::success(
        &request,
        RuntimeReceiptState::Completed,
        None,
        RuntimeResult::Health {
            owner_epoch: *ids.mint_owner_epoch().expect("epoch").transport(),
        },
    )
    .expect("receipt");
    let after_commit = RuntimeClientError::after_commit(
        crate::ClientCode::RuntimeProjectionFailedAfterTerminal.code(),
        crate::ClientLocation::QueryRuntimeFlowProjection.location(),
        receipt,
        RuntimeClientError::fatal(
            crate::ClientCode::RuntimeReceiptTimeout.code(),
            actingcommand_contract::codes::ContractLocation::QueryRuntimeEvents.location(),
        ),
    );
    assert_ne!(
        after_commit.disposition(),
        RuntimeClientErrorClass::Uncertain,
        "a committed terminal receipt settles its request"
    );

    // Raised with the dropped request's own failure as its related failure: the same owner,
    // reached again, shows the request was not performed.
    let not_performed = RuntimeClientError::fatal(
        crate::ClientCode::RuntimeOperationUnsupported.code(),
        actingcommand_contract::codes::ContractLocation::ResumeScheduling.location(),
    )
    .with_related(RuntimeClientError::fatal(
        crate::ClientCode::RuntimeReceiptHeaderFailed.code(),
        actingcommand_contract::codes::ContractLocation::ResumeScheduling.location(),
    ));
    assert_ne!(
        not_performed.disposition(),
        RuntimeClientErrorClass::Uncertain,
        "runtime_operation_unsupported settles its request"
    );
}

/// A saved-artifact OCR request; the receipt wait depends only on the operation kind.
fn recognize_artifact(ids: &IdentifierIssuer) -> RuntimeOperation {
    let frame_id = *ids.mint_frame_id().expect("frame id").transport();
    let event = |sequence| TerminalEvent {
        sequence,
        event_id: *ids.mint_event_id().expect("event id").transport(),
    };
    RuntimeOperation::RecognizeArtifact {
        request: Box::new(SavedArtifactOcrRequest {
            source: SavedArtifactOcrSource {
                state_root: "C:\\state".to_owned(),
                through_sequence: 3,
                frame_id,
                artifact: ProjectedArtifactReference {
                    artifact_id: *ids.mint_artifact_id().expect("artifact id").transport(),
                    kind: ArtifactKind::CaptureFrame,
                    run_id: None,
                    frame_id: Some(frame_id),
                    correlation_id: None,
                    object_key: None,
                    media_type: ArtifactMediaType::ImagePng,
                    byte_count: 4096,
                    sha256: "0".repeat(64),
                    created_at_unix_ms: 1_760_000_000_000,
                    producer: ArtifactProducer::CapturePipeline,
                    retention_class: RetentionClass::Adaptive,
                    redaction_state: ArtifactRedactionState::NotRequired,
                },
                created: event(1),
                verified: event(2),
                captured: event(3),
            },
            package_path: "C:\\packages\\saved-ocr.zip".to_owned(),
            target_id: "fixture/ocr".to_owned(),
        }),
    }
}

#[test]
fn gate_documented_operations_wait_their_contract_receipt_budget() {
    use actingcommand_contract::{LiveViewControlAction as Action, LiveViewGesture};

    let io = Duration::from_millis(100);
    let backend_open = Duration::from_secs(2);
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let holder_id = *ids.mint_holder_id().expect("holder id").transport();
    let control_id = *ids.mint_request_id().expect("takeover id").transport();
    let window = |action| RuntimeOperation::LiveViewControl {
        instance_alias: "node-01".to_owned(),
        view_id: 7,
        action,
    };
    let open = |ios_window| RuntimeOperation::OpenLiveView {
        instance_alias: "node-01".to_owned(),
        request: actingcommand_contract::LiveViewRequest {
            ttl_ms: actingcommand_contract::MAX_LIVE_VIEW_TTL_MS,
            window_for: Some(*ids.mint_instance_id().expect("instance id").transport()),
            ios_window,
            ..actingcommand_contract::LiveViewRequest::default()
        },
    };
    // The open of a backend, its cleanup, and the emulator's name read twice.
    let on_the_grant = backend_open * 2
        + io
        + 2 * (actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT + Duration::from_secs(1));
    for (row, operation, expected) in [
        ("window open", open(false), io),
        // Revision 54: the Runtime looks at an iPhone before its window opens.
        (
            "iPhone window open",
            open(true),
            Duration::from_secs(12) + io,
        ),
        ("window takeover", window(Action::TakeOver {}), backend_open),
        (
            "window presence",
            window(Action::Presence { control_id }),
            backend_open,
        ),
        // Revision 57: the grant of control on the video checks the emulator and opens the touch,
        // whichever of the two meets it. A receipt that came later than this would end the connection.
        (
            "window takeover on the video",
            window(Action::TakeOverVideo {}),
            on_the_grant,
        ),
        (
            "window poll",
            window(Action::Poll { control_id }),
            on_the_grant,
        ),
        (
            "window press on the video",
            window(Action::Press {
                control_id,
                frame_seq: 3,
                geometry_seq: 1,
                gesture: LiveViewGesture::Swipe {
                    from_x: 8,
                    from_y: 9,
                    to_x: 10,
                    to_y: 11,
                    duration_ms: 650,
                },
            }),
            on_the_grant + Duration::from_millis(650),
        ),
        (
            "window release",
            window(Action::Release { control_id }),
            backend_open + io,
        ),
        (
            "ordinary preview close",
            RuntimeOperation::CloseLiveView { view_id: 7 },
            io,
        ),
        (
            "window refresh with the longer emulator check",
            window(Action::Refresh { control_id }),
            on_the_grant,
        ),
        (
            "window gesture",
            window(Action::Input {
                control_id,
                frame_id: *ids.mint_frame_id().expect("frame id").transport(),
                frame_seq: 3,
                geometry_seq: 1,
                gesture: LiveViewGesture::LongTap {
                    x: 8,
                    y: 9,
                    duration_ms: 650,
                },
            }),
            backend_open * 2 + Duration::from_millis(650) + io,
        ),
        // saved-artifact-ocr.md: the 120-second request deadline plus the receipt I/O allowance.
        (
            "recognize_artifact",
            recognize_artifact(&ids),
            Duration::from_millis(120_000) + io,
        ),
        // scheduling-pause.md: 30 000 ms backend-open bound plus 3 000 ms claim wait plus io.
        (
            "self_check_instance",
            RuntimeOperation::SelfCheckInstance {
                instance_alias: "node-01".to_owned(),
                accept_name: None,
            },
            Duration::from_millis(33_000) + io,
        ),
        (
            "self_check_instance_accept_name",
            RuntimeOperation::SelfCheckInstance {
                instance_alias: "node-01".to_owned(),
                accept_name: Some("neutral-one".to_owned()),
            },
            Duration::from_millis(33_000) + actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT + io,
        ),
        (
            "instance resume",
            RuntimeOperation::ResumeScheduling {
                scope: SchedulingPauseScope::Instance {
                    instance_alias: "node-01".to_owned(),
                },
                expected: None,
                person_dealt_with: false,
            },
            Duration::from_millis(33_000) + io,
        ),
        // scheduling-pause.md: a global resume keeps the IO timeout.
        (
            "global resume",
            RuntimeOperation::ResumeScheduling {
                scope: SchedulingPauseScope::Global,
                expected: None,
                person_dealt_with: false,
            },
            io,
        ),
        // At the maximum legal ADB timeout: three transport calls and one or two
        // writes. Each vendor or ADB process also has 1 s for child and pipe cleanup.
        (
            "application_stop",
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: "node-01".to_owned(),
                holder_id,
                action: ApplicationLifecycleAction::Stop,
            },
            io + backend_open + Duration::from_secs(3 + 22 + 4 * 121),
        ),
        (
            "application_lifecycle",
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: "node-01".to_owned(),
                holder_id,
                action: ApplicationLifecycleAction::Launch,
            },
            io + backend_open
                + 2 * actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT
                + Duration::from_secs(3 + 2 + 4 * 121),
        ),
        (
            "application_restart",
            RuntimeOperation::ApplicationLifecycle {
                instance_alias: "node-01".to_owned(),
                holder_id,
                action: ApplicationLifecycleAction::Restart,
            },
            io + backend_open + Duration::from_secs(3 + 22 + 5 * 121) + Duration::from_millis(500),
        ),
        // No budget of their own: the IPC read/write timeout.
        ("status", RuntimeOperation::status(), io),
        (
            "runtime_fact_snapshot",
            RuntimeOperation::runtime_fact_snapshot(),
            io,
        ),
    ] {
        assert_eq!(
            receipt_response_timeout(&operation, io, backend_open),
            Ok(expected),
            "{row}"
        );
    }

    // With the default budgets a phone's retained session can take longer to close
    // than the emulator check. Both paths still need capture, cleanup and transport.
    assert_eq!(
        receipt_response_timeout(
            &window(Action::Refresh { control_id }),
            Duration::from_secs(5),
            Duration::from_secs(60),
        ),
        Ok(Duration::from_secs(185))
    );
    // An iPhone's looks fit both waits: the one before its window opens, and the two before its
    // controller's first picture, within the emulator check's part. Each child also has 1 s to end.
    let look = |wait_ms| Duration::from_millis(wait_ms) + Duration::from_secs(1);
    assert!(look(actingcommand_device::ACIB_FRONT_WAIT_MS) <= Duration::from_secs(12));
    assert!(
        look(actingcommand_device::ACIB_CABLE_WAIT_MS)
            + look(actingcommand_device::ACIB_FRONT_WAIT_MS)
            <= 2 * (actingcommand_device::MUMU_MANAGER_COMMAND_TIMEOUT + Duration::from_secs(1))
    );

    // The frozen IPC read/write timeout is 5 000 ms.
    assert_eq!(
        RuntimeClientConfig::new(
            "C:\\state",
            crate::RuntimeChannel::Cli,
            EventActor::Cli,
            EventSource::Cli
        )
        .io_timeout(),
        Duration::from_millis(5_000)
    );
}

#[test]
fn gate_instance_discovery_waits_25_s_for_its_receipt() {
    // emulator-control.md: `discover_instances()` waits 25 s for the receipt.
    assert_eq!(INSTANCE_DISCOVERY_RESPONSE_TIMEOUT, Duration::from_secs(25));
}

#[test]
fn gate_a_contained_task_receipt_wait_covers_its_deadline() {
    // contracts/README.md: the default task deadline 60 000 ms and the task RPC ceiling
    // 1 800 000 ms; the receipt wait follows the task's deadline, not the IO exchange.
    let io = Duration::from_millis(100);
    for deadline_ms in [60_000_u64, 1_800_000] {
        let deadline = Duration::from_millis(deadline_ms);
        let wait = contained_task_response_timeout(io, deadline).expect("the receipt wait");
        assert!(wait >= deadline, "{deadline_ms} ms: {wait:?}");
    }
}

#[test]
fn gate_a_pause_waits_its_drain_plus_30_s_grace_plus_io() {
    // scheduling-pause.md: the drain timeout plus the 30 000 ms checkpoint grace plus the IO
    // timeout. HOLD-WAIT T5 (`runtime-client` 24): the drain's bounds are those of
    // `install.stop.drain_timeout_ms`, 1 000..=3 600 000 ms, and the wait follows the drain to its
    // upper bound with no shorter bound of the client's own.
    let io = Duration::from_millis(100);
    for drain_timeout_ms in [
        actingcommand_contract::MIN_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS,
        600_000,
        actingcommand_contract::MAX_SCHEDULING_PAUSE_DRAIN_TIMEOUT_MS,
    ] {
        assert_eq!(
            pause_scheduling_response_timeout(drain_timeout_ms, io),
            Ok(Duration::from_millis(drain_timeout_ms + 30_000) + io),
            "drain {drain_timeout_ms} ms"
        );
    }
}
