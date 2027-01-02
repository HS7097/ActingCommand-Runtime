// SPDX-License-Identifier: AGPL-3.0-only

//! The contract crate's outcome codes and locations (Workflow #378). Every entry is listed in
//! the fragment `contracts/outcome-codes/contract.json`; the outcome guard (G1) checks both
//! directions. A2a (brief-a2a.md) registers the crate's codes by family, the closed code sets
//! that are registries (`RuntimeErrorCode`, `GovernanceIdentityRefusal`,
//! `DeviceSelfCheckFailure`), and the codes and locations that several owning crates share
//! (`SharedCode`, `ContractLocation`, decision D3). Every entry is pending (B1 settles them).

crate::outcome_codes! {
    /// The codes the contract crate owns: the fallback code of each kind of third-party
    /// failure (model section 2.5) and the caught-panic link (section 2.4). Any crate emits
    /// them; a crate that recognises a foreign condition registers its own code and attaches
    /// the fallback as its `caused_by` link.
    pub enum ContractCode {
        ForeignOsError => "foreign_os_error": error / none,
        ForeignSqliteError => "foreign_sqlite_error": error / none,
        ForeignNemuError => "foreign_nemu_error": error / environment_fault,
        ForeignAdbError => "foreign_adb_error": error / environment_fault,
        ForeignMumuManagerError => "foreign_mumu_manager_error": error / environment_fault,
        ForeignVisionError => "foreign_vision_error": error / environment_fault,
        ForeignDataError => "foreign_data_error": error / none,
        ForeignHttpError => "foreign_http_error": error / none,
        ForeignOtherError => "foreign_other_error": error / none,
        PanicCaught => "panic_caught": warning / none,
        /// Workflow #378 A6a (model section 2.4): the watchdog's restart budget ran out and
        /// every start in its window ended in `runtime_restart_required`. Only the watchdog
        /// decides it; no in-process boundary emits it.
        PanicUnrecovered => "panic_unrecovered": fatal / none,
        // Workflow #378 A3 (ledger revision 3): a relayed spelling the embedded catalog does not
        // list; the record keeps the spelling as `raw_code` instead of inventing a code.
        OutcomeRelayUnregistered => "outcome_relay_unregistered": error / none,
    }
}

crate::outcome_codes! {
    /// The Runtime's closed wire error codes: a receipt's error projection carries one
    /// (`RuntimeErrorProjection.code`). Each travels as its registered spelling.
    #[derive(serde::Serialize, serde::Deserialize)]
    pub enum RuntimeErrorCode {
        #[serde(rename = "runtime_busy")]
        RuntimeBusy => "runtime_busy": error / none,
        #[serde(rename = "runtime_owner_mismatch")]
        RuntimeOwnerMismatch => "runtime_owner_mismatch": error / none,
        #[serde(rename = "invalid_request")]
        InvalidRequest => "invalid_request": error / none,
        #[serde(rename = "runtime_unavailable")]
        RuntimeUnavailable => "runtime_unavailable": error / none,
        /// Workflow #378 A6a (model section 2.3, M1a): the Runtime halted (was `runtime_fatal`).
        /// A latched host answers a later request with an error condition under it as the
        /// `caused_by` link; a fatal condition answers as itself.
        #[serde(rename = "runtime_halted")]
        RuntimeHalted => "runtime_halted": error / none,
        #[serde(rename = "owner_conflict")]
        OwnerConflict => "owner_conflict": error / none,
        #[serde(rename = "protocol_invalid")]
        ProtocolInvalid => "protocol_invalid": error / none,
        #[serde(rename = "instance_unknown")]
        InstanceUnknown => "instance_unknown": error / none,
        #[serde(rename = "lease_busy")]
        LeaseBusy => "lease_busy": error / none,
        #[serde(rename = "lease_cooldown")]
        LeaseCooldown => "lease_cooldown": error / none,
        #[serde(rename = "lease_expired")]
        LeaseExpired => "lease_expired": error / none,
        #[serde(rename = "lease_missing")]
        LeaseMissing => "lease_missing": error / none,
        #[serde(rename = "stale_owner_epoch")]
        StaleOwnerEpoch => "stale_owner_epoch": error / none,
        #[serde(rename = "lease_mismatch")]
        LeaseMismatch => "lease_mismatch": error / none,
        #[serde(rename = "queue_full")]
        QueueFull => "queue_full": error / none,
        #[serde(rename = "queue_expired")]
        QueueExpired => "queue_expired": error / none,
        #[serde(rename = "queue_missing")]
        QueueMissing => "queue_missing": error / none,
        #[serde(rename = "queue_connection_mismatch")]
        QueueConnectionMismatch => "queue_connection_mismatch": error / none,
        #[serde(rename = "transfer_not_safe")]
        TransferNotSafe => "transfer_not_safe": error / none,
        #[serde(rename = "instance_mismatch")]
        InstanceMismatch => "instance_mismatch": error / none,
        #[serde(rename = "holder_mismatch")]
        HolderMismatch => "holder_mismatch": error / none,
        #[serde(rename = "connection_mismatch")]
        ConnectionMismatch => "connection_mismatch": error / none,
        // `readonly_capability_invalid` is retired in 0.12.181 (Workflow #378, the coordinator's
        // ruling of 12-20): the host issues the read-only capture capability itself (before
        // 0.1.0), so no request brings one to refuse.
        #[serde(rename = "capture_failed")]
        CaptureFailed => "capture_failed": error / environment_fault,
        #[serde(rename = "recognition_failed")]
        RecognitionFailed => "recognition_failed": error / pack_logic_mismatch,
        #[serde(rename = "backend_open_failed")]
        BackendOpenFailed => "backend_open_failed": error / environment_fault,
        #[serde(rename = "backend_operation_failed")]
        BackendOperationFailed => "backend_operation_failed": error / environment_fault,
        #[serde(rename = "package_invalid")]
        PackageInvalid => "package_invalid": error / declaration_error,
        #[serde(rename = "evidence_export_failed")]
        EvidenceExportFailed => "evidence_export_failed": error / none,
        #[serde(rename = "ledger_failure")]
        LedgerFailure => "ledger_failure": error / none,
        #[serde(rename = "contained_task_deadline_exceeded")]
        ContainedTaskDeadlineExceeded => "contained_task_deadline_exceeded": error / budget_or_permission,
        #[serde(rename = "contained_task_busy")]
        ContainedTaskBusy => "contained_task_busy": error / none,
        #[serde(rename = "contained_task_cancelled")]
        ContainedTaskCancelled => "contained_task_cancelled": error / planned_stop,
        #[serde(rename = "contained_task_paused")]
        ContainedTaskPaused => "contained_task_paused": error / planned_stop,
    }
}

crate::outcome_codes! {
    /// Workflow #378 A4 (model section 7.2): what a receipt carries when its request did not
    /// fail. A receipt in state admitted, observed, queued or cancelled carries its state's info
    /// code; a completed receipt carries the success code of its request kind, one per kind
    /// ([`crate::RuntimeOperationKind::success_code`]). A denied or failed receipt carries its
    /// refusal or failure instead.
    pub enum ReceiptCode {
        RequestAdmitted => "request_admitted": info / none,
        RequestObserved => "request_observed": info / none,
        RequestQueued => "request_queued": info / none,
        RequestCancelled => "request_cancelled": info / none,
        HealthCompleted => "request_health_completed": success / none,
        // Workflow #434 LAB-6S4a: `request_install_transition_completed`,
        // `request_declare_governance_identity_completed` and
        // `request_record_approval_decision_completed` are retired in 0.12.63 with their kinds.
        StatusCompleted => "request_status_completed": success / none,
        ProjectInterfaceCompleted => "request_project_interface_completed": success / none,
        ProjectPolicyInputIdentityCompleted => "request_project_policy_input_identity_completed": success / none,
        MonitorStatusCompleted => "request_monitor_status_completed": success / none,
        RuntimeFactSnapshotCompleted => "request_runtime_fact_snapshot_completed": success / none,
        ConfigureMonitorCompleted => "request_configure_monitor_completed": success / none,
        ClearMonitorCompleted => "request_clear_monitor_completed": success / none,
        CancelContainedTaskCompleted => "request_cancel_contained_task_completed": success / none,
        RenewLeaseCompleted => "request_renew_lease_completed": success / none,
        ReleaseLeaseCompleted => "request_release_lease_completed": success / none,
        ObserveReadonlyCompleted => "request_observe_readonly_completed": success / none,
        RecognizeArtifactCompleted => "request_recognize_artifact_completed": success / none,
        RunContainedLabOperationCompleted => "request_run_contained_lab_operation_completed": success / none,
        CaptureSequenceCompleted => "request_capture_sequence_completed": success / none,
        SafeResetCompleted => "request_safe_reset_completed": success / none,
        ApplicationLifecycleCompleted => "request_application_lifecycle_completed": success / none,
        ControlEmulatorInstanceCompleted => "request_control_emulator_instance_completed": success / none,
        DiscoverInstancesCompleted => "request_discover_instances_completed": success / none,
        PauseSchedulingCompleted => "request_pause_scheduling_completed": success / none,
        ResumeSchedulingCompleted => "request_resume_scheduling_completed": success / none,
        SelfCheckInstanceCompleted => "request_self_check_instance_completed": success / none,
        RunContainedTaskCompleted => "request_run_contained_task_completed": success / none,
        InputCompleted => "request_input_completed": success / none,
        PublishFactCompleted => "request_publish_fact_completed": success / none,
        PublishFactsCompleted => "request_publish_facts_completed": success / none,
        QueryEventsCompleted => "request_query_events_completed": success / none,
        ReadMaterialCompleted => "request_read_material_completed": success / none,
        SubscribeEventsCompleted => "request_subscribe_events_completed": success / none,
        RegisterDiagnosticSignatureCompleted => "request_register_diagnostic_signature_completed": success / none,
        MatchDiagnosticSignaturesCompleted => "request_match_diagnostic_signatures_completed": success / none,
        RetireDiagnosticSignatureCompleted => "request_retire_diagnostic_signature_completed": success / none,
        DebugPackageCompleted => "request_debug_package_completed": success / none,
        ExportEvidenceCompleted => "request_export_evidence_completed": success / none,
        RecordAuthoringEventCompleted => "request_record_authoring_event_completed": success / none,
        RecordDebugEventCompleted => "request_record_debug_event_completed": success / none,
        ReleaseLabPinCompleted => "request_release_lab_pin_completed": success / none,
        RecordClientActionCompleted => "request_record_client_action_completed": success / none,
        // Workflow #513 A3 (0.12.137): the success codes of `StartAgentSession`,
        // `ResumeAgentSession`, `AgentSessionStatus` and `RecordAgentResponse` are retired with
        // the four request kinds.
        PrepareStrategicReportCompleted => "request_prepare_strategic_report_completed": success / none,
        ProjectPolicyForwardCompleted => "request_project_policy_forward_completed": success / none,
        AssessPredictiveMaintenanceCompleted => "request_assess_predictive_maintenance_completed": success / none,
        CompileProposalCompleted => "request_compile_proposal_completed": success / none,
        PromoteProposalCompleted => "request_promote_proposal_completed": success / none,
        ApplyResourceTargetsCompleted => "request_apply_resource_targets_completed": success / none,
        ResourceTargetViewCompleted => "request_resource_target_view_completed": success / none,
        ConfigureSettingsCompleted => "request_configure_settings_completed": success / none,
        // Workflow #389 MCP-4 (register W2).
        InstanceFactSnapshotCompleted => "request_instance_fact_snapshot_completed": success / none,
        // Workflow #389 U-2 (register W11: the success code comes with the behaviour).
        BindChannelCompleted => "request_bind_channel_completed": success / none,
        // Workflow #390 DRILL-1: a ladder drill was admitted and queued.
        DrillRecoveryLadderCompleted => "request_drill_recovery_ladder_completed": success / none,
        // Workflow #432 AGT-1b: a test wake was queued for the worker.
        AgentWakeTestCompleted => "request_agent_wake_test_completed": success / none,
        // Workflow #385 P-m (register §1.61 W15).
        PerformanceStatusCompleted => "request_performance_status_completed": success / none,
        // Workflow #384 D2-S5 (register §1.68).
        FactRefreshStatusCompleted => "request_fact_refresh_status_completed": success / none,
        // Workflow #386 SR-6b, MCP-19a (register §1.143).
        ScheduleExplanationCompleted => "request_schedule_explanation_completed": success / none,
        // Workflow #421 INST-2 (#421 deploy design §4): the Runtime's report of its own start.
        StartReportCompleted => "request_start_report_completed": success / none,
        // Workflow #429 R-7a (register §1.233): the player hold's two kinds; R-7b first answers
        // completed.
        AcquirePlayerHoldCompleted => "request_acquire_player_hold_completed": success / none,
        ReleasePlayerHoldCompleted => "request_release_player_hold_completed": success / none,
        // Workflow #429 R-12 (register §1.264): the routine summary's read first answers
        // completed.
        RoutineSummaryCompleted => "request_routine_summary_completed": success / none,
        // Workflow #429 R-6 (register §1.302): a stop first answers completed.
        StopInstanceRunCompleted => "request_stop_instance_run_completed": success / none,
        // Workflow #429 R-8 (register §1.308): the pack schedule's edit and its read first
        // answer completed.
        EditPackScheduleCompleted => "request_edit_pack_schedule_completed": success / none,
        PackScheduleViewCompleted => "request_pack_schedule_view_completed": success / none,
        // Workflow #463 V3 (register §1.383): the goal page's read and its one-value edit.
        GoalViewCompleted => "request_goal_view_completed": success / none,
        EditGoalCompleted => "request_edit_goal_completed": success / none,
        // Workflow #455 RR4b-1 (register §1.557): the goal page in pages.
        GoalPageViewCompleted => "request_goal_page_view_completed": success / none,
        // Workflow #513 B1-1a: a change of one instance's configuration entry, assessed (a dry
        // run) or applied.
        ApplyInstanceChangeCompleted => "request_apply_instance_change_completed": success / none,
        // Workflow #392 (`runtime-client` 22): how the frame gate judges a frame of a size.
        DisplayRuleViewCompleted => "request_display_rule_view_completed": success / none,
        // POOL-VIEW (`runtime-client` 23): an application's pools read now.
        PoolViewCompleted => "request_pool_view_completed": success / none,
        // Workflow #515 FOCUS-READ (`runtime-client` 31): what is in front of an instance's device
        // now.
        ForegroundViewCompleted => "request_foreground_view_completed": success / none,
        // Workflow #468 S4b (`runtime-client` 32): one page of a window's runs, read by the
        // ledger's run index.
        QueryRunsCompleted => "request_query_runs_completed": success / none,
        // Realtime S2 (`runtime-client` 33): a takeover's realtime state.
        RealtimeControlCompleted => "request_realtime_control_completed": success / none,
        // The console's live view, S2 (since 0.12.182; `runtime-client` 34, whose four requests S0
        // gave the shapes): a view opened, renewed, closed and read.
        OpenLiveViewCompleted => "request_open_live_view_completed": success / none,
        RenewLiveViewCompleted => "request_renew_live_view_completed": success / none,
        CloseLiveViewCompleted => "request_close_live_view_completed": success / none,
        LiveViewStatusCompleted => "request_live_view_status_completed": success / none,
        LiveViewControlCompleted => "request_live_view_control_completed": success / none,
        // A pause lifted by hand (since 0.12.183; `runtime-client` 36).
        LiftTaskPauseCompleted => "request_lift_task_pause_completed": success / none,
        // Workflow #285 (since 0.12.206; `runtime-client` 56): a ledger hold made, let go or taken in,
        // and the holds read.
        LedgerHoldCompleted => "request_ledger_hold_completed": success / none,
        LedgerHoldViewCompleted => "request_ledger_hold_view_completed": success / none,
        // Workflow #285 (since 0.12.206; `runtime-client` 58): what was reclaimed of some runs' records.
        ReclaimedRunsCompleted => "request_reclaimed_runs_completed": success / none,
    }
}

crate::outcome_codes! {
    /// Why the Runtime refused a governance identity card (Workflow #318 cfg4): the
    /// `governance.identity_declared` verdict carries it. Workflow #434 LAB-6S4a (0.12.63): no
    /// card is declared any more, so nothing raises these; they stay for the records written
    /// before.
    #[derive(serde::Serialize, serde::Deserialize)]
    pub enum GovernanceIdentityRefusal {
        #[serde(rename = "governance_client_not_allowed")]
        ClientNotAllowed => "governance_client_not_allowed": error / none,
        #[serde(rename = "governance_instance_unknown")]
        InstanceUnknown => "governance_instance_unknown": error / none,
        #[serde(rename = "governance_identity_already_declared")]
        AlreadyDeclared => "governance_identity_already_declared": error / none,
    }
}

crate::outcome_codes! {
    /// Why a `device.self_check` failed: the entry's open (its status or connection) or, the open
    /// having passed, the entry's own check.
    #[derive(serde::Serialize, serde::Deserialize)]
    pub enum DeviceSelfCheckFailure {
        #[serde(rename = "input_backend_open_failed")]
        InputBackendOpenFailed => "input_backend_open_failed": error / environment_fault,
        #[serde(rename = "capture_backend_open_failed")]
        CaptureBackendOpenFailed => "capture_backend_open_failed": error / environment_fault,
        #[serde(rename = "paired_backend_open_failed")]
        PairedBackendOpenFailed => "paired_backend_open_failed": error / environment_fault,
        #[serde(rename = "input_check_failed")]
        InputCheckFailed => "input_check_failed": error / environment_fault,
        #[serde(rename = "capture_check_failed")]
        CaptureCheckFailed => "capture_check_failed": error / environment_fault,
    }
}

crate::outcome_codes! {
    /// The diagnostic codes that only a ledger diagnostic record names (`DiagnosticCode`,
    /// brief-a2a.md D4). The other `DiagnosticCode` variants map onto `RuntimeErrorCode` and
    /// `SharedCode` entries.
    pub enum DiagnosticEventCode {
        ProviderStartupFailed => "provider_startup_failed": error / environment_fault,
        RuntimeDiagnostic => "runtime_diagnostic": error / none,
        LeaseFencingDenied => "lease_fencing_denied": error / none,
        LeaseQueueCancelled => "lease_queue_cancelled": error / none,
        LeaseQueueDisconnected => "lease_queue_disconnected": error / none,
        ArtifactExportFailed => "artifact_export_failed": error / none,
        ArtifactPinnedFrameMissing => "artifact_pinned_frame_missing": error / none,
        InputFailed => "input_failed": error / environment_fault,
        ApplicationFailed => "application_failed": error / environment_fault,
        CommandRejected => "command_rejected": error / none,
        PolicyRejected => "policy_rejected": error / none,
        CatalogTransitionFailed => "catalog_transition_failed": error / none,
        ReleaseTransitionFailed => "release_transition_failed": error / none,
    }
}

crate::outcome_codes! {
    /// Codes that two or more owning crates emit with one meaning (brief-a2a.md D3): registered
    /// once, here. The owners' other emission sites switch to these constants when their A2 part
    /// converts them.
    pub enum SharedCode {
        /// Error. An instance worker panicked again before it finished one payload after its
        /// rebuild (spec §7); the Runtime is marked fatal and actingd exits with it. Workflow
        /// #378 A6a: the runtime host emits it and the watchdog reads it from a start's terminal
        /// outcome (`panic_unrecovered`), so it is the contract's (it was the runtime host's).
        RuntimeRestartRequired => "runtime_restart_required": error / none,
        // Workflow #513 A3 (0.12.137): `agent_dispatcher_config_invalid` is retired with the
        // `agent_dispatcher` section (`actingd-config` revision 46).
        AgentResponseSessionMismatch => "agent_response_session_mismatch": error / none,
        AgentSessionNotActive => "agent_session_not_active": error / none,
        ApplicationBackendOperationFailed => "application_backend_operation_failed": error / environment_fault,
        ApplicationEffectRequiresAssignedApplication => "application_effect_requires_assigned_application": error / declaration_error,
        ApprovalDecisionInvalid => "approval_decision_invalid": error / none,
        ApprovalProjectionOrderInvalid => "approval_projection_order_invalid": error / none,
        ApprovalProjectionOriginInvalid => "approval_projection_origin_invalid": error / none,
        ApprovalProjectionPayloadMismatch => "approval_projection_payload_mismatch": error / none,
        ApprovalProjectionRecordInvalid => "approval_projection_record_invalid": error / none,
        ApprovalTargetIdentityConflict => "approval_target_identity_conflict": error / none,
        ArtifactObjectKeyMissing => "artifact_object_key_missing": error / none,
        ArtifactReadFailed => "artifact_read_failed": error / none,
        ArtifactReadRangeInvalid => "artifact_read_range_invalid": error / none,
        ArtifactReferenceInvalid => "artifact_reference_invalid": error / none,
        ArtifactVerifyFailed => "artifact_verify_failed": error / none,
        ArtifactWriteFailed => "artifact_write_failed": error / none,
        CapacityAdmissionRefused => "capacity_admission_refused": error / none,
        CapacityOwnerMissing => "capacity_owner_missing": error / none,
        CaptureBackendOperationFailed => "capture_backend_operation_failed": error / environment_fault,
        CaptureFrameInvalid => "capture_frame_invalid": error / environment_fault,
        CaptureSummaryBoundExceeded => "capture_summary_bound_exceeded": error / none,
        CaptureSummaryCountOverflow => "capture_summary_count_overflow": error / none,
        CaptureSummaryFrameConflict => "capture_summary_frame_conflict": error / none,
        CaptureSummaryPinConflict => "capture_summary_pin_conflict": error / none,
        ClientActionInvalid => "client_action_invalid": error / none,
        // Workflow #389 MCP-11, ruling Q6: actingd's two configuration refusals, which actingctl
        // `packs` / `ac_packs` emit with the same meaning.
        ConfigDecodeFailed => "config_decode_failed": error / none,
        ConfigReadFailed => "config_read_failed": error / none,
        ConsecutiveUnchangedThresholdReached => "consecutive_unchanged_threshold_reached": info / none,
        /// Error (#411 A45). An entry check was asked of a package that declares no entry page
        /// it can check (an application entry, `any`, R24): the kernel's gate and navigation
        /// entry checks and the runtime host's navigated entry gate and prerequisite gate.
        ContainedTaskEntryPagesMissing => "contained_task_entry_pages_missing": error / declaration_error,
        ContainedTaskGuardEvaluationFailed => "contained_task_guard_evaluation_failed": error / pack_logic_mismatch,
        ContainedTaskHomeEntryNotMatched => "contained_task_home_entry_not_matched": error / pack_logic_mismatch,
        ContainedTaskHomeRecoveryPackageIncompatible => "contained_task_home_recovery_package_incompatible": error / declaration_error,
        ContainedTaskOcrFieldsUnresolved => "contained_task_ocr_fields_unresolved": error / pack_logic_mismatch,
        ContainedTaskPageUnknown => "contained_task_page_unknown": error / pack_logic_mismatch,
        ContainedTaskPostAdmissionOcrFailed => "contained_task_post_admission_ocr_failed": error / pack_logic_mismatch,
        ContainedTaskPrerequisiteIncompatible => "contained_task_prerequisite_incompatible": error / declaration_error,
        ContainedTaskPrerequisiteStepLimit => "contained_task_prerequisite_step_limit": error / pack_logic_mismatch,
        ContainedTaskRecognitionFailed => "contained_task_recognition_failed": error / pack_logic_mismatch,
        ContainedTaskStateInvalid => "contained_task_state_invalid": error / none,
        CurrentPageUnknown => "current_page_unknown": error / pack_logic_mismatch,
        DanglingReference => "dangling_reference": error / none,
        DocumentTooLarge => "document_too_large": error / none,
        DuplicateId => "duplicate_id": error / none,
        DuplicateKey => "duplicate_key": error / none,
        EffectiveConfigurationTooLarge => "effective_configuration_too_large": error / none,
        EventIssuerFailed => "event_issuer_failed": error / none,
        EvidenceCaptureSummaryConflict => "evidence_capture_summary_conflict": error / none,
        EvidenceCaptureSummaryDuplicate => "evidence_capture_summary_duplicate": error / none,
        EvidenceCaptureSummaryInvalid => "evidence_capture_summary_invalid": error / none,
        EvidenceCaptureSummaryMissing => "evidence_capture_summary_missing": error / none,
        EvidenceCaptureSummaryNotReady => "evidence_capture_summary_not_ready": error / none,
        ExecutionBackendRegistryIncomplete => "execution_backend_registry_incomplete": error / none,
        FactInvalidationIdentityConflict => "fact_invalidation_identity_conflict": error / none,
        FactInvalidationSourceMismatch => "fact_invalidation_source_mismatch": error / none,
        FactInvalidationTargetMismatch => "fact_invalidation_target_mismatch": error / none,
        FactTombstoneProjectionMissing => "fact_tombstone_projection_missing": error / none,
        FactTombstoneProjectionSourceMismatch => "fact_tombstone_projection_source_mismatch": error / none,
        FrameMemoryAccountingInvalid => "frame_memory_accounting_invalid": error / none,
        FrameMemoryBudgetSourceFailed => "frame_memory_budget_source_failed": error / none,
        FrameMemoryOwnerMissingOrMismatched => "frame_memory_owner_missing_or_mismatched": error / none,
        FrameWorkspaceUnavailable => "frame_workspace_unavailable": error / none,
        InputBackendOperationFailed => "input_backend_operation_failed": error / environment_fault,
        InstallSelectionUnavailable => "install_selection_unavailable": error / none,
        InstanceDiscoveryUnavailable => "instance_discovery_unavailable": error / environment_fault,
        InvalidArguments => "invalid_arguments": error / none,
        InvalidArtifactReference => "invalid_artifact_reference": error / none,
        InvalidArtifactTimestamp => "invalid_artifact_timestamp": error / none,
        InvalidCapacitySample => "invalid_capacity_sample": error / none,
        InvalidCapacityThresholds => "invalid_capacity_thresholds": error / none,
        InvalidCapturePolicy => "invalid_capture_policy": error / none,
        InvalidGovernanceIdentityCard => "invalid_governance_identity_card": error / none,
        // Workflow #434 LAB-6S4a: `invalid_governance_origin` is retired in 0.12.63 with the
        // host's check of the identity card, which alone emitted it.
        InvalidInstanceAlias => "invalid_instance_alias": error / none,
        InvalidJson => "invalid_json": error / none,
        InvalidLabPinReleaseTarget => "invalid_lab_pin_release_target": error / none,
        InvalidMaterialReadLimit => "invalid_material_read_limit": error / none,
        InvalidRuntimeEventQuerySnapshot => "invalid_runtime_event_query_snapshot": error / none,
        InvalidRuntimeFactSnapshot => "invalid_runtime_fact_snapshot": error / none,
        InvalidTimestamp => "invalid_timestamp": error / none,
        LabArrivalTimeout => "lab_arrival_timeout": error / budget_or_permission,
        /// Error. A Lab operation's element selection names one of the package's recognition
        /// target ids where the element id of an observation belongs (keys
        /// `expected_target_type`, `received_target_type`; #411 A37). The Runtime refuses it at
        /// selection and actinglab answers it.
        LabTargetTypeMismatch => "lab_target_type_mismatch": error / none,
        LeaseQueueConnectionMismatch => "lease_queue_connection_mismatch": error / none,
        LeaseQueueExpired => "lease_queue_expired": error / none,
        LedgerMigrationRequired => "ledger_migration_required": error / none,
        LimitExceeded => "limit_exceeded": error / none,
        MaterialReadBudgetExceeded => "material_read_budget_exceeded": error / none,
        MaterialReadDeadlineOverflow => "material_read_deadline_overflow": error / none,
        MaterialReadLengthOverflow => "material_read_length_overflow": error / none,
        MaterialReadReferenceChanged => "material_read_reference_changed": error / none,
        MaterialReadReplyLimit => "material_read_reply_limit": error / none,
        MaterialReadVerificationMismatch => "material_read_verification_mismatch": error / none,
        MaxStepsReached => "max_steps_reached": info / none,
        MissingRequiredField => "missing_required_field": error / none,
        NavigationArrivalFailed => "navigation_arrival_failed": error / pack_logic_mismatch,
        NavigationDestructiveOverlap => "navigation_destructive_overlap": error / declaration_error,
        NavigationPageDrift => "navigation_page_drift": error / pack_logic_mismatch,
        NavigationTargetNotVisible => "navigation_target_not_visible": error / pack_logic_mismatch,
        NemuInputFrameRequired => "nemu_input_frame_required": error / none,
        NotImplemented => "not_implemented": error / none,
        // OCR-CONF (R-11): the kernel fails a fields task with it, the client reads it as a
        // fields-failure terminal.
        OcrFieldLowConfidence => "ocr_field_low_confidence": error / pack_logic_mismatch,
        OcrFieldsDeclarationInvalid => "ocr_fields_declaration_invalid": error / declaration_error,
        OcrFieldsDeclarationMissing => "ocr_fields_declaration_missing": error / declaration_error,
        OcrFieldsDictionaryLimitExceeded => "ocr_fields_dictionary_limit_exceeded": error / declaration_error,
        OcrFieldsDictionaryReferenceInvalid => "ocr_fields_dictionary_reference_invalid": error / declaration_error,
        OcrFieldsOutcomeInvalid => "ocr_fields_outcome_invalid": error / declaration_error,
        OfflineFixtureMissing => "offline_fixture_missing": error / none,
        // Workflow #378 A8b: actingctl codes (#389 MCP-14) and actingledger codes both look up
        // the catalog this build embeds, so the two refusals of a lookup moved here from
        // actingctl's registry.
        OutcomeCatalogUnreadable => "outcome_catalog_unreadable": error / none,
        OutcomeCodeUnknown => "outcome_code_unknown": error / none,
        OutcomeProjectionNotReady => "outcome_projection_not_ready": error / none,
        OwnerCompactionUnrecoverable => "owner_compaction_unrecoverable": error / none,
        OwnerSeekFailed => "owner_seek_failed": error / none,
        // `package_read_failed` and `package_reference_invalid` are retired in 0.12.181 (Workflow
        // #378, the coordinator's ruling of 12-20): Workflow #336 PKG-S1 (packages read by path,
        // before 0.12.0) took away their last emitters.
        PerformanceProcessCountOverflow => "performance_process_count_overflow": error / none,
        PerformanceSampleTimeInvalid => "performance_sample_time_invalid": error / none,
        PlanningResultEncodeFailed => "planning_result_encode_failed": error / none,
        PolicyCatalogApprovalInvalid => "policy_catalog_approval_invalid": error / none,
        PolicyCatalogCompileFailed => "policy_catalog_compile_failed": error / none,
        PolicyCatalogUnavailable => "policy_catalog_unavailable": error / none,
        PolicyDetectionBudgetMissing => "policy_detection_budget_missing": error / none,
        PolicyDetectionBudgetUnexpected => "policy_detection_budget_unexpected": error / none,
        PolicyPlanningCheckpointAhead => "policy_planning_checkpoint_ahead": error / none,
        PolicyPlanningSignalIdentityConflict => "policy_planning_signal_identity_conflict": error / none,
        PolicyReasonChainMissing => "policy_reason_chain_missing": error / none,
        PolicyRecoveryQueryMismatch => "policy_recovery_query_mismatch": error / none,
        PolicySettlementInterrupted => "policy_settlement_interrupted": error / none,
        PrerequisiteIdInvalid => "prerequisite_id_invalid": error / declaration_error,
        PrerequisiteSelf => "prerequisite_self": error / declaration_error,
        PriorityOffsetInvalid => "priority_offset_invalid": error / none,
        ProcedureManifestEntryMissing => "procedure_manifest_entry_missing": error / none,
        ProjectDecisionCursorInvalid => "project_decision_cursor_invalid": error / none,
        ProjectDecisionPageInvalid => "project_decision_page_invalid": error / none,
        ProjectInterfaceResponseTooLarge => "project_interface_response_too_large": error / none,
        ProposalInvalid => "proposal_invalid": error / none,
        RecordApplicationIndeterminate => "record_application_indeterminate": error / none,
        RecordLockFailed => "record_lock_failed": error / none,
        RecordSessionNotActive => "record_session_not_active": error / none,
        RecordStepNotFound => "record_step_not_found": error / none,
        ReleaseBoundaryMigrationMissing => "release_boundary_migration_missing": error / none,
        ResourceDeclarationInvalid => "resource_declaration_invalid": error / declaration_error,
        ResourceTargetsDocumentInvalid => "resource_targets_document_invalid": error / none,
        RuntimeDebugEventInvalid => "runtime_debug_event_invalid": error / none,
        RuntimeEventQueryResponseTooLarge => "runtime_event_query_response_too_large": error / none,
        RuntimeFactLedgerPositionInvalid => "runtime_fact_ledger_position_invalid": error / none,
        RuntimeFactReplayFailed => "runtime_fact_replay_failed": error / none,
        RuntimeFactSnapshotPayloadTooLarge => "runtime_fact_snapshot_payload_too_large": error / none,
        RuntimeIdentifierIssueFailed => "runtime_identifier_issue_failed": error / none,
        RuntimeInfoInvalid => "runtime_info_invalid": error / none,
        RuntimeLabArtifactEventDuplicate => "runtime_lab_artifact_event_duplicate": error / none,
        RuntimeLabArtifactHashMismatch => "runtime_lab_artifact_hash_mismatch": error / none,
        RuntimeNotRunning => "runtime_not_running": error / none,
        ScheduledContainedTaskNotClientCancellable => "scheduled_contained_task_not_client_cancellable": error / none,
        ScheduledRecoveryDraftInvalid => "scheduled_recovery_draft_invalid": error / none,
        SemanticActionRequiresDestructiveOptIn => "semantic_action_requires_destructive_opt_in": error / declaration_error,
        SerializationFailed => "serialization_failed": error / none,
        SignatureReplayIncomplete => "signature_replay_incomplete": error / none,
        // ROUT-L RL-1a (`contracts/standard-pack-schedule.md`): a package of a game root's bundle
        // is neither maintenance-role, named by a rule of its `schedule.json`, nor held, so it is
        // not scheduled; the rest of the game is (keys `game`, `package_id`). The policy
        // composer finds it; the Runtime and the resource tools report it.
        StandardPackPackageUnclassified => "standard_pack_package_unclassified": warning / declaration_error,
        // SS-2 (register §1.222; Alice's ruling 104 point 1): a game root's composed rules use
        // more distinct priority values than the two tiers, maintenance and business (keys
        // `game`, `count` the values, `limit_count` 2). The root is composed as before. The
        // policy composer finds it; the resource tools report it.
        StandardPackPriorityTiersExceeded => "standard_pack_priority_tiers_exceeded": warning / declaration_error,
        // SS-2b (register §1.225; Alice's ruling 116): a rule the composer judges by net benefit
        // (its package is not maintenance-role) declares no value: no `produces` or `consumes`
        // entry, or a pool it touches with neither a valuation nor the pending marker (keys
        // `game`, `task_id` the rule; optional `pool_id`). Its candidates are not dispatched
        // until it does. The policy composer finds it; the resource tools report it.
        StandardPackBenefitUndeclared => "standard_pack_benefit_undeclared": warning / declaration_error,
        // SS-2c (register §1.227): a game whose composed rules use exactly two priority values
        // has a rule whose tier by declaration disagrees with its value: a rule that declares
        // itself maintenance carries the lower value, or a judged rule (no declaration, its
        // package not maintenance-role) the higher (keys `game`, `task_id` the rule). A hint
        // only; the root is composed as before. The policy composer finds it; the resource tools
        // report it.
        StandardPackPriorityTierMismatch => "standard_pack_priority_tier_mismatch": warning / declaration_error,
        // SS-4 (register §1.231; plan `rd-1029/plan-state-driven.md`, the notes on removing the
        // counts): a rule writes no daily bound (`loop_budget.daily_limit`) and its
        // `on_failure.escalation_threshold` is above 10, so a run that keeps failing is retried
        // that many times before the pair is paused (keys `game`, `task_id` the rule, `count` the
        // threshold written, `limit_count` 10). A hint only; the root is composed as before. The
        // policy composer finds it; the resource tools report it.
        StandardPackEscalationThresholdHigh => "standard_pack_escalation_threshold_high": warning / declaration_error,
        // #428 SCHED-C1c (register §1.299; contracts/standard-pack-schedule.md, "A redundant
        // trigger"): a judged rule consumes a pool that writes both lines and a declared valuation
        // block, and its trigger still requires, through `all`, the pool's reading at least its
        // capacity fact less a margin, which the capped spending order already does (keys `game`,
        // `task_id` the rule, `pool_id` the file's pool). A hint only; the root is composed as
        // before. The policy composer finds it; the resource tools report it.
        StandardPackLineTriggerRedundant => "standard_pack_line_trigger_redundant": warning / declaration_error,
        // Workflow #455 G-R2s (register §1.369; contracts/standard-pack-schedule.md, "The
        // irreversible mark"): the declaration of a package a game root's bundle registers could
        // not be read, so every composed task of that game counts as able to do something
        // irreversible until it reads (keys `game`, `package_id`). The policy composer finds
        // it; the Runtime's workbench records it once and the resource tools report it.
        StandardPackPackageUnreadable => "standard_pack_package_unreadable": warning / declaration_error,
        // Workflow #477 PC-1 (register §1.438; contracts/pack-catalog.md): a game root without
        // `pack-catalog.json`, a note of `standard-pack check` (keys `game`, `path`); not a
        // defect, a root's declaration being written over time.
        StandardPackCatalogAbsent => "standard_pack_catalog_absent": info / none,
        // PC-1: how many packages of a game root's `bundle.json` its `pack-catalog.json` lists no
        // entry for, a note of `standard-pack check` (keys `game`, `path`, `count`); the list is
        // the answer's.
        StandardPackCatalogCoverage => "standard_pack_catalog_coverage": info / none,
        // PC-1: a defect of the display part of a game root's `pack-catalog.json` (keys `game`,
        // `path`, `standard_pack_problem`, `json_pointer`); the package shows with its id and
        // everything runs. `packs`, `standard-pack check` and `standard-pack catalog` report it.
        StandardPackCatalogDisplayInvalid => "standard_pack_catalog_display_invalid": warning / declaration_error,
        // PC-1 fix round 1: `standard-pack catalog` left out of the file it writes something the
        // root no longer declares (keys `game`, `path`, `standard_pack_problem`
        // `package_not_listed` for an entry or `catalog_pool_undeclared` for a pool, `json_pointer`
        // in the existing file, `package_id`; `pool_id` for a pool); the answer's `removed` or
        // `dropped` lists it too.
        StandardPackCatalogLeftOut => "standard_pack_catalog_left_out": warning / declaration_error,
        // PC-1: a pool a package consumes or produces that one of the two files lacks: a rule of
        // the package in `schedule.json` names it and the package's entry does not list it, or
        // the reverse (keys `game`, `package_id`, `pool_id`, `catalog_side`,
        // `catalog_difference`; `task_id` the rule when one names it).
        StandardPackCatalogScheduleDiffers => "standard_pack_catalog_schedule_differs": warning / declaration_error,
        // PC-1: `standard-pack catalog` refuses a root that lies inside an installation (keys
        // `path`, `install_root`): an installed root takes the file through the build and
        // `place`.
        StandardPackCatalogRootRefused => "standard_pack_catalog_root_refused": error / none,
        // PC-1: `standard-pack catalog` could not write `pack-catalog.json` (key `path`); the OS
        // error is the cause, and the file in place is as it was.
        StandardPackCatalogWriteFailed => "standard_pack_catalog_write_failed": error / none,
        // Workflow #477 PC-2 (register §1.462): `standard-pack catalog` refuses a package its
        // `refresh` names, before anything is written (keys `game`, `package_id`,
        // `catalog_refresh_problem`: the registry does not hold it, or it is named twice).
        StandardPackCatalogRefreshRefused => "standard_pack_catalog_refresh_refused": error / none,
        // PC-2: `standard-pack catalog` refuses the display file its line gives, before anything is
        // written (keys `game`, `path` the file, `standard_pack_problem` the catalog's own word,
        // `json_pointer` in that file).
        StandardPackCatalogDisplayRefused => "standard_pack_catalog_display_refused": error / none,
        // PC-1: a game root still holds `ui.json`, which no program reads any more; its content
        // belongs in the display part of `pack-catalog.json` (keys `game`, `path`).
        StandardPackUiRetired => "standard_pack_ui_retired": warning / declaration_error,
        // Workflow #373 NAV-6: a standard-pack root file breaks its shape, a limit or a
        // reference (keys `game`, `path`, `standard_pack_problem`, `json_pointer`). The Runtime's
        // root reader and check-config report it; the resource tools share the same check.
        StandardPackRootInvalid => "standard_pack_root_invalid": error / declaration_error,
        // Workflow #506 S4 (register §1.572): a rule of a game root's `schedule.json` (held or
        // not) does not opt in to the schedule values of its dispatch (`dispatch_parameters`) while
        // its package's entry task presses a dialog's maximum (keys `game`, `path`, `json_pointer`
        // the rule, `task_id` the rule, `package_id` its package, `pack_operation_id` the step):
        // every scheduled run of it would be refused before it touches the device.
        // `standard-pack check` warns, the workbench records it once per rule at activation.
        StandardPackRuleMaximumNotOptedIn => "standard_pack_rule_maximum_not_opted_in": warning / declaration_error,
        // STOP-LINT: a rule of a game root's `schedule.json` (held or not) that nothing of its own
        // bounds (no clock, edge, reading or projection in its trigger through `all`, no
        // `reserves`, no `daily_limit` or `window_iteration_limit`, a stop that reads no reading)
        // does not stop on, nor handle in its trigger, an end of its package on which a run did
        // nothing (keys `game`, `path`, `json_pointer` the rule's `feedback_stop`, `task_id` the
        // rule, `package_id` its package, `outcome_key` the end): only its cooldown keeps it from
        // running again and again. `standard-pack check` and `package bundle --schedule` warn, the
        // workbench records it once per rule and end at activation.
        StandardPackRuleEndNotStopped => "standard_pack_rule_end_not_stopped": warning / declaration_error,
        // TIME-LINT (the owner's direction: goal-driven, a time is a trigger that is given; the
        // coordinator's ruling of 12-20): a `clock` of a rule's `trigger` in a game root's
        // `schedule.json` (held or not; through `all` and `any`, under no `not`) is an `interval`
        // or an `at`, or a daily, weekly or monthly minute no `reset` event of the file gives on
        // the same clock source (keys `game`, `path`, `json_pointer` the clock's `schedule`,
        // `task_id` the rule). `standard-pack check` and `package bundle --schedule` warn, the
        // workbench records it once per rule at activation; the rule is dispatched as before.
        StandardPackRuleClockFixed => "standard_pack_rule_clock_fixed": warning / declaration_error,
        // PROFILE-LINT (the coordinator's ruling of 12-20): rules of a game root's `schedule.json`
        // (held or not) belong to a server for which the file declares no activity profile (keys
        // `game`, `path`, `json_pointer` `/activity`, `server`, `count` its rules): an instance of
        // that server waits `activity_profile_missing` at every candidate and is never
        // dispatched. `standard-pack check` and `package bundle --schedule` warn, the workbench
        // records it once per server at activation.
        StandardPackActivityProfileMissing => "standard_pack_activity_profile_missing": warning / declaration_error,
        // The coordinator's rulings of 12-26 on the unknown screen, item 30 (since 0.12.187): a
        // package of a game root whose `interrupts.json` writes `unknown_screen` leads to the home
        // page by its place there (its server's `startup` or `return_home` package in `bundle.json`,
        // or a step of the recovery chain of `navigation.json`), and its control's `timeout_ms` is
        // shorter than one press on a screen no page is recognised on may take on an iOS handset
        // (keys `game`, `package_id`, `server`, `timeout_ms`, `required_ms` that time). A warning of
        // `standard-pack check` alone: the root is checked as before.
        StandardPackUnknownScreenTimeShort => "standard_pack_unknown_screen_time_short": warning / declaration_error,
        // The coordinator's rulings of 12-26 on the unknown screen, items 37 and 52 (since 0.12.188):
        // the `max_ms` of the `unknown_screen` of a game root's `interrupts.json` leaves a run on an iOS
        // handset no room to read a screen that does not stand still even once (keys `game`,
        // `package_id` the feature package whose text target the time is counted with, `server` its
        // server, `limit_ms` the `max_ms`, `required_ms` the time such a run needs). A warning of
        // `standard-pack check` alone: the root is checked as before.
        StandardPackUnknownScreenMovingShort => "standard_pack_unknown_screen_moving_short": warning / declaration_error,
        // Workflow #522 BOOK-B6 (the coordinator's rulings of 12-20; since 0.12.190): a package of a
        // game root books a key (`resource_bookings`) that neither a reading mark of its own nor one
        // of its server's recognition maintenance package in `bundle.json` reads (keys `game`,
        // `package_id`, `server`, `fact_key`, `json_pointer` the first booking of the key in the
        // package's entry task): once the key's book stops, nothing the scheduler runs for it reads
        // the key again. `standard-pack check` and `package bundle --schedule` warn, nothing is
        // refused.
        StandardPackBookingKeyUnread => "standard_pack_booking_key_unread": warning / declaration_error,
        // BOOK-B6 (since 0.12.190): a rule of a game root's `schedule.json`, held or not, writes for
        // one run another whole amount of a pool than its package books of the pool's key once per
        // run, on the same side (keys `game`, `path`, `json_pointer` the effect's `amount`, in
        // `pack-catalog.json` where the rule takes its business part from it, `task_id` the rule,
        // `package_id` its package, `pool_id`, `fact_key`, `booked_amount`, `effect_amount`).
        // `standard-pack check` and `package bundle --schedule` warn, nothing is refused.
        StandardPackBookingAmountDiffers => "standard_pack_booking_amount_differs": warning / declaration_error,
        // Workflow #522 BOOK-B6 (since 0.12.202): this booking cannot count its package's turns
        // even on a policy dispatch limited to one (keys `game`, `package_id`, `server`, `fact_key`,
        // `json_pointer` the booking's `per` in the entry task). Once per declaration in
        // `standard-pack check` and `package bundle --schedule`; neither refuses the package.
        StandardPackBookingTurnsUncounted => "standard_pack_booking_turns_uncounted": warning / declaration_error,
        // #503 SPC-1 (register §1.567): a member of a game root's `schedule.json` (a rule's
        // `trigger` or `feedback_stop`, a pool's `observation`, an activity goal's `metric`)
        // names an outcome key of a rule (held or not) that the rule's package does not declare
        // in its entry task's `scheduling_outcome` (keys `game`, `path`, `json_pointer` the key's
        // member, `task_id` the rule, `package_id` its package, `outcome_key`). `standard-pack
        // check`, `package bundle --schedule` and `standard-pack adopt` fail, the installer's
        // `place` refuses the bundle (its cause), the workbench records it once per rule at
        // activation and activates.
        StandardPackRuleOutcomeUndeclared => "standard_pack_rule_outcome_undeclared": error / declaration_error,
        // Workflow #482 K1-C: a rule's `feedback_stop` in a game root's `schedule.json` (held or
        // not, under `not` or not) names an uncertain end of a rule, a key its package's mapping
        // declares `"uncertain": true` (keys `game`, `path`, `json_pointer` the key's member,
        // `task_id` the rule whose end it names, `package_id` its package, `outcome_key`).
        // `standard-pack check`, `package bundle --schedule` and `standard-pack adopt` fail, the
        // installer's `place` refuses the bundle (its cause).
        StandardPackRuleStopUncertain => "standard_pack_rule_stop_uncertain": error / declaration_error,
        // Workflow #357 DB-1 (M-357a v1.1 §2.3, §6.1): a table file of a game root's `tables/`
        // breaks its shape or a limit (keys `game`, `path`, `standard_pack_problem`,
        // `json_pointer`); the Runtime's startup, check-config, `actingctl packs` and the
        // resource tools share the same check.
        StandardPackTableInvalid => "standard_pack_table_invalid": error / declaration_error,
        // Workflow #357 DB-1: a table file of a game root's `tables/`, or that directory, could
        // not be read; the OS error is the cause (key `path`; optional `game`). Shared because
        // `actingctl packs` reports it beside the Runtime (register §1.65 TB4).
        StandardPackTableUnreadable => "standard_pack_table_unreadable": error / declaration_error,
        StateDirectorySyncFailed => "state_directory_sync_failed": error / none,
        StateDocumentChanged => "state_document_changed": error / none,
        StateRootCreateFailed => "state_root_create_failed": error / none,
        StateRootInspectFailed => "state_root_inspect_failed": error / none,
        StateRootUnsafe => "state_root_unsafe": error / none,
        StrategicReportInvalid => "strategic_report_invalid": error / none,
        SuspendedPolicyUnconfigured => "suspended_policy_unconfigured": error / none,
        SystemClockInvalid => "system_clock_invalid": error / none,
        TargetBelowThreshold => "target_below_threshold": error / pack_logic_mismatch,
        TargetNotVisible => "target_not_visible": error / pack_logic_mismatch,
        TypeMismatch => "type_mismatch": error / none,
        UnsupportedSchemaVersion => "unsupported_schema_version": error / none,
        ValidationFailed => "validation_failed": error / none,
        // Workflow #389 MCP-21 (MCP-0 command table v1.1 §4.22): a command's `--wait` ended
        // before its request did; the request goes on in the Runtime. The contract's, because
        // actingctl emits it before U-3 and actinglab after it (keys `operation`, `request_id`,
        // `waited_ms`).
        CommandWaitExpired => "command_wait_expired": error / none,
        // #411 Lab L7: a frame that two or more pages match, refused by the Lab's read-only page
        // commands (the Lab crate) and by actinglab's `do`, `ensure`, `wait` and `session
        // recover`; the Lab envelope's details name the pages (`matched_pages`).
        PageRecognitionConflict => "page_recognition_conflict": error / none,
        // Workflow #501 S2 and S3: the configuration's recheck of an external runner before a
        // start of its program (runtime-config) and a linear run's external step (the execution
        // kernel) both emit them. An external step names a runner the configuration does not
        // have (key `external_runner`, left out for an identifier the configuration's form does
        // not take); the runner's program or one of its files is missing, cannot be read or has
        // another SHA-256 than the one written (keys `external_runner`, `external_runner_file`,
        // `state`). A run adds `pack_operation_id`, the step.
        ExternalRunnerUnknown => "external_runner_unknown": error / declaration_error,
        ExternalRunnerHashMismatch => "external_runner_hash_mismatch": error / declaration_error,
        // PAUSE-EXPIRY fix round 1 (`runtime-client` 28; contracts/scheduling-pause.md,
        // "Persistence and expiry"): a tool's pause of an instance whose pause has a deadline was
        // not made, since only a person's pause takes such a pause's place and no tool borrows one
        // that ends by itself (since 0.12.197 a tool's hold with a deadline takes the place of the
        // Runtime's own `takeover.running_out`). The runtime host denies the pause with it (keys `pause_reason` and
        // `due_at_unix_ms`, the holding pause's, on a connection not bound to the console), and the
        // Lab's recording and the rescue module's holds that must not borrow such a pause (fix
        // round 2: a placement, an instance remove, an install of a build below `runtime-client`
        // 28) end their step with it when the status shows one where they would hold or borrow,
        // one per instance (key `alias`).
        SchedulingPauseHeldUntilDeadline => "scheduling_pause_held_until_deadline": error / none,
        // Realtime S2 (0.12.181; `runtime-client` 33): a `resume` or a `step` of an application
        // (key `alias`) whose takeover under the hold (key `hold_reason`) is not realtime; the
        // runtime host denies it and presses nothing. Realtime S5 fix round (0.12.182; the
        // coordinator's rulings of 12-20 on S5, item 11): actinglab's `realtime pause` under a
        // normal takeover fails with it too, so it is the contract's (it was the runtime host's).
        RealtimeNotDeclared => "realtime_not_declared": error / none,
    }
}

crate::outcome_codes! {
    /// The refusals of `RuntimeContractError`: requests, receipts, results and their parts.
    pub enum RuntimeContractCode {
        PlanningDocumentEncodeFailed => "planning_document_encode_failed": error / none,
        PlanningDocumentDecodeFailed => "planning_document_decode_failed": error / none,
        UnsupportedPlanningDocumentSchema => "unsupported_planning_document_schema": error / none,
        PlanningDocumentHashMismatch => "planning_document_hash_mismatch": error / none,
        PlanningDocumentKindMismatch => "planning_document_kind_mismatch": error / none,
        InvalidStrategicEvidence => "invalid_strategic_evidence": error / none,
        InvalidPolicyInputIdentity => "invalid_policy_input_identity": error / none,
        InvalidMaintenanceQuery => "invalid_maintenance_query": error / none,
        InvalidStrategicPlanResult => "invalid_strategic_plan_result": error / none,
        PlanningResponseSizeInvalid => "planning_response_size_invalid": error / none,
        PlanningDocumentNotObject => "planning_document_not_object": error / none,
        PlanningDocumentSizeInvalid => "planning_document_size_invalid": error / none,
        PlanningRequestSizeInvalid => "planning_request_size_invalid": error / none,
        InputFrameDimensionsInvalid => "input_frame_dimensions_invalid": error / none,
        InvalidSegmentedSwipeContract => "invalid_segmented_swipe_contract": error / none,
        InvalidKey => "invalid_key": error / none,
        InvalidInputText => "invalid_input_text": error / none,
        InvalidLeaseExpiry => "invalid_lease_expiry": error / none,
        InvalidLeaseQueueTimeout => "invalid_lease_queue_timeout": error / none,
        InvalidLeaseQueueStatus => "invalid_lease_queue_status": error / none,
        InvalidFrameDimensions => "invalid_frame_dimensions": error / none,
        InvalidObservationDimensions => "invalid_observation_dimensions": error / none,
        InvalidObservationArtifact => "invalid_observation_artifact": error / none,
        InvalidCaptureSequenceSpec => "invalid_capture_sequence_spec": error / none,
        CaptureSequenceWaitOverflow => "capture_sequence_wait_overflow": error / none,
        InvalidCaptureSequenceObservationCount => "invalid_capture_sequence_observation_count": error / none,
        InvalidCaptureSequenceArtifactIdentity => "invalid_capture_sequence_artifact_identity": error / none,
        DuplicateCaptureSequenceArtifactIdentity => "duplicate_capture_sequence_artifact_identity": error / none,
        InvalidStuckRecoveryCooldown => "invalid_stuck_recovery_cooldown": error / none,
        InvalidRuntimeStatusGame => "invalid_runtime_status_game": error / none,
        RuntimeCapabilitiesProvenanceMissing => "runtime_capabilities_provenance_missing": error / none,
        InvalidRuntimeInstanceStatus => "invalid_runtime_instance_status": error / none,
        InvalidRuntimeStateSource => "invalid_runtime_state_source": error / none,
        InvalidRuntimeStatusRegistry => "invalid_runtime_status_registry": error / none,
        InvalidSchedulingPauseExpectation => "invalid_scheduling_pause_expectation": error / none,
        InvalidSchedulingResumeSelfcheck => "invalid_scheduling_resume_selfcheck": error / none,
        InvalidSchedulingPauseState => "invalid_scheduling_pause_state": error / none,
        InvalidSchedulingPauseReason => "invalid_scheduling_pause_reason": error / none,
        InvalidInstanceDiscovery => "invalid_instance_discovery": error / none,
        InvalidRuntimeDebugEvent => "invalid_runtime_debug_event": error / none,
        InvalidResourceAuthoringEvent => "invalid_resource_authoring_event": error / none,
        InvalidObservationFailureContext => "invalid_observation_failure_context": error / none,
        InvalidDebugPackagePath => "invalid_debug_package_path": error / none,
        InvalidContainedTaskRecoveryPath => "invalid_contained_task_recovery_path": error / none,
        InvalidContainedTaskPath => "invalid_contained_task_path": error / none,
        InvalidContainedTaskResponseDeadline => "invalid_contained_task_response_deadline": error / none,
        // Workflow #463 S3-8: a contained task request's `variables` with more values than a
        // package can declare variables (16).
        InvalidContainedTaskVariableCount => "invalid_contained_task_variable_count": error / none,
        // Workflow #463 S3-8: a contained task request's `variables` with a value under a name
        // outside a variable's form.
        InvalidContainedTaskVariableName => "invalid_contained_task_variable_name": error / none,
        InvalidEvidenceOutputPath => "invalid_evidence_output_path": error / none,
        InvalidEvidenceZipCount => "invalid_evidence_zip_count": error / none,
        InvalidEvidenceScreenshotCounts => "invalid_evidence_screenshot_counts": error / none,
        InvalidEvidenceArchiveReference => "invalid_evidence_archive_reference": error / none,
        InvalidEvidenceTerminalReceipt => "invalid_evidence_terminal_receipt": error / none,
        InvalidEvidenceZipHash => "invalid_evidence_zip_hash": error / none,
        InvalidEvidenceManifestHash => "invalid_evidence_manifest_hash": error / none,
        InvalidDebugPackageSummary => "invalid_debug_package_summary": error / none,
        InvalidEventQueryBounds => "invalid_event_query_bounds": error / none,
        InvalidRuntimeSubscriptionRequest => "invalid_runtime_subscription_request": error / none,
        InvalidRuntimeEventQueryCursor => "invalid_runtime_event_query_cursor": error / none,
        InvalidRuntimeEventQueryPage => "invalid_runtime_event_query_page": error / none,
        InvalidRuntimeArtifactEvictionObservation => "invalid_runtime_artifact_eviction_observation": error / none,
        InvalidRuntimeEventReadScope => "invalid_runtime_event_read_scope": error / none,
        InvalidRuntimeEventRecovery => "invalid_runtime_event_recovery": error / none,
        RuntimeEventQueryPageEncodeFailed => "runtime_event_query_page_encode_failed": error / none,
        RuntimeEventQueryFingerprintFailed => "runtime_event_query_fingerprint_failed": error / none,
        InvalidRuntimeEventBatch => "invalid_runtime_event_batch": error / none,
        InvalidProjectInterfaceRequest => "invalid_project_interface_request": error / none,
        InvalidPolicyInputPosition => "invalid_policy_input_position": error / none,
        InvalidSignatureDefinition => "invalid_signature_definition": error / none,
        InvalidSignatureMatchRequest => "invalid_signature_match_request": error / none,
        InvalidSignatureRegistration => "invalid_signature_registration": error / none,
        InvalidClientAction => "invalid_client_action": error / none,
        // Workflow #434 LAB-6S4a: `invalid_approval_decision` is retired in 0.12.63 with
        // `RecordApprovalDecision`, whose shape check alone emitted it.
        InvalidAgentResponse => "invalid_agent_response": error / none,
        InvalidCatalogProposal => "invalid_catalog_proposal": error / none,
        InvalidRuntimeMonitorPolicy => "invalid_runtime_monitor_policy": error / none,
        InvalidSchedulingPauseDrainTimeout => "invalid_scheduling_pause_drain_timeout": error / none,
        // PAUSE-EXPIRY (`runtime-client` 28; contracts/scheduling-pause.md, "Persistence and
        // expiry"): a pause's deadline outside its bounds of the Runtime's clock, on the global
        // scope, or on a person's pause (`stand`).
        InvalidSchedulingPauseExpiry => "invalid_scheduling_pause_expiry": error / none,
        InvalidSchedulingPauseExpiryScope => "invalid_scheduling_pause_expiry_scope": error / none,
        InvalidSchedulingPauseExpiryMode => "invalid_scheduling_pause_expiry_mode": error / none,
        UnsupportedRequestSchema => "unsupported_request_schema": error / none,
        InvalidRequestTimestamp => "invalid_request_timestamp": error / none,
        InvalidClientOrigin => "invalid_client_origin": error / none,
        // Workflow #434 LAB-6S1b: `invalid_shutdown_origin`, `invalid_install_transition_origin`,
        // `invalid_resource_authoring_origin`, `invalid_signature_origin`,
        // `invalid_runtime_debug_origin`, `invalid_emulator_control_origin`,
        // `invalid_scheduling_pause_origin`, `invalid_agent_wake_test_origin` and
        // `invalid_agent_dispatcher_origin` are retired in 0.12.58 with the origin gates of
        // `RuntimeRequest::validate`, which alone emitted them.
        FactOriginMixed => "fact_origin_mixed": error / none,
        InvalidContainedTaskCancellationStatus => "invalid_contained_task_cancellation_status": error / none,
        MaterialReadResultMissing => "material_read_result_missing": error / none,
        MaterialReadFailureAlreadyRecorded => "material_read_failure_already_recorded": error / none,
        MaterialReadRequestMismatch => "material_read_request_mismatch": error / none,
        UnsupportedReceiptSchema => "unsupported_receipt_schema": error / none,
        InvalidReceiptOutcome => "invalid_receipt_outcome": error / none,
        InvalidObservationReceipt => "invalid_observation_receipt": error / none,
        InvalidTerminalEvent => "invalid_terminal_event": error / none,
        InvalidResourceDeclarationReceipt => "invalid_resource_declaration_receipt": error / none,
        InvalidResourceTargetsReceipt => "invalid_resource_targets_receipt": error / none,
        InvalidMaterialReadReceipt => "invalid_material_read_receipt": error / none,
        InvalidSignatureReceipt => "invalid_signature_receipt": error / none,
        InvalidShutdownReceipt => "invalid_shutdown_receipt": error / none,
        // Workflow #434 LAB-6S4a: `invalid_install_transition_receipt` is retired in 0.12.63.
        InvalidSchedulingPauseReceipt => "invalid_scheduling_pause_receipt": error / none,
        InvalidInstanceSelfcheckReceipt => "invalid_instance_selfcheck_receipt": error / none,
        InvalidProjectInterfaceResponse => "invalid_project_interface_response": error / none,
        InvalidRuntimeMonitorStatus => "invalid_runtime_monitor_status": error / none,
        InvalidArtifactOcrReceipt => "invalid_artifact_ocr_receipt": error / none,
        InvalidPageObservationReceipt => "invalid_page_observation_receipt": error / none,
        InvalidLabOperationReceipt => "invalid_lab_operation_receipt": error / none,
        InvalidContainedTaskResult => "invalid_contained_task_result": error / none,
        InvalidLabPinReleaseReceipt => "invalid_lab_pin_release_receipt": error / none,
        // Workflow #513 A3 (0.12.137): `invalid_agent_session_context` and
        // `invalid_agent_session_status`, a receipt check of the retired agent session results,
        // are retired with them.
        InvalidProposalPreview => "invalid_proposal_preview": error / none,
        InvalidProposalPromotion => "invalid_proposal_promotion": error / none,
        InvalidResourceTargetViewReceipt => "invalid_resource_target_view_receipt": error / none,
        InvalidShutdownTarget => "invalid_shutdown_target": error / none,
        UnsupportedRuntimeInfoSchema => "unsupported_runtime_info_schema": error / none,
        InvalidRuntimeHost => "invalid_runtime_host": error / none,
        InvalidRuntimeInfo => "invalid_runtime_info": error / none,
        InvalidInputCoordinate => "invalid_input_coordinate": error / none,
        InvalidInputDuration => "invalid_input_duration": error / none,
        // 0.12.185 (`runtime-client` 37; the coordinator's rulings of 12-25 on the foreground gate):
        // `invalid_input_named_action` and `invalid_input_named_application`, the checks of the
        // removed request member `Input.named_application_id`, are retired with it.
        InvalidSha256 => "invalid_sha256": error / none,
        InvalidGovernanceClientVersion => "invalid_governance_client_version": error / none,
        InvalidGovernanceInstance => "invalid_governance_instance": error / none,
        InvalidGovernanceClient => "invalid_governance_client": error / none,
        InvalidMaterialReadRequest => "invalid_material_read_request": error / none,
        InvalidMaterialReadReference => "invalid_material_read_reference": error / none,
        MaterialReadSourceMismatch => "material_read_source_mismatch": error / none,
        InvalidMaterialReadRetention => "invalid_material_read_retention": error / none,
        MaterialReadRetentionMismatch => "material_read_retention_mismatch": error / none,
        InvalidMaterialReadFailure => "invalid_material_read_failure": error / none,
        MaterialReadSourceMissing => "material_read_source_missing": error / none,
        MaterialReadChunkMissing => "material_read_chunk_missing": error / none,
        InvalidVerifiedMaterialChunk => "invalid_verified_material_chunk": error / none,
        MaterialReadLimitMismatch => "material_read_limit_mismatch": error / none,
        InvalidFailedMaterialRead => "invalid_failed_material_read": error / none,
        InvalidSavedArtifactOcrRequest => "invalid_saved_artifact_ocr_request": error / none,
        InvalidSavedArtifactOcrResult => "invalid_saved_artifact_ocr_result": error / none,
        RuntimeLabEventMissing => "runtime_lab_event_missing": error / none,
        RuntimeLabEventDuplicate => "runtime_lab_event_duplicate": error / none,
        RuntimeLabArtifactCorrelationMismatch => "runtime_lab_artifact_correlation_mismatch": error / none,
        RuntimeLabArtifactIdentityMismatch => "runtime_lab_artifact_identity_mismatch": error / none,
        RuntimeLabArtifactEventInvalid => "runtime_lab_artifact_event_invalid": error / none,
        RuntimeLabArtifactLifecycleMissing => "runtime_lab_artifact_lifecycle_missing": error / none,
        RuntimeLabArtifactLifecycleMismatch => "runtime_lab_artifact_lifecycle_mismatch": error / none,
        RuntimeLabProjectionDecodeFailed => "runtime_lab_projection_decode_failed": error / none,
        RuntimeLabPrivateFactsInvalid => "runtime_lab_private_facts_invalid": error / none,
        RuntimeLabProjectionContentMismatch => "runtime_lab_projection_content_mismatch": error / none,
        RuntimeLabRecognitionLifecycleMismatch => "runtime_lab_recognition_lifecycle_mismatch": error / none,
        RuntimeLabEventRequestMismatch => "runtime_lab_event_request_mismatch": error / none,
        RuntimeLabPreparedDecodeFailed => "runtime_lab_prepared_decode_failed": error / none,
        RuntimeLabTerminalDecodeFailed => "runtime_lab_terminal_decode_failed": error / none,
        RuntimeLabRecordContentMismatch => "runtime_lab_record_content_mismatch": error / none,
        RuntimeLabDiagnosticBudgetMismatch => "runtime_lab_diagnostic_budget_mismatch": error / none,
        RuntimeLabFailureEventMismatch => "runtime_lab_failure_event_mismatch": error / none,
        RuntimeLabLeaseGrantMismatch => "runtime_lab_lease_grant_mismatch": error / none,
        RuntimeLabUnleasedFrame => "runtime_lab_unleased_frame": error / none,
        RuntimeLabFrameBeforeLease => "runtime_lab_frame_before_lease": error / none,
        RuntimeLabFrameBudgetMismatch => "runtime_lab_frame_budget_mismatch": error / none,
        RuntimeLabActionProjectionMissing => "runtime_lab_action_projection_missing": error / none,
        RuntimeLabActionUnresolvable => "runtime_lab_action_unresolvable": error / none,
        RuntimeLabActionSourceMismatch => "runtime_lab_action_source_mismatch": error / none,
        RuntimeLabInputIntentPayloadMissing => "runtime_lab_input_intent_payload_missing": error / none,
        RuntimeLabInputIntentMismatch => "runtime_lab_input_intent_mismatch": error / none,
        RuntimeLabUnreportedInputIntent => "runtime_lab_unreported_input_intent": error / none,
        RuntimeLabInputIdentityMismatch => "runtime_lab_input_identity_mismatch": error / none,
        RuntimeLabInputPayloadMissing => "runtime_lab_input_payload_missing": error / none,
        RuntimeLabInputEffectMismatch => "runtime_lab_input_effect_mismatch": error / none,
        RuntimeLabFailedInputReobserved => "runtime_lab_failed_input_reobserved": error / none,
        RuntimeLabPostFrameOrderInvalid => "runtime_lab_post_frame_order_invalid": error / none,
        RuntimeLabUnreportedInput => "runtime_lab_unreported_input": error / none,
        RuntimeLabBeforeMissing => "runtime_lab_before_missing": error / none,
        RuntimeLabAfterMissing => "runtime_lab_after_missing": error / none,
        RuntimeLabSuccessLeaseDiscontinuous => "runtime_lab_success_lease_discontinuous": error / none,
        RuntimeLabTerminalPayloadMissing => "runtime_lab_terminal_payload_missing": error / none,
        RuntimeLabTerminalOutcomeMismatch => "runtime_lab_terminal_outcome_mismatch": error / none,
        InvalidLabArrivalCondition => "invalid_lab_arrival_condition": error / none,
        InvalidLabOperationSelection => "invalid_lab_operation_selection": error / none,
        LabElementUnavailable => "lab_element_unavailable": error / none,
        LabCoordinatesOutOfFrame => "lab_coordinates_out_of_frame": error / none,
        InvalidLabProjectionHint => "invalid_lab_projection_hint": error / none,
        InvalidLabEvidenceArtifact => "invalid_lab_evidence_artifact": error / none,
        InvalidLabEvidenceReference => "invalid_lab_evidence_reference": error / none,
        InvalidLabOperationRecord => "invalid_lab_operation_record": error / none,
        InvalidLabOperationFrame => "invalid_lab_operation_frame": error / none,
        InvalidLabOperationProjection => "invalid_lab_operation_projection": error / none,
        LabActionWithoutFrame => "lab_action_without_frame": error / none,
        LabActionWithoutGeometry => "lab_action_without_geometry": error / none,
        InvalidLabActionGeometry => "invalid_lab_action_geometry": error / none,
        IncompleteLabOperationSuccess => "incomplete_lab_operation_success": error / none,
        InvalidLabArrivalRecord => "invalid_lab_arrival_record": error / none,
        InvalidObservationPackagePath => "invalid_observation_package_path": error / none,
        InvalidObservationTargets => "invalid_observation_targets": error / none,
        ObservationFactEncodeFailed => "observation_fact_encode_failed": error / none,
        InvalidObservationFacts => "invalid_observation_facts": error / none,
        InvalidPageObservationArtifact => "invalid_page_observation_artifact": error / none,
        InvalidContainedPageObservation => "invalid_contained_page_observation": error / none,
        InvalidPageProjectionContent => "invalid_page_projection_content": error / none,
        InvalidResourceTargetView => "invalid_resource_target_view": error / none,
        InvalidResourceTargetsApplied => "invalid_resource_targets_applied": error / none,
        InvalidResourceTargetsRejection => "invalid_resource_targets_rejection": error / none,
        InvalidBundleSource => "invalid_bundle_source": error / none,
        InvalidBundlePack => "invalid_bundle_pack": error / none,
        InvalidBundlePackPath => "invalid_bundle_pack_path": error / none,
        InvalidBundleIndex => "invalid_bundle_index": error / none,
        DuplicateBundlePack => "duplicate_bundle_pack": error / none,
        InvalidBundleMaintenance => "invalid_bundle_maintenance": error / none,
        DuplicateBundleMaintenanceRole => "duplicate_bundle_maintenance_role": error / none,
        BundleMaintenancePackMissing => "bundle_maintenance_pack_missing": error / none,
        InstallRootUnavailable => "install_root_unavailable": error / none,
        // Retired in 0.12.200 with the two-slot (A/B) installation, whose reader alone emitted them
        // (Workflow #378, the coordinator's ruling of 12-28; `installation.rs`). The slot's lock:
        // `install_slot_lock_missing`, `install_slot_lock_open_failed`, `install_slot_in_use`,
        // `install_slot_lock_failed`, `install_slot_lock_metadata_failed`,
        // `install_slot_lock_not_empty` and `install_slot_unlock_failed`. A launcher's two
        // variables: `install_environment_root_unavailable`, `install_environment_root_mismatch`,
        // `install_environment_selection_invalid` and `install_environment_incomplete`. The
        // selection and the configuration it named: `install_selection_json_invalid`,
        // `install_selection_size_invalid`, `invalid_install_selection`,
        // `invalid_install_file_reference`, `install_members_slot_mismatch`,
        // `install_config_generation_mismatch`, `install_provider_generation_mismatch`,
        // `install_config_path_invalid`, `install_config_unavailable` and
        // `install_config_selection_mismatch`. The files it named: `install_input_unavailable`,
        // `install_input_outside_root`, `install_input_hash_mismatch`, `install_input_read_failed`
        // and `install_input_size_invalid`.
        // Workflow #429 AB-1 (0.12.78): `install_selection_v2_invalid`,
        // `install_slot_document_mismatch`, `install_member_identity_invalid`,
        // `install_member_pairing_mismatch` and `install_slot_document_invalid`, the refusals of the
        // A/B layout's selection v2 and slot document, left the catalogue with them (pending, held
        // by no release).
        // Workflow #434 LAB-6S4a: `install_previous_transition_mismatch`,
        // `invalid_install_transition_status`, `invalid_install_timeout` and
        // `invalid_install_transition_id` are retired in 0.12.63 with the installer's transition
        // and the held start.
        // Workflow #387 D1b: a `ConfigureSettings` request or receipt of the wrong shape.
        InvalidConfigureSettings => "invalid_configure_settings": error / none,
        // Workflow #389 U-2: a `BindChannel` whose `via` is not on the Lab channel.
        InvalidBindChannel => "invalid_bind_channel": error / none,
        // Workflow #385 P-m: a `PerformanceStatus` answer of the wrong shape.
        InvalidPerformanceStatus => "invalid_performance_status": error / none,
        // Workflow #384 D2-S5: a `FactRefreshStatus` answer of the wrong shape.
        InvalidFactRefreshStatus => "invalid_fact_refresh_status": error / none,
        // Workflow #386 SR-6b, MCP-19a: a `ScheduleExplanation` answer of the wrong shape.
        InvalidScheduleExplanation => "invalid_schedule_explanation": error / none,
        // Workflow #421 INST-2: a `StartReport` answer of the wrong shape.
        InvalidStartReport => "invalid_start_report": error / none,
        // #422 P32 B-1 (since 0.12.27): a `QueryRuns` request or answer of the wrong shape.
        InvalidQueryRuns => "invalid_query_runs": error / none,
        // Workflow #468 S4b (`runtime-client` 32): a `QueryRuns` page whose window holds more rows
        // of the run index than the Runtime reads for one page, refused whole.
        QueryRunsWindowTooWide => "query_runs_window_too_wide": error / none,
        // Realtime S2 (`runtime-client` 33): a `RealtimeControl` request or answer of the wrong
        // shape.
        InvalidRealtimeControl => "invalid_realtime_control": error / none,
        // The console's live view, S0 (`runtime-client` 34): an `OpenLiveView` whose request is
        // past a bound the contract writes.
        InvalidLiveViewRequest => "invalid_live_view_request": error / none,
        // The window, frame sequences or gesture of a LiveViewControl are outside their bounds.
        InvalidLiveViewControl => "invalid_live_view_control": error / none,
        // Workflow #429 R-7a (register §1.233, since 0.12.35): the player hold's contract
        // checks (contracts/player-hold.md). `invalid_player_hold_origin` is retired in 0.12.58
        // with the source gate (Workflow #434 LAB-6S1b).
        // An `AcquirePlayerHold.drain_timeout_ms` outside 1 000..=600 000.
        InvalidPlayerHoldDrainTimeout => "invalid_player_hold_drain_timeout": error / none,
        // A `ReleasePlayerHold.expected` with revision 0.
        InvalidPlayerHoldExpectation => "invalid_player_hold_expectation": error / none,
        // A player hold or a player hold operation record of the wrong shape.
        InvalidPlayerHoldState => "invalid_player_hold_state": error / none,
        // A `PlayerHoldAcquired` or `PlayerHoldReleased` answer of the wrong shape.
        InvalidPlayerHoldReceipt => "invalid_player_hold_receipt": error / none,
        // A status `control` that disagrees with the same status's members (R-7a §2.6 O-7).
        InvalidRuntimeInstanceControl => "invalid_runtime_instance_control": error / none,
        // Workflow #455 RR4b-1 (register §1.557, since 0.12.104): a `GoalPageView` request whose
        // part, limit or cursor is of the wrong form, or whose cursor is of another part; and, the
        // Runtime's own check, a cursor whose `after` passes the rows the part holds.
        InvalidGoalPageView => "invalid_goal_page_view": error / none,
        // Since 0.12.200: a `SelfCheckInstance` request whose `accept_name` is no name an emulator
        // may have: empty, longer than 256 bytes or with a control character.
        InvalidAcceptedEmulatorName => "invalid_accepted_emulator_name": error / none,
    }
}

crate::outcome_codes! {
    /// Workflow #386 SR-6b, MCP-19a (register §1.143): the reason of an instance's not-running
    /// row when it has no due task. The host emits it in the `ScheduleExplanation` answer and
    /// the answer's validation recognises it, so the contract registers it (moved from the
    /// runtime-host registry while pending, never emitted before).
    pub enum ScheduleExplanationRowCode {
        /// Info. An instance has no due task; its not-running row names the earliest wake
        /// (keys `instance_id`, and `next_eligible_unix_ms` when known; SR-6).
        DueTaskMissing => "due_task_missing": info / none,
    }
}

crate::outcome_codes! {
    /// The refusals of `SanitizationError`: events, records and their drafts.
    pub enum SanitizationCode {
        SelectionRecordTooLarge => "selection_record_too_large": error / none,
        InvalidTaskSelectionRecord => "invalid_task_selection_record": error / none,
        PolicyRuntimeBudgetExceeded => "policy_runtime_budget_exceeded": error / none,
        UnsupportedReleaseSetSchema => "unsupported_release_set_schema": error / none,
        ReleaseSetIdentityMismatch => "release_set_identity_mismatch": error / none,
        InvalidReleaseResourceCount => "invalid_release_resource_count": error / none,
        ReleaseResourcesNotCanonical => "release_resources_not_canonical": error / none,
        InvalidReleaseTransition => "invalid_release_transition": error / none,
        ReleaseSetEncodeFailed => "release_set_encode_failed": error / none,
        InvalidStateIdentifier => "invalid_state_identifier": error / none,
        InvalidStateVersion => "invalid_state_version": error / none,
        InvalidStateHash => "invalid_state_hash": error / none,
        InvalidRuntimeStateFact => "invalid_runtime_state_fact": error / none,
        InvalidRuntimeFactKey => "invalid_runtime_fact_key": error / none,
        RuntimeFactFamilyUnknown => "runtime_fact_family_unknown": error / none,
        RuntimeFactRecordListTooLarge => "runtime_fact_record_list_too_large": error / none,
        InvalidRuntimeFactTtl => "invalid_runtime_fact_ttl": error / none,
        ConfigManifestSubsystemsTooMany => "config_manifest_subsystems_too_many": error / none,
        ConfigManifestParametersTooMany => "config_manifest_parameters_too_many": error / none,
        InvalidConfigSubsystemName => "invalid_config_subsystem_name": error / none,
        InvalidConfigParameterKey => "invalid_config_parameter_key": error / none,
        RuntimeFactSchemaVersionMismatch => "runtime_fact_schema_version_mismatch": error / none,
        RuntimeFactSnapshotPartInvalid => "runtime_fact_snapshot_part_invalid": error / none,
        RuntimeFactSnapshotTooLarge => "runtime_fact_snapshot_too_large": error / none,
        InvalidProposalPatchValue => "invalid_proposal_patch_value": error / none,
        InvalidProposalPatchOperation => "invalid_proposal_patch_operation": error / none,
        InvalidTemplateInstantiation => "invalid_template_instantiation": error / none,
        InvalidProposalPatchCount => "invalid_proposal_patch_count": error / none,
        ProposalPatchBudgetExceeded => "proposal_patch_budget_exceeded": error / none,
        UnsupportedProposalSchema => "unsupported_proposal_schema": error / none,
        ProposalIdentityMismatch => "proposal_identity_mismatch": error / none,
        InvalidProposalBoundary => "invalid_proposal_boundary": error / none,
        InvalidProposalReport => "invalid_proposal_report": error / none,
        ProposalAuthorizationIdentityMismatch => "proposal_authorization_identity_mismatch": error / none,
        InvalidProposalAuthorization => "invalid_proposal_authorization": error / none,
        InvalidProposalApprovalFacts => "invalid_proposal_approval_facts": error / none,
        InvalidProposalReportFacts => "invalid_proposal_report_facts": error / none,
        ProposalIdentityEncodeFailed => "proposal_identity_encode_failed": error / none,
        InvalidProposalHash => "invalid_proposal_hash": error / none,
        InvalidProposalIdentifier => "invalid_proposal_identifier": error / none,
        InvalidProposalPatchPath => "invalid_proposal_patch_path": error / none,
        InvalidPerformanceContext => "invalid_performance_context": error / none,
        InvalidPerformanceContextHealth => "invalid_performance_context_health": error / none,
        InvalidPerformancePressureTime => "invalid_performance_pressure_time": error / none,
        InvalidPerformancePressureValue => "invalid_performance_pressure_value": error / none,
        InvalidPerformanceProcess => "invalid_performance_process": error / none,
        InvalidPerformanceLedgerWindow => "invalid_performance_ledger_window": error / none,
        InvalidPerformanceProcessCount => "invalid_performance_process_count": error / none,
        InvalidPerformanceStutter => "invalid_performance_stutter": error / none,
        InvalidPerformanceControl => "invalid_performance_control": error / none,
        InvalidPerformanceControlTransition => "invalid_performance_control_transition": error / none,
        PerformanceControlEvidenceMissing => "performance_control_evidence_missing": error / none,
        InvalidPerformanceMonitorState => "invalid_performance_monitor_state": error / none,
        InvalidCapacityDecision => "invalid_capacity_decision": error / none,
        InvalidInteractionIdentifier => "invalid_interaction_identifier": error / none,
        InvalidClientActionValue => "invalid_client_action_value": error / none,
        InvalidOwnerUnlockActor => "invalid_owner_unlock_actor": error / none,
        InvalidApprovalTarget => "invalid_approval_target": error / none,
        InvalidApprovalId => "invalid_approval_id": error / none,
        InvalidFactRecord => "invalid_fact_record": error / none,
        InvalidFactObservation => "invalid_fact_observation": error / none,
        FactObservationTooLarge => "fact_observation_too_large": error / none,
        EmptyFactObservation => "empty_fact_observation": error / none,
        InconsistentFactObservation => "inconsistent_fact_observation": error / none,
        FactTtlExpiryInvalid => "fact_ttl_expiry_invalid": error / none,
        FactTtlOutOfBounds => "fact_ttl_out_of_bounds": error / none,
        FactTtlPolicyMissing => "fact_ttl_policy_missing": error / none,
        FactTtlPolicyInvalid => "fact_ttl_policy_invalid": error / none,
        InvalidFactToken => "invalid_fact_token": error / none,
        FactRecordLimitExceeded => "fact_record_limit_exceeded": error / none,
        FactFieldLimitExceeded => "fact_field_limit_exceeded": error / none,
        InvalidFactSnapshot => "invalid_fact_snapshot": error / none,
        InvalidFactSnapshotRecord => "invalid_fact_snapshot_record": error / none,
        InvalidFactInvalidation => "invalid_fact_invalidation": error / none,
        InvalidFactKey => "invalid_fact_key": error / none,
        InvalidFactText => "invalid_fact_text": error / none,
        InvalidFactHash => "invalid_fact_hash": error / none,
        InvalidEventQueryInstanceFilter => "invalid_event_query_instance_filter": error / none,
        InvalidEventQueryEventTypeFilter => "invalid_event_query_event_type_filter": error / none,
        InvalidEventQueryFactKeyFilter => "invalid_event_query_fact_key_filter": error / none,
        InvalidEventQueryPolicyTaskPrefixFilter => "invalid_event_query_policy_task_prefix_filter": error / none,
        FingerprinterFailed => "fingerprinter_failed": error / none,
        InvalidTaskTimingObservations => "invalid_task_timing_observations": error / none,
        InvalidArtifactRetention => "invalid_artifact_retention": error / none,
        InvalidOwnerCloseEvidence => "invalid_owner_close_evidence": error / none,
        InvalidOwnerCloseObservation => "invalid_owner_close_observation": error / none,
        InvalidPriorEpochClose => "invalid_prior_epoch_close": error / none,
        InvalidFingerprint => "invalid_fingerprint": error / none,
        InvalidSanitizedPayload => "invalid_sanitized_payload": error / none,
        InvalidMachinePath => "invalid_machine_path": error / none,
        InvalidInputExecutionPlan => "invalid_input_execution_plan": error / none,
        InvalidInputProvenance => "invalid_input_provenance": error / none,
        // `invalid_diagnostic_detail_message`, `unsafe_diagnostic_detail_message` and
        // `invalid_diagnostic_detail_sensitivity` are retired in 0.12.181 (Workflow #378, the
        // coordinator's ruling of 12-20): A3 (ledger revision 3, before 0.12.0) took the message
        // and its declared sensitivity off the diagnostic detail record.
        InvalidDiagnosticDetailToken => "invalid_diagnostic_detail_token": error / none,
        InvalidResourceDispositionScopes => "invalid_resource_disposition_scopes": error / none,
        ResourceCountOverflow => "resource_count_overflow": error / none,
        InvalidLifecycleNativeDetail => "invalid_lifecycle_native_detail": error / none,
        InvalidVendorStdioCause => "invalid_vendor_stdio_cause": error / none,
        IncompleteResourceCloseContext => "incomplete_resource_close_context": error / none,
        InvalidDiagnosticDetailStage => "invalid_diagnostic_detail_stage": error / none,
        InvalidArtifactFailureCauses => "invalid_artifact_failure_causes": error / none,
        InvalidCaptureSummaryArtifact => "invalid_capture_summary_artifact": error / none,
        InvalidCaptureSummaryPin => "invalid_capture_summary_pin": error / none,
        CaptureSummaryCountMismatch => "capture_summary_count_mismatch": error / none,
        CaptureSummaryPinArtifactMismatch => "capture_summary_pin_artifact_mismatch": error / none,
        CaptureSummaryCompletenessMismatch => "capture_summary_completeness_mismatch": error / none,
        InvalidTaskGeometryPhase => "invalid_task_geometry_phase": error / none,
        InvalidTaskGeometryConclusion => "invalid_task_geometry_conclusion": error / none,
        InvalidInputSamplingRegion => "invalid_input_sampling_region": error / none,
        InvalidInputSamplingAction => "invalid_input_sampling_action": error / none,
        InvalidSchedulingOutcomeDeclaration => "invalid_scheduling_outcome_declaration": error / none,
        InvalidAuthoritativeSchedulingOutcome => "invalid_authoritative_scheduling_outcome": error / none,
        InvalidTaskSemanticLabel => "invalid_task_semantic_label": error / none,
        InvalidSchedulingOutcomeProjection => "invalid_scheduling_outcome_projection": error / none,
        InvalidTaskSemanticAction => "invalid_task_semantic_action": error / none,
        InvalidTaskLeaseDeadline => "invalid_task_lease_deadline": error / none,
        InvalidInputSamplingFact => "invalid_input_sampling_fact": error / none,
        InvalidTaskResponseDeadline => "invalid_task_response_deadline": error / none,
        InvalidTaskRecognitionResult => "invalid_task_recognition_result": error / none,
        InvalidTaskEntryRecovery => "invalid_task_entry_recovery": error / none,
        InvalidTaskEntryDisposition => "invalid_task_entry_disposition": error / none,
        // Workflow #373 NAV-6: an `interrupt_handled` or `interrupt_ambiguous` task fact out of
        // its bounds.
        InvalidTaskInterrupt => "invalid_task_interrupt": error / none,
        // Workflow #373 NAV-5: a `navigation_located` or `navigation_route_planned` task fact out
        // of its bounds.
        InvalidTaskNavigation => "invalid_task_navigation": error / none,
        InvalidTaskPhase => "invalid_task_phase": error / none,
        InvalidTaskEffect => "invalid_task_effect": error / none,
        InvalidTaskTerminal => "invalid_task_terminal": error / none,
        InvalidTaskFrameDimensions => "invalid_task_frame_dimensions": error / none,
        InvalidTaskRecognitionTargets => "invalid_task_recognition_targets": error / none,
        InvalidTaskCandidatePages => "invalid_task_candidate_pages": error / none,
        InvalidTaskStepIndex => "invalid_task_step_index": error / none,
        InvalidResourceAuthoringFingerprint => "invalid_resource_authoring_fingerprint": error / none,
        InvalidResourceAuthoringPaths => "invalid_resource_authoring_paths": error / none,
        InvalidResourceAuthoringPath => "invalid_resource_authoring_path": error / none,
        MissingResourceAuthoringFailureCode => "missing_resource_authoring_failure_code": error / none,
        UnexpectedResourceAuthoringFailureCode => "unexpected_resource_authoring_failure_code": error / none,
        InvalidResourceAuthoringToken => "invalid_resource_authoring_token": error / none,
        InvalidPolicyToken => "invalid_policy_token": error / none,
        InvalidPolicyDigest => "invalid_policy_digest": error / none,
        InvalidPolicyDispatchPosition => "invalid_policy_dispatch_position": error / none,
        InvalidPolicyReasonChain => "invalid_policy_reason_chain": error / none,
        InvalidPolicyApprovalFacts => "invalid_policy_approval_facts": error / none,
        InvalidPolicyActivitySample => "invalid_policy_activity_sample": error / none,
        InvalidPolicyBudgetReceipt => "invalid_policy_budget_receipt": error / none,
        InvalidPolicyExecutionTime => "invalid_policy_execution_time": error / none,
        InvalidPolicyFailureRecord => "invalid_policy_failure_record": error / none,
        InvalidPolicyPlanningSignalTime => "invalid_policy_planning_signal_time": error / none,
        InvalidPolicyDetectionBudgetPresence => "invalid_policy_detection_budget_presence": error / none,
        InvalidPolicyDetectionBudget => "invalid_policy_detection_budget": error / none,
        InvalidRuntimeInstanceBindingAction => "invalid_runtime_instance_binding_action": error / none,
        InvalidAdbPort => "invalid_adb_port": error / none,
        InvalidAdbHost => "invalid_adb_host": error / none,
        InvalidInstanceBindingDiscovery => "invalid_instance_binding_discovery": error / none,
        InvalidInstanceBindingDevice => "invalid_instance_binding_device": error / none,
        InvalidRuntimeFactRecordedAction => "invalid_runtime_fact_recorded_action": error / none,
        InvalidRuntimeFactInvalidatedAction => "invalid_runtime_fact_invalidated_action": error / none,
        InvalidRuntimeFactSnapshotAction => "invalid_runtime_fact_snapshot_action": error / none,
        InvalidPerformancePayload => "invalid_performance_payload": error / none,
        InvalidFactScopeBinding => "invalid_fact_scope_binding": error / none,
        InvalidFactPayload => "invalid_fact_payload": error / none,
        InvalidClientActionPayload => "invalid_client_action_payload": error / none,
        InvalidApprovalPayload => "invalid_approval_payload": error / none,
        InvalidPolicyPayload => "invalid_policy_payload": error / none,
        InvalidCatalogVersion => "invalid_catalog_version": error / none,
        InvalidCatalogTransition => "invalid_catalog_transition": error / none,
        InvalidCatalogTransitionLifecycle => "invalid_catalog_transition_lifecycle": error / none,
        InvalidReleaseStageLifecycle => "invalid_release_stage_lifecycle": error / none,
        InvalidReleaseTransitionLifecycle => "invalid_release_transition_lifecycle": error / none,
        InvalidAgentSessionLifecycle => "invalid_agent_session_lifecycle": error / none,
        // `invalid_policy_text` is retired in 0.12.181 (Workflow #378, the coordinator's ruling of
        // 12-20): A3 (ledger revision 3, before 0.12.0) took the detail text off a policy reason.
        InvalidCatalogHash => "invalid_catalog_hash": error / none,
        InvalidMonitorOutcome => "invalid_monitor_outcome": error / none,
        InvalidMonitorRecoveryCoordination => "invalid_monitor_recovery_coordination": error / none,
        InvalidSchedulerQueue => "invalid_scheduler_queue": error / none,
        InvalidLeaseTransfer => "invalid_lease_transfer": error / none,
        InvalidCapturePressure => "invalid_capture_pressure": error / none,
        InvalidCaptureDedupWindow => "invalid_capture_dedup_window": error / none,
        InvalidArtifactExport => "invalid_artifact_export": error / none,
        InvalidMonitorStateEvent => "invalid_monitor_state_event": error / none,
        InvalidResourceDeclarationOwner => "invalid_resource_declaration_owner": error / none,
        InvalidArtifactFailureOwner => "invalid_artifact_failure_owner": error / none,
        InvalidArtifactFailureStage => "invalid_artifact_failure_stage": error / none,
        InvalidRuntimeStateOwner => "invalid_runtime_state_owner": error / none,
        InvalidTouchResponseScope => "invalid_touch_response_scope": error / none,
        InvalidCaptureAcquireScope => "invalid_capture_acquire_scope": error / none,
        InvalidDeviceDiagnosticConfigOwner => "invalid_device_diagnostic_config_owner": error / none,
        ResourceDispositionSummaryMismatch => "resource_disposition_summary_mismatch": error / none,
        InvalidBackendOpenPhase => "invalid_backend_open_phase": error / none,
        InvalidPriorEpochClosePhase => "invalid_prior_epoch_close_phase": error / none,
        InvalidVendorStdioPhase => "invalid_vendor_stdio_phase": error / none,
        InvalidAdbRecoveryPhase => "invalid_adb_recovery_phase": error / none,
        InvalidFactSnapshotSetSkipped => "invalid_fact_snapshot_set_skipped": error / none,
        InvalidDeviceDiagnosticPhase => "invalid_device_diagnostic_phase": error / none,
        DeviceDiagnosticOwnerMismatch => "device_diagnostic_owner_mismatch": error / none,
        InvalidLifecycleFailureOwner => "invalid_lifecycle_failure_owner": error / none,
        InvalidCleanupCauseOwner => "invalid_cleanup_cause_owner": error / none,
        InvalidRuntimeLifecycleAction => "invalid_runtime_lifecycle_action": error / none,
        InvalidStateMigrationLifecycle => "invalid_state_migration_lifecycle": error / none,
        InvalidLedgerMigration => "invalid_ledger_migration": error / none,
        InvalidTaskSemanticPayload => "invalid_task_semantic_payload": error / none,
        InvalidCaptureSummary => "invalid_capture_summary": error / none,
        InvalidDeviceDiagnosticBudget => "invalid_device_diagnostic_budget": error / none,
        InvalidProviderStartupRecord => "invalid_provider_startup_record": error / none,
        InvalidDeviceSelfCheck => "invalid_device_self_check": error / none,
        InvalidRecoveryLadderPhase => "invalid_recovery_ladder_phase": error / none,
        InvalidOwnerUnlockDisposition => "invalid_owner_unlock_disposition": error / none,
        InvalidAdbTargetRecovery => "invalid_adb_target_recovery": error / none,
        InvalidAdbRecoveryAttempt => "invalid_adb_recovery_attempt": error / none,
        VendorStdioStepsExceeded => "vendor_stdio_steps_exceeded": error / none,
        VendorStdioResidueFactsExceeded => "vendor_stdio_residue_facts_exceeded": error / none,
        InvalidDiagnosticSignature => "invalid_diagnostic_signature": error / none,
        ArtifactRetentionDraftInvalid => "artifact_retention_draft_invalid": error / none,
        ArtifactRetentionLinkConflict => "artifact_retention_link_conflict": error / none,
        ScheduledRecoveryLinkMissing => "scheduled_recovery_link_missing": error / none,
        ScheduledRecoveryLinkConflict => "scheduled_recovery_link_conflict": error / none,
        TaskGeometryIdentityMismatch => "task_geometry_identity_mismatch": error / none,
        TaskEffectFrameIdentityMissing => "task_effect_frame_identity_missing": error / none,
        TaskTimingIdentityMismatch => "task_timing_identity_mismatch": error / none,
        InvalidArtifactByteCount => "invalid_artifact_byte_count": error / none,
        ArtifactIdIssuanceFailed => "artifact_id_issuance_failed": error / none,
        ArtifactVerificationFailed => "artifact_verification_failed": error / none,
        InvalidProjectedArtifactReference => "invalid_projected_artifact_reference": error / none,
        InvalidBackendInputCheck => "invalid_backend_input_check": error / none,
        InvalidBackendOpenObservation => "invalid_backend_open_observation": error / none,
        InvalidAgentWakeTrigger => "invalid_agent_wake_trigger": error / none,
        InvalidAgentSessionBudget => "invalid_agent_session_budget": error / none,
        InvalidAgentCapabilityContract => "invalid_agent_capability_contract": error / none,
        InvalidAgentWake => "invalid_agent_wake": error / none,
        InvalidAgentSessionTime => "invalid_agent_session_time": error / none,
        InvalidAgentSession => "invalid_agent_session": error / none,
        InvalidAgentLedgerProjection => "invalid_agent_ledger_projection": error / none,
    }
}

crate::outcome_codes! {
    /// The refusals of `ProjectInterfaceError`.
    pub enum ProjectInterfaceCode {
        ProjectContractVersionUnsupported => "project_contract_version_unsupported": error / none,
        ProjectCompatibilityMatrixInvalid => "project_compatibility_matrix_invalid": error / none,
        UnsupportedProjectRequestSchema => "unsupported_project_request_schema": error / none,
        ProjectContractVersionsInvalid => "project_contract_versions_invalid": error / none,
        ProjectRequestSchemaContractMismatch => "project_request_schema_contract_mismatch": error / none,
        ProjectDecisionPageRequiresV2 => "project_decision_page_requires_v2": error / none,
        ProjectCurrentSourceInvalid => "project_current_source_invalid": error / none,
        ProjectSnapshotInvalid => "project_snapshot_invalid": error / none,
        ProjectCatalogIdentityMismatch => "project_catalog_identity_mismatch": error / none,
        ProjectIdentityInvalid => "project_identity_invalid": error / none,
        ProjectCatalogInvalid => "project_catalog_invalid": error / none,
        ProjectLedgerSnapshotInvalid => "project_ledger_snapshot_invalid": error / none,
        ProjectCurrentViewInvalid => "project_current_view_invalid": error / none,
        ProjectCurrentContractMismatch => "project_current_contract_mismatch": error / none,
        ProjectLegacyContractMismatch => "project_legacy_contract_mismatch": error / none,
        ProjectResponseEncodeFailed => "project_response_encode_failed": error / none,
        UnsupportedProjectResponseSchema => "unsupported_project_response_schema": error / none,
        ProjectResponseContractMismatch => "project_response_contract_mismatch": error / none,
        ProjectInstanceInvalid => "project_instance_invalid": error / none,
        ProjectFactInvalid => "project_fact_invalid": error / none,
        ProjectGoalInvalid => "project_goal_invalid": error / none,
        ProjectDecisionInvalid => "project_decision_invalid": error / none,
        ProjectApprovalInvalid => "project_approval_invalid": error / none,
        ProjectDiagnosticInvalid => "project_diagnostic_invalid": error / none,
        ProjectScopeInvalid => "project_scope_invalid": error / none,
        ProjectGoalMetricInvalid => "project_goal_metric_invalid": error / none,
    }
}

crate::outcome_codes! {
    /// The candidate projection contract's refusals.
    pub enum CandidateProjectionCode {
        CandidateProjectionBudgetExceeded => "candidate_projection_budget_exceeded": error / none,
        CandidateSetsBudgetExceeded => "candidate_sets_budget_exceeded": error / none,
        InvalidCandidateProjection => "invalid_candidate_projection": error / none,
        InvalidCandidateId => "invalid_candidate_id": error / none,
    }
}

crate::outcome_codes! {
    /// The refusals of `MonitorDecisionError`.
    pub enum MonitorDecisionCode {
        InvalidMonitorPage => "invalid_monitor_page": error / none,
        InvalidMonitorObservation => "invalid_monitor_observation": error / none,
        InvalidMonitorDecision => "invalid_monitor_decision": error / none,
        InvalidRuntimeMonitorInterval => "invalid_runtime_monitor_interval": error / none,
        InvalidRuntimeMonitorState => "invalid_runtime_monitor_state": error / none,
        RuntimeMonitorTimeOverflow => "runtime_monitor_time_overflow": error / none,
        RuntimeMonitorCountOverflow => "runtime_monitor_count_overflow": error / none,
        InvalidRuntimeMonitorInstanceStatus => "invalid_runtime_monitor_instance_status": error / none,
        InvalidRuntimeMonitorRegistry => "invalid_runtime_monitor_registry": error / none,
    }
}

crate::outcome_codes! {
    /// The failures of `IdentifierIssuer`.
    pub enum IdentifierIssuanceCode {
        IdentifierClockInvalid => "identifier_clock_invalid": error / none,
        IdentifierIssuerExhausted => "identifier_issuer_exhausted": error / none,
        IdentifierSequenceExhausted => "identifier_sequence_exhausted": error / none,
        IdentifierContractInvalid => "identifier_contract_invalid": error / none,
    }
}

crate::outcome_codes! {
    /// The refusals of the task flow declarations (`taskflow.rs`).
    pub enum TaskflowCode {
        TaskPhasesInvalid => "task_phases_invalid": error / declaration_error,
        TaskPhasesOutcomeInvalid => "task_phases_outcome_invalid": error / declaration_error,
        TaskPhasesDesignatedEffectInvalid => "task_phases_designated_effect_invalid": error / declaration_error,
        TaskPhasesOutcomeIncomplete => "task_phases_outcome_incomplete": error / declaration_error,
        TaskPhasesUnreachable => "task_phases_unreachable": error / declaration_error,
        TaskPhasesDesignatedEffectRepeated => "task_phases_designated_effect_repeated": error / declaration_error,
        TaskPhasesPostconditionMissing => "task_phases_postcondition_missing": error / declaration_error,
        OcrFieldsTextExtractionInvalid => "ocr_fields_text_extraction_invalid": error / declaration_error,
        OcrFieldsTextExtractionEvidenceInvalid => "ocr_fields_text_extraction_evidence_invalid": error / declaration_error,
        ResourceReadingIdInvalid => "resource_reading_id_invalid": error / declaration_error,
        ResourceReadingFactKeyInvalid => "resource_reading_fact_key_invalid": error / declaration_error,
        ResourceReadingPageIdInvalid => "resource_reading_page_id_invalid": error / declaration_error,
        ResourceReadingTargetIdInvalid => "resource_reading_target_id_invalid": error / declaration_error,
        ResourceReadingValueMaxInvalid => "resource_reading_value_max_invalid": error / declaration_error,
        ResourceReadingValueMinInvalid => "resource_reading_value_min_invalid": error / declaration_error,
        ResourceReadingMinimumConfidenceInvalid => "resource_reading_minimum_confidence_invalid": error / declaration_error,
        ResourceReadingValidForInvalid => "resource_reading_valid_for_invalid": error / declaration_error,
        ResourceReadingsCountInvalid => "resource_readings_count_invalid": error / declaration_error,
        ResourceReadingIdDuplicate => "resource_reading_id_duplicate": error / declaration_error,
        ResourceReadingFactKeyDuplicate => "resource_reading_fact_key_duplicate": error / declaration_error,
        // Workflow #390 READ-1: a mark's second reading key, the capacity of a fraction.
        ResourceReadingCapacityFactKeyInvalid => "resource_reading_capacity_fact_key_invalid": error / declaration_error,
        // Workflow #384 D2-S3: the `resource_adjustments` declaration.
        ResourceAdjustmentsCountInvalid => "resource_adjustments_count_invalid": error / declaration_error,
        ResourceAdjustmentIdInvalid => "resource_adjustment_id_invalid": error / declaration_error,
        ResourceAdjustmentIdDuplicate => "resource_adjustment_id_duplicate": error / declaration_error,
        ResourceAdjustmentFactKeyInvalid => "resource_adjustment_fact_key_invalid": error / declaration_error,
        ResourceAdjustmentFactKeyDuplicate => "resource_adjustment_fact_key_duplicate": error / declaration_error,
        ResourceAdjustmentOperationIdInvalid => "resource_adjustment_operation_id_invalid": error / declaration_error,
        ResourceAdjustmentTargetIdInvalid => "resource_adjustment_target_id_invalid": error / declaration_error,
        ResourceAdjustmentMarkMissing => "resource_adjustment_mark_missing": error / declaration_error,
        OcrFieldsZeroInputOutcomeInvalid => "ocr_fields_zero_input_outcome_invalid": error / declaration_error,
        OcrFieldsZeroInputPagesInvalid => "ocr_fields_zero_input_pages_invalid": error / declaration_error,
        OcrFieldsTextExtractionTypeInvalid => "ocr_fields_text_extraction_type_invalid": error / declaration_error,
        OcrFieldsBindingInvalid => "ocr_fields_binding_invalid": error / declaration_error,
        OcrFieldsRangeInvalid => "ocr_fields_range_invalid": error / declaration_error,
        OcrFieldsDictionarySchemaInvalid => "ocr_fields_dictionary_schema_invalid": error / declaration_error,
        OcrFieldsDictionaryAmbiguous => "ocr_fields_dictionary_ambiguous": error / declaration_error,
    }
}

crate::outcome_codes! {
    /// The refusals of a resource declaration diagnostic (`ResourceDeclarationRejection`).
    pub enum ResourceDeclarationCode {
        InvalidResourceDeclarationIdentity => "invalid_resource_declaration_identity": error / none,
        InvalidResourceDeclarationDiagnostic => "invalid_resource_declaration_diagnostic": error / none,
    }
}

crate::outcome_codes! {
    /// The refusals of the process installation check (`installation.rs`).
    pub enum InstallationCode {
        InstallExecutableUnavailable => "install_executable_unavailable": error / none,
        InstallProcessSlotMismatch => "install_process_slot_mismatch": error / none,
    }
}

crate::outcome_codes! {
    /// The fixed codes of the contract's `LabError` constructors.
    pub enum LabErrorCode {
        InstanceNotFound => "instance_not_found": error / none,
        DeviceError => "device_error": error / environment_fault,
    }
}

crate::outcome_codes! {
    /// Why the contract refused a PPOCR node-placement diagnostic report or a call's set of
    /// reports.
    pub enum PpocrDiagnosticCode {
        PpocrDiagnosticReportIdentityInvalid => "ppocr_diagnostic_report_identity_invalid": error / none,
        PpocrDiagnosticNodeSizeOverflow => "ppocr_diagnostic_node_size_overflow": error / none,
        PpocrDiagnosticNodeDetailInvalid => "ppocr_diagnostic_node_detail_invalid": error / none,
        PpocrDiagnosticJsonBoundOverflow => "ppocr_diagnostic_json_bound_overflow": error / none,
        PpocrDiagnosticReportBudgetExceeded => "ppocr_diagnostic_report_budget_exceeded": error / none,
        PpocrDiagnosticReportCountExceeded => "ppocr_diagnostic_report_count_exceeded": error / none,
        PpocrDiagnosticModelRepeated => "ppocr_diagnostic_model_repeated": error / none,
    }
}

crate::outcome_codes! {
    /// Why the Lab page projection (`page_projection.rs`) marks an element blocked or a target
    /// missing: the `blocked_reason` of an element and the `reason` of a missing target.
    pub enum PageProjectionCode {
        TargetNotMatched => "target_not_matched": error / none,
        MatchedTemplateRectUnavailable => "matched_template_rect_unavailable": error / none,
        DynamicTargetNotEvaluated => "dynamic_target_not_evaluated": error / none,
        TargetNotRecognizable => "target_not_recognizable": error / none,
        TargetNotEvaluated => "target_not_evaluated": error / none,
        TargetEvaluationAmbiguous => "target_evaluation_ambiguous": error / none,
        InvalidFrameGeometry => "invalid_frame_geometry": error / none,
        // #411 Lab L2: an element whose click is a segmented drag.
        GestureNotProjectable => "gesture_not_projectable": error / none,
    }
}

crate::outcome_codes! {
    /// Workflow #501 P1 (`contracts/external-proxy.md`): an external runner's stream that breaks
    /// the line protocol, its reason the word of `external_proxy::Refusal`, and a request of the
    /// closed set the Runtime does not do on this instance. Registered ahead of the host that
    /// serves the protocol and emits them. Workflow #501 P2 (the host of the `proxy` form): a
    /// `proxy` runner on an instance whose backend that form does not serve, and a proxy input
    /// not decided on the last frame the Runtime handed the program.
    pub enum ExternalProxyCode {
        ExternalProxyProtocolInvalid => "external_proxy_protocol_invalid": error / declaration_error,
        ExternalProxyRequestUnsupported => "external_proxy_request_unsupported": warning / none,
        ExternalProxyBackendUnsupported => "external_proxy_backend_unsupported": error / declaration_error,
        ExternalProxyInputFrameStale => "external_proxy_input_frame_stale": error / declaration_error,
    }
}

crate::outcome_locations! {
    /// Operations that two or more owning crates name with one meaning (brief-a2a.md D3): the
    /// client's request and the host's handling of it, or a store operation both name; and the
    /// stages the kernel's provider defaults and the host both emit, or the contract emits itself
    /// (Workflow #378 A2-P). Registered once, here.
    pub enum ContractLocation {
        AcquireLease => "acquire_lease",
        AdmitContainedObservation => "admit_contained_observation",
        ApplyResourceTargets => "apply_resource_targets",
        AssessPredictiveMaintenance => "assess_predictive_maintenance",
        CancelContainedTask => "cancel_contained_task",
        CancelQueuedLease => "cancel_queued_lease",
        CaptureSequence => "capture_sequence",
        CompactOwnerFile => "compact_owner_file",
        CompileProposal => "compile_proposal",
        ControlEmulatorInstance => "control_emulator_instance",
        ControlInstance => "control_instance",
        DebugPackage => "debug_package",
        // `declare_governance_identity` is retired in 0.12.180 (Workflow #378, the coordinator's
        // ruling of 12-20): its request kind went in 0.12.63 (Workflow #434 LAB-6S4a).
        DiagnosticSignatures => "diagnostic_signatures",
        DiscoverInstances => "discover_instances",
        ExportEvidence => "export_evidence",
        ImportSegmentLedger => "import_segment_ledger",
        InstallTransition => "install_transition",
        ObserveForegroundApplication => "observe_foreground_application",
        /// Workflow #515 FOCUS-READ: the read of each display's window focus, as the kernel's
        /// provider default and the host's registry name it.
        ObserveWindowFocus => "observe_window_focus",
        ObserveReadonly => "observe_readonly",
        OpenCapturePipeline => "open_capture_pipeline",
        OpenRuntimeState => "open_runtime_state",
        PauseScheduling => "pause_scheduling",
        PollQueuedLease => "poll_queued_lease",
        PrepareStrategicReport => "prepare_strategic_report",
        ProjectPolicyForward => "project_policy_forward",
        ProjectPolicyInputIdentity => "project_policy_input_identity",
        PromoteProposal => "promote_proposal",
        PublishFact => "publish_fact",
        PublishFacts => "publish_facts",
        QueryRuntimeEvents => "query_runtime_events",
        /// Workflow #468 S4b (`runtime-client` 32): a `QueryRuns` page, as the client's request and
        /// the host's handling of it name it.
        QueryRuntimeRuns => "query_runtime_runs",
        QueueLease => "queue_lease",
        /// The console's live view, S0 (`runtime-client` 34): the four requests of a view, as the
        /// client's request and the host's handling of it name each.
        LiveViewOpen => "live_view_open",
        LiveViewRenew => "live_view_renew",
        LiveViewClose => "live_view_close",
        LiveViewStatus => "live_view_status",
        LiveViewControl => "live_view_control",
        ReadInstanceState => "read_instance_state",
        ReadLedgerViews => "read_ledger_views",
        ReadProjectedArtifactRange => "read_projected_artifact_range",
        ReadRuntimeMaterial => "read_runtime_material",
        ReadSuspensionConfig => "read_suspension_config",
        /// Realtime S2 (`runtime-client` 33): a `RealtimeControl`, as the client's request and the
        /// host's handling of it name it.
        RealtimeControl => "realtime_control",
        RebindDiscoveredEndpoint => "rebind_discovered_endpoint",
        RecognizeArtifact => "recognize_artifact",
        RecordApprovalDecision => "record_approval_decision",
        RecordCaptureRecognition => "record_capture_recognition",
        RecordClientAction => "record_client_action",
        RecordRuntimeDebugEvent => "record_runtime_debug_event",
        RecoverOwnerCompaction => "recover_owner_compaction",
        RecoverPolicyExecution => "recover_policy_execution",
        RegisterDiagnosticSignature => "register_diagnostic_signature",
        ReleaseLabPin => "release_lab_pin",
        ReleaseLease => "release_lease",
        RenewLease => "renew_lease",
        RequestRuntimeShutdown => "request_runtime_shutdown",
        ResourceTargetView => "resource_target_view",
        ResumeScheduling => "resume_scheduling",
        RetireDiagnosticSignature => "retire_diagnostic_signature",
        RunContainedTask => "run_contained_task",
        SampleCapacity => "sample_capacity",
        SubscribeRuntimeEvents => "subscribe_runtime_events",
        /// A pause lifted by hand (since 0.12.183; `runtime-client` 36): a `LiftTaskPause`, as the
        /// client's request, the host's handling of it and the Lab's row name it.
        TaskPauseLift => "task_pause_lift",
        /// Workflow #285 (since 0.12.206; `runtime-client` 56): a `LedgerHold`, as the client's
        /// request, the host's handling of it and the Lab's rows name it.
        LedgerHold => "ledger_hold",
        /// Workflow #285 (since 0.12.206; `runtime-client` 56): a `LedgerHoldView`, the read of every
        /// hold.
        LedgerHoldView => "ledger_hold_view",
        /// Workflow #285 (since 0.12.206; `runtime-client` 58): a `ReclaimedRuns`, the read of what was
        /// reclaimed of some runs' records, as the client's request and the host's handling of it.
        ReclaimedRuns => "query_reclaimed_runs",
        WriteStateDocument => "write_state_document",
        InstanceDiscoveryUnsupported => "instance_discovery_unsupported",
        ApplicationForegroundUnsupported => "application_foreground_unsupported",
        ResourceDeclarationPrepare => "resource_declaration_prepare",
        /// An instance's connection preparation: the client's operation that waits for it and
        /// the stage a recovery ladder's trigger names (Workflow #387 D1c).
        ConnectionPreparation => "connection_preparation",
        /// Workflow #429 R-7a (register §1.233): the player hold's two requests, as the client
        /// sends them and the host answers them.
        AcquirePlayerHold => "acquire_player_hold",
        ReleasePlayerHold => "release_player_hold",
    }
}
