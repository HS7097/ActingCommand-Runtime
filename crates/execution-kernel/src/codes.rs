// SPDX-License-Identifier: AGPL-3.0-only

//! The execution kernel's outcome codes and locations (Workflow #378 A2d). Every entry is listed
//! in the fragment `contracts/outcome-codes/execution-kernel.json`; the outcome guard (G1) checks
//! both directions. Spellings several owners use with one meaning are the contract's
//! (`actingcommand_contract::codes::SharedCode`, `ContractLocation`, ...), and the kernel's error
//! types carry those as well. A recovery node's failure, an environment refusal and a guard
//! target left unevaluated carry registered codes (Workflow #378 A2-P); a node that
//! succeeded and a guard target that was evaluated carry none.

actingcommand_contract::outcome_codes! {
    /// The kernel's codes: execution sessions, contained tasks, offline simulation, online
    /// observation, run and drive decisions.
    pub enum ExecutionKernelCode {
        // Execution sessions and the kernel (`ExecutionKernelError`).
        ExecutionInstanceUnknown => "execution_instance_unknown": error / none,
        ExecutionInstanceIdentityMismatch => "execution_instance_identity_mismatch": error / none,
        ExecutionKernelClosed => "execution_kernel_closed": error / none,
        ExecutionKernelStatePoisoned => "execution_kernel_state_poisoned": error / none,
        ExecutionSessionSpawnFailed => "execution_session_spawn_failed": error / none,
        ExecutionSessionPanicked => "execution_session_panicked": error / none,
        ExecutionSessionStatePoisoned => "execution_session_state_poisoned": error / none,
        ExecutionSessionClosed => "execution_session_closed": error / none,
        ExecutionSessionUnavailable => "execution_session_unavailable": error / none,
        ExecutionSessionResponseLost => "execution_session_response_lost": error / none,
        ExecutionSessionClosePending => "execution_session_close_pending": error / none,
        ExecutionSessionCloseInProgress => "execution_session_close_in_progress": error / none,
        ExecutionSessionGenerationExhausted => "execution_session_generation_exhausted": error / none,
        ExecutionResourceCloseIncomplete => "execution_resource_close_incomplete": error / none,
        ExecutionEndpointRebindSessionOpen => "execution_endpoint_rebind_session_open": error / none,
        ExecutionEndpointRebindFailed => "execution_endpoint_rebind_failed": error / none,
        PreparationDeadlineExceeded => "preparation_deadline_exceeded": error / budget_or_permission,
        // Device backends of a session.
        // Workflow #387 D1c-F: a validated action whose plan fails to prepare (Runtime-internal).
        InputPlanPreparationFailed => "input_plan_preparation_failed": error / none,
        InputBackendMissing => "input_backend_missing": error / none,
        InputBackendCloseFailed => "input_backend_close_failed": error / stability_warning,
        InputFrameCaptureMismatch => "input_frame_capture_mismatch": error / none,
        InputFrameNotCommitted => "input_frame_not_committed": error / none,
        InputFrameSessionMissing => "input_frame_session_missing": error / none,
        CaptureBackendMissing => "capture_backend_missing": error / none,
        CaptureBackendCloseFailed => "capture_backend_close_failed": error / stability_warning,
        NemuInputFrameSourceMissing => "nemu_input_frame_source_missing": error / none,
        NemuInputFencingRequired => "nemu_input_fencing_required": error / none,
        NemuSessionCloseFailed => "nemu_session_close_failed": error / stability_warning,
        ApplicationFrameInvalidationFailed => "application_frame_invalidation_failed": error / none,
        ApplicationResourceCloseRequired => "application_resource_close_required": error / none,
        ApplicationAdbBaselineFailed => "application_adb_baseline_failed": error / environment_fault,
        // Capture geometry reads.
        CaptureGeometryKernelBusy => "capture_geometry_kernel_busy": error / none,
        CaptureGeometryKernelClosed => "capture_geometry_kernel_closed": error / none,
        CaptureGeometrySessionMissing => "capture_geometry_session_missing": error / none,
        CaptureGeometrySessionChanged => "capture_geometry_session_changed": error / none,
        CaptureGeometrySessionBusy => "capture_geometry_session_busy": error / none,
        CaptureGeometrySessionClosed => "capture_geometry_session_closed": error / none,
        CaptureGeometryQueueFull => "capture_geometry_queue_full": error / none,
        CaptureGeometryDeadlineElapsed => "capture_geometry_deadline_elapsed": error / environment_fault,
        CaptureGeometryReadFailed => "capture_geometry_read_failed": error / environment_fault,
        // Monitor observations.
        MonitorObservationInvalid => "monitor_observation_invalid": error / none,
        MonitorObservationUnavailable => "monitor_observation_unavailable": error / none,
        // Contained task admission (`ContainedTaskError`).
        ContainedTaskAdmissionFailed => "contained_task_admission_failed": error / declaration_error,
        ContainedTaskVisionProviderMissing => "contained_task_vision_provider_missing": error / declaration_error,
        ContainedTaskVisionProviderFailed => "contained_task_vision_provider_failed": error / environment_fault,
        ResourceDeclarationDiagnosticInvalid => "resource_declaration_diagnostic_invalid": error / none,
        BundleMaintenanceInvalid => "bundle_maintenance_invalid": error / none,
        ContainedTaskControlMissing => "contained_task_control_missing": error / declaration_error,
        ContainedTaskControlInvalid => "contained_task_control_invalid": error / declaration_error,
        ContainedTaskResolutionInvalid => "contained_task_resolution_invalid": error / declaration_error,
        ContainedTaskProgramInvalid => "contained_task_program_invalid": error / declaration_error,
        ContainedTaskPhasesInvalid => "contained_task_phases_invalid": error / declaration_error,
        ContainedTaskPageSetMissing => "contained_task_page_set_missing": error / declaration_error,
        ContainedTaskPageSetInvalid => "contained_task_page_set_invalid": error / declaration_error,
        ContainedTaskRecognitionPackMissing => "contained_task_recognition_pack_missing": error / declaration_error,
        ContainedTaskRecognitionInvalid => "contained_task_recognition_invalid": error / declaration_error,
        ContainedTaskRecognitionTargetRegionInvalid => "contained_task_recognition_target_region_invalid": error / declaration_error,
        ContainedTaskRecognitionTargetsUnavailable => "contained_task_recognition_targets_unavailable": error / none,
        ContainedTaskOperationMissing => "contained_task_operation_missing": error / declaration_error,
        ContainedTaskOperationInvalid => "contained_task_operation_invalid": error / declaration_error,
        ContainedTaskDestinationConflict => "contained_task_destination_conflict": error / declaration_error,
        ContainedTaskPrimitiveUnsupported => "contained_task_primitive_unsupported": error / declaration_error,
        ContainedTaskGuardMissing => "contained_task_guard_missing": error / declaration_error,
        ContainedTaskGuardInvalid => "contained_task_guard_invalid": error / declaration_error,
        ContainedTaskGuardTargetMissing => "contained_task_guard_target_missing": error / declaration_error,
        ContainedTaskGuardTargetInvalid => "contained_task_guard_target_invalid": error / declaration_error,
        ContainedTaskRecoveryMissing => "contained_task_recovery_missing": error / declaration_error,
        ContainedTaskRecoveryInvalid => "contained_task_recovery_invalid": error / declaration_error,
        ContainedTaskSamplingInvalid => "contained_task_sampling_invalid": error / declaration_error,
        ContainedTaskOutcomeDeclarationInvalid => "contained_task_outcome_declaration_invalid": error / declaration_error,
        ContainedTaskOutcomeDeclarationIncomplete => "contained_task_outcome_declaration_incomplete": error / declaration_error,
        // Workflow #390 OUT-2: a designated effect's cap names an instance fact that gave no cap
        // (keys `pack_operation_id`, `fact_key`; `unknown_reason`, or `count` and `limit_count`).
        ContainedTaskDesignatedEffectCapUnresolved => "contained_task_designated_effect_cap_unresolved": error / declaration_error,
        // Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"): a run
        // holds no value of a variable its package declares only a rule gives, which has no
        // default (keys `package_id`, `variable_name`); refused before any input.
        ContainedTaskVariableValueMissing => "contained_task_variable_value_missing": error / declaration_error,
        ContainedTaskResourceReadingInvalid => "contained_task_resource_reading_invalid": error / declaration_error,
        ContainedTaskLinearInvalid => "contained_task_linear_invalid": error / declaration_error,
        ContainedTaskSelectInvalid => "contained_task_select_invalid": error / declaration_error,
        ContainedTaskSelectPolicyMissing => "contained_task_select_policy_missing": error / declaration_error,
        ContainedTaskSelectPolicyInvalid => "contained_task_select_policy_invalid": error / declaration_error,
        ContainedTaskSelectPolicyMismatch => "contained_task_select_policy_mismatch": error / declaration_error,
        ContainedTaskRequiresScheduler => "contained_task_requires_scheduler": error / none,
        /// Error. The run used up its step budget (`max_steps`; a stability declaration's step
        /// limit is the same budget) before it ended (#411 A28).
        ContainedTaskStepBudgetExhausted => "contained_task_step_budget_exhausted": error / budget_or_permission,
        ContainedTaskHomeEntryNotRequired => "contained_task_home_entry_not_required": error / none,
        // Workflow #373 NAV-3b: a task's entry page set is refused (key `entry_problem`).
        ContainedTaskEntryPagesInvalid => "contained_task_entry_pages_invalid": error / declaration_error,
        // Contained task prerequisites and entry.
        ContainedTaskPrerequisiteUnbound => "contained_task_prerequisite_unbound": error / declaration_error,
        ContainedTaskPrerequisiteCycle => "contained_task_prerequisite_cycle": error / declaration_error,
        ContainedTaskPrerequisiteDepthExceeded => "contained_task_prerequisite_depth_exceeded": error / declaration_error,
        ContainedTaskPrerequisiteMismatch => "contained_task_prerequisite_mismatch": error / declaration_error,
        ContainedTaskPrerequisiteEntryUnmatched => "contained_task_prerequisite_entry_unmatched": error / pack_logic_mismatch,
        ContainedTaskReturnHomeEntryUnmatched => "contained_task_return_home_entry_unmatched": error / pack_logic_mismatch,
        ContainedTaskLinearEntryUnmatched => "contained_task_linear_entry_unmatched": error / pack_logic_mismatch,
        // Contained task execution.
        ContainedTaskTimeout => "contained_task_timeout": error / budget_or_permission,
        ContainedTaskRecordBoundary => "contained_task_record_boundary": error / none,
        ContainedTaskFrameInvalid => "contained_task_frame_invalid": error / environment_fault,
        // Workflow #392 DA-2a: `contained_task_frame_resolution_mismatch` is retired; the display
        // adapter's frame gate refuses a frame it cannot map with `display_map_unresolved`.
        ContainedTaskInputOutOfBounds => "contained_task_input_out_of_bounds": error / declaration_error,
        ContainedTaskRecognitionConflict => "contained_task_recognition_conflict": error / pack_logic_mismatch,
        ContainedTaskGuardRefused => "contained_task_guard_refused": error / pack_logic_mismatch,
        // Workflow #390 EXEC-1: every candidate operation of the page was passed over (keys
        // `page_id`, `count`).
        ContainedTaskOperationCandidatesExhausted => "contained_task_operation_candidates_exhausted": error / pack_logic_mismatch,
        // #411 B16 part 1: an operation reached its per-run cap and its keyed `on_max_runs` ended
        // the run Completed (keys `pack_operation_id`, `count`, `limit_count`, `page_id`,
        // `outcome_key`); the outcome of `task.operation_capped`.
        ContainedTaskOperationRunsCapped => "contained_task_operation_runs_capped": info / none,
        // #412 Lab B-3 S1: the kernel's refusals of a declared operation a Lab operation names
        // (keys `pack_operation_id`, and `lab_operation_problem` for the unsupported one), and a
        // declared operation's first frame on another page than its own (keys
        // `pack_operation_id`, `page_id`, `page_ids`). Workflow #469 V0 (register §1.386): the
        // page mismatch's class is `pack_logic_mismatch`, the screen differing from the
        // declaration; only a Lab operation raises it, and its failure reaches no ladder trigger.
        ContainedTaskDeclaredOperationUnknown => "contained_task_declared_operation_unknown": error / none,
        ContainedTaskDeclaredOperationUnsupported => "contained_task_declared_operation_unsupported": error / none,
        ContainedTaskDeclaredOperationPageMismatch => "contained_task_declared_operation_page_mismatch": error / pack_logic_mismatch,
        ContainedTaskStepUnconfirmed => "contained_task_step_unconfirmed": error / pack_logic_mismatch,
        ContainedTaskErrorPageReached => "contained_task_error_page_reached": error / pack_logic_mismatch,
        ContainedTaskLinearIntermediateUnobserved => "contained_task_linear_intermediate_unobserved": error / pack_logic_mismatch,
        ContainedTaskLinearApplicationUnconfirmed => "contained_task_linear_application_unconfirmed": error / pack_logic_mismatch,
        // Workflow #463 U1: a linear step's closing decision found a screen the package never
        // recorded, still and showing nothing the package declares for its whole bound (keys
        // `pack_operation_id`, `page_ids`, `attempts`; the host adds
        // `artifact_id`). The owner's ruling on board #463: the ladder starts at once, by
        // `pack_logic`, as for `page_confirmation_failed` (register §1.372).
        ContainedTaskLinearUnrecordedScreen => "contained_task_linear_unrecorded_screen": error / pack_logic_mismatch,
        // Workflow #463 KP-1: the run of a linear package with a key step on an instance whose input
        // does not send that key, as its capability table declares; refused after `RunStarted` and
        // before any capture, input or effect intent (key `pack_operation_id`, the first key step).
        ContainedTaskLinearKeyUnsupported => "contained_task_linear_key_unsupported": error / declaration_error,
        // Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): the ends of a linear
        // external step (keys `pack_operation_id`, `external_runner`; `exit_code` of an exit with
        // another code than 0, `timeout_ms` of the limit reached). The runtime runs no external
        // step; an exit with 0 whose destination did not pass; the instance's backend gives no adb
        // path or device address an argument names; the process did not start; it started and did
        // not answer the Runtime's handshake as its rule says within its time; it ran to its
        // limit; it exited with another code than 0. A runner the configuration does not name and
        // a file of it missing or hashing otherwise end the step with the contract's shared
        // `external_runner_unknown` and `external_runner_hash_mismatch`, which the configuration's
        // recheck emits too.
        ContainedTaskLinearExternalUnsupported => "contained_task_linear_external_unsupported": error / declaration_error,
        ContainedTaskLinearExternalUnconfirmed => "contained_task_linear_external_unconfirmed": error / pack_logic_mismatch,
        ExternalRunUnsupportedBackend => "external_run_unsupported_backend": error / declaration_error,
        ExternalRunSpawnFailed => "external_run_spawn_failed": error / environment_fault,
        ExternalRunHandshakeFailed => "external_run_handshake_failed": error / environment_fault,
        ExternalRunTimedOut => "external_run_timed_out": error / environment_fault,
        ExternalRunExitNonzero => "external_run_exit_nonzero": error / pack_logic_mismatch,
        // Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"): an argument whose value,
        // once the runtime filled it, holds `://` or is no text an argument takes (key `index`, the
        // argument's place among the step's own); the wait for the started process failed while it
        // ran, and its process tree was ended and confirmed empty.
        ExternalRunArgumentRefused => "external_run_argument_refused": error / declaration_error,
        ExternalRunWaitFailed => "external_run_wait_failed": error / environment_fault,
        // Workflow #390 EXEC-2: a declared stability wait ended before its frames held (keys
        // `pack_operation_id`, `timeout_ms`).
        ContainedTaskInputStabilityUnconfirmed => "contained_task_input_stability_unconfirmed": error / pack_logic_mismatch,
        // Workflow #411 B12: a declared `still_frames` recheck ended before its frames held and
        // stayed still (keys `pack_operation_id`, `timeout_ms`).
        ContainedTaskInputStillUnconfirmed => "contained_task_input_still_unconfirmed": error / pack_logic_mismatch,
        ContainedTaskObservationStabilityUnconfirmed => "contained_task_observation_stability_unconfirmed": error / pack_logic_mismatch,
        PageConfirmationFailed => "page_confirmation_failed": error / pack_logic_mismatch,
        /// Warning (Workflow #384 D2-S2): a reading mark gave no reading; the run goes on (keys
        /// `reading_id`, `fact_key`, `reading_problem`).
        ContainedTaskResourceReadingUnresolved => "contained_task_resource_reading_unresolved": warning / none,
        /// Info (Workflow #503 LIST-A): how many positions a list reading that declares
        /// `others: pass_over` passed over (keys `reading_id`, `fact_key`, `count`).
        ContainedTaskResourceReadingPassedOver => "contained_task_resource_reading_passed_over": info / none,
        // Workflow #482 6b (`contracts/resource-readings.md`, "List readings", "A list that must be
        // read whole"): a list reading gave no reading, so its run fails at the step (keys
        // `reading_id`, `fact_key`, `reading_problem`, `count`, `stage`). READ-LOUD: every list
        // that does not declare `on_unresolved: warn`, a field list too (`frame_indices` in place
        // of `stage`).
        ContainedTaskListReadingUnresolved => "contained_task_list_reading_unresolved": error / pack_logic_mismatch,
        ContainedTaskStabilityComparisonFailed => "contained_task_stability_comparison_failed": error / environment_fault,
        ContainedTaskStabilityCounterInvalid => "contained_task_stability_counter_invalid": error / none,
        ContainedTaskStabilityCounterOverflow => "contained_task_stability_counter_overflow": error / none,
        // Recognition and candidate samples.
        RecognitionSamplesUnavailable => "recognition_samples_unavailable": error / none,
        RecognitionSamplingRuntimeUnsupported => "recognition_sampling_runtime_unsupported": error / none,
        RecognitionSampleBudgetInsufficient => "recognition_sample_budget_insufficient": error / budget_or_permission,
        RecognitionSampleDeadlineExceeded => "recognition_sample_deadline_exceeded": error / budget_or_permission,
        RecognitionSampleGeometryChanged => "recognition_sample_geometry_changed": error / environment_fault,
        CandidateSamplingRuntimeUnsupported => "candidate_sampling_runtime_unsupported": error / none,
        CandidateSampleBudgetInsufficient => "candidate_sample_budget_insufficient": error / budget_or_permission,
        CandidateSampleDeadlineExceeded => "candidate_sample_deadline_exceeded": error / budget_or_permission,
        CandidateSamplePageOrGeometryChanged => "candidate_sample_page_or_geometry_changed": error / pack_logic_mismatch,
        // Select steps (Workflow #308).
        SelectionStateUnavailable => "selection_state_unavailable": error / none,
        SelectionFactContextMismatch => "selection_fact_context_mismatch": error / none,
        SelectionEvaluationFailed => "selection_evaluation_failed": error / none,
        SelectionNotSelected => "selection_not_selected": error / none,
        SelectionPageChanged => "selection_page_changed": error / pack_logic_mismatch,
        SelectionProjectionMismatch => "selection_projection_mismatch": error / none,
        // Workflow #411 B4: a select step that confirms by its decision decided otherwise on
        // its confirmation frame.
        SelectionDecisionMismatch => "selection_decision_mismatch": error / pack_logic_mismatch,
        SelectionConfirmationCaptureFailed => "selection_confirmation_capture_failed": error / environment_fault,
        SelectPageMismatch => "select_page_mismatch": error / pack_logic_mismatch,
        // Workflow #308 SEL-L3: the scan session of a select step (frozen selector model S0 v2.1
        // §2.7; keys `stage`, `viewport_index` and each code's own values).
        SelectionScanStartUnconfirmed => "selection_scan_start_unconfirmed": error / pack_logic_mismatch,
        SelectionScanSettleIncomplete => "selection_scan_settle_incomplete": error / pack_logic_mismatch,
        SelectionScanAlignmentRejected => "selection_scan_alignment_rejected": error / pack_logic_mismatch,
        SelectionScanGapDetected => "selection_scan_gap_detected": error / pack_logic_mismatch,
        SelectionScanInstanceMissing => "selection_scan_instance_missing": error / pack_logic_mismatch,
        SelectionScanIdentityMismatch => "selection_scan_identity_mismatch": error / pack_logic_mismatch,
        SelectionScanEndUnconfirmed => "selection_scan_end_unconfirmed": error / pack_logic_mismatch,
        // Workflow #463 K-c: a scan that declares no end stopped moving before its early stop
        // held (the repeats that fail a scan with an end `selection_scan_end_unconfirmed`).
        SelectionScanEarlyStopUnreached => "selection_scan_early_stop_unreached": error / pack_logic_mismatch,
        SelectionScanPositionUnread => "selection_scan_position_unread": error / pack_logic_mismatch,
        SelectionScanBoundsExceeded => "selection_scan_bounds_exceeded": error / budget_or_permission,
        // Workflow #308 SEL-L3: a scan dry run needed a frame its saved sequence does not hold.
        SelectionScanReplayFrameMissing => "selection_scan_replay_frame_missing": error / none,
        // Workflow #308 SEL-L4b: a decision unknown instances could change, a scan's confirmation
        // of the chosen member, and an `expect_identity` (frozen selector model S0 v2.1 §2.7).
        SelectionResultBlocked => "selection_result_blocked": error / pack_logic_mismatch,
        SelectionIdentityUnconfirmed => "selection_identity_unconfirmed": error / pack_logic_mismatch,
        SelectionIdentityMismatch => "selection_identity_mismatch": error / pack_logic_mismatch,
        // Workflow #482 K1-S1 (`contracts/selection-graph.md`, "Passing over a name out of the
        // dictionary"): what a select step that declares `others: pass_over` passed over, a task
        // diagnostic row of the phase `select` (keys `pack_operation_id`, `count`;
        // `passed_over_slots`, `passed_over_positions`).
        /// Info. A select step that passes over judged its decision.
        SelectionPassedOver => "selection_passed_over": info / none,
        // Post-admission OCR.
        OcrFieldsMissing => "ocr_fields_missing": error / declaration_error,
        OcrFieldsDictionaryMissing => "ocr_fields_dictionary_missing": error / declaration_error,
        OcrFieldsDictionaryInvalid => "ocr_fields_dictionary_invalid": error / declaration_error,
        ContainedTaskPostAdmissionOcrInvalid => "contained_task_post_admission_ocr_invalid": error / declaration_error,
        ContainedTaskPostAdmissionOcrOutcomeMissing => "contained_task_post_admission_ocr_outcome_missing": error / declaration_error,
        ContainedTaskPostAdmissionOcrOutcomeInvalid => "contained_task_post_admission_ocr_outcome_invalid": error / declaration_error,
        ContainedTaskPostAdmissionOcrPageGateMissing => "contained_task_post_admission_ocr_page_gate_missing": error / declaration_error,
        ContainedTaskPostAdmissionOcrPageGateInvalid => "contained_task_post_admission_ocr_page_gate_invalid": error / declaration_error,
        ContainedTaskPostAdmissionOcrTargetInvalid => "contained_task_post_admission_ocr_target_invalid": error / declaration_error,
        // Workflow #396 REC-6 retired `contained_task_post_admission_ocr_target_in_page_gate`:
        // a page gate may name the targets its page collects.
        ContainedTaskPostAdmissionOcrTargetOutOfBounds => "contained_task_post_admission_ocr_target_out_of_bounds": error / declaration_error,
        ContainedTaskPostAdmissionOcrTruthMissing => "contained_task_post_admission_ocr_truth_missing": error / declaration_error,
        ContainedTaskPostAdmissionOcrTruthInvalid => "contained_task_post_admission_ocr_truth_invalid": error / declaration_error,
        ContainedTaskPostAdmissionOcrTruthMismatch => "contained_task_post_admission_ocr_truth_mismatch": error / declaration_error,
        ContainedTaskPostAdmissionOcrLimitExceeded => "contained_task_post_admission_ocr_limit_exceeded": error / budget_or_permission,
        ContainedTaskPostAdmissionOcrCandidateWorkExceeded => "contained_task_post_admission_ocr_candidate_work_exceeded": error / budget_or_permission,
        ContainedTaskPostAdmissionOcrObservationMissing => "contained_task_post_admission_ocr_observation_missing": error / none,
        ContainedTaskPostAdmissionOcrEvidenceMismatch => "contained_task_post_admission_ocr_evidence_mismatch": error / none,
        // Offline simulation (`OfflineSimulationError`, `OfflineDecision::Refused`).
        OfflineFixtureExhausted => "offline_fixture_exhausted": error / none,
        OfflineDecisionFingerprintFailed => "offline_decision_fingerprint_failed": error / none,
        OfflineSimulationExecutedStepInvariant => "offline_simulation_executed_step_invariant": error / none,
        OfflineSimulationEffectIntentMissing => "offline_simulation_effect_intent_missing": error / none,
        OfflineSimulationConfirmationFrameMissing => "offline_simulation_confirmation_frame_missing": error / none,
        OfflineSimulationFrameCopyFailed => "offline_simulation_frame_copy_failed": error / none,
        OfflineSimulationActionMismatch => "offline_simulation_action_mismatch": error / none,
        OfflineSimulationMultipleEffects => "offline_simulation_multiple_effects": error / none,
        // Online page observation (`OnlineObservationError`) and its evidence rows.
        ObservationContainmentFailed => "observation_containment_failed": error / none,
        ObservationResourcesInvalid => "observation_resources_invalid": error / none,
        ObservationFrameInvalid => "observation_frame_invalid": error / none,
        ObservationFactFailed => "observation_fact_failed": error / none,
        ObservationProjectionFailed => "observation_projection_failed": error / none,
        EarlierTargetFailed => "earlier_target_failed": info / none,
        // Run and drive decisions (`RunDecisionError`, `DriveDecisionError`).
        RunDecisionInvalid => "run_decision_invalid": error / none,
        RunTransitionInvalid => "run_transition_invalid": error / none,
        DrivePlanInvalid => "drive_plan_invalid": error / none,
        DrivePackageInvalid => "drive_package_invalid": error / declaration_error,
        // Recovery graph node outcomes.
        DetectFailed => "detect_failed": error / pack_logic_mismatch,
        ActionFailed => "action_failed": error / environment_fault,
        // Failure frame comparison (Workflow #336 L6).
        PngInvalid => "png_invalid": error / none,
        SizeChanged => "size_changed": info / none,
        DigestCellsChanged => "digest_cells_changed": info / none,
        // Environment state refusals (`EnvironmentStateErrorKind::code`).
        SchemaMismatch => "schema_mismatch": error / none,
        ScopeMismatch => "scope_mismatch": error / none,
        DetectorMismatch => "detector_mismatch": error / none,
        ResourceHashChanged => "resource_hash_changed": error / none,
        MissingKey => "missing_key": error / none,
        UnsafeValue => "unsafe_value": error / none,
        UnallowedValue => "unallowed_value": error / none,
        InvalidPointer => "invalid_pointer": error / none,
        UndeclaredKey => "undeclared_key": error / none,
        // Workflow #386 SR-0 (scheduling rules): registered ahead of the slices that emit them
        // (`contracts/scheduling-blackout.md`, `contracts/policy-suspension.md`,
        // `contracts/cost-commit.md`). The fragment also carries SR-0's texts and values for
        // the four sampling codes above, which SR-1 emits in their registered form (SR-1 retired
        // `recognition_sample_deadline_or_permission_lost`, replaced by
        // `recognition_sample_deadline_exceeded`). Begin.
        /// Error. Admission refused a task whose declared sampling exceeds the smaller of its
        /// step and task timeouts (keys `required_ms`, `limit_ms`, and `pack_operation_id`
        /// when one operation exceeds it; SR-1 emits it in place of the running
        /// `recognition_sample_budget_insufficient`). Workflow #469 V0 (register §1.386): its class
        /// is `declaration_error`, decided from the declarations without looking at the screen.
        RecognitionSampleBudgetInvalid => "recognition_sample_budget_invalid": error / declaration_error,
        /// Warning. A run recognised a page its task declares as the sign of a locked feature
        /// and stopped there, with no input (keys `fact_key`, `page_id`; SR-5b).
        ContainedTaskFeatureLocked => "contained_task_feature_locked": warning / planned_stop,
        /// Warning. Before the input of its declared entry-cost step, the run had too little
        /// time left and stopped with nothing spent (keys `required_ms`, `remaining_ms`,
        /// `step_id`; SR-10).
        CostCommitTimeInsufficient => "cost_commit_time_insufficient": warning / budget_or_permission,
        /// Error. A task package's `cost_commit` declaration breaks a rule (keys `package_id`,
        /// `field`; SR-10).
        CostCommitDeclarationInvalid => "cost_commit_declaration_invalid": error / declaration_error,
        // Workflow #386 SR-0. End.
        /// Info. The operation declares `unguarded_trusted_coordinate`, so its guard target is
        /// not evaluated: the task-diagnostic stream's unexecuted guard row (Workflow #378 A2-P).
        ContainedTaskGuardSkipped => "contained_task_guard_skipped": info / none,
        /// Warning. The observed page is not the guard's page, so the guard target is not
        /// evaluated: the task-diagnostic stream's unexecuted guard row; the run itself fails
        /// `contained_task_guard_refused` (Workflow #378 A2-P).
        ContainedTaskGuardPageMismatch => "contained_task_guard_page_mismatch": warning / none,
        /// Error. An environment detection value's confidence is below the declared minimum
        /// (`EnvironmentStateErrorKind::LowConfidence`; Workflow #378 A2-P).
        EnvironmentValueLowConfidence => "environment_value_low_confidence": error / none,
        /// Error. An environment detection value is older than its declared lifetime
        /// (`EnvironmentStateErrorKind::Expired`; Workflow #378 A2-P).
        EnvironmentValueExpired => "environment_value_expired": error / none,
        // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the three ends of a
        // linear loop, each a task diagnostic row of the phase `loop`, and the failure of a round
        // whose condition could not be judged (keys `pack_operation_id`, `page_id`, `count`,
        // `limit_count`, `rounds_source`; `required_ms` and `remaining_ms`, `failure_code`).
        /// Info. A round's condition was read on its frame and does not hold.
        ContainedTaskLoopConditionNotMet => "contained_task_loop_condition_not_met": info / none,
        /// Info. The rounds in effect were made.
        ContainedTaskLoopRoundsReached => "contained_task_loop_rounds_reached": info / none,
        /// Info. Before a round after the first, the task's time left is below `round_ms`.
        ContainedTaskLoopTimeShort => "contained_task_loop_time_short": info / none,
        /// Error. A round's `continue` could not be judged on its frame.
        ContainedTaskLoopConditionUnresolved => "contained_task_loop_condition_unresolved": error / none,
        // Workflow #506 S2, fix round 1 (ruling 2; `contracts/linear-steps.md`, "What a round
        // reads"): what a round of a loop that declares `reads` judged by, a task diagnostic row of
        // the phase `loop` (keys `pack_operation_id`, `page_id`, `count`, `round_readings`;
        // `observed_at_unix_ms`).
        /// Info. A round's readings were judged on a frame.
        ContainedTaskLoopRoundRead => "contained_task_loop_round_read": info / none,
        // Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): a run of a package whose
        // press step presses a dialog's maximum, in a run whose rounds' source is neither
        // `unbounded` nor `requested`; refused after `RunStarted` and before any capture, input or
        // effect intent (keys `pack_operation_id`, the step, and `rounds_source`, the source
        // found).
        /// Error. A maximum press in a run whose spending something may bound.
        ContainedTaskSpendUnboundedRefused => "contained_task_spend_unbounded_refused": error / declaration_error,
        // LINEAR-AGAIN (`contracts/linear-steps.md`, "Going again"): a round of a step plan's
        // `again` that came back to its page, a task diagnostic row of the phase `again`, and the
        // run's end once every round came back (keys `pack_operation_id`, the step after which the
        // page passed, `page_id`, `count`, `limit_count`).
        /// Info. A round of `again` came back to its page and the run goes again from its first.
        ContainedTaskAgainRoundNotTaken => "contained_task_again_round_not_taken": info / none,
        /// Warning. Every round of `again` came back to its page; the run ends there.
        ContainedTaskAgainRoundsExhausted => "contained_task_again_rounds_exhausted": warning / none,
    }
}

actingcommand_contract::outcome_locations! {
    /// The kernel's locations: the stages of an online page observation, the stage of the
    /// provider default's emulator control refusal (Workflow #378 A2-P), and the observation a
    /// sampling timeout ended (Workflow #386 SR-1).
    pub enum ExecutionKernelLocation {
        // Online page observation stages (`OnlineObservationError::stage`, evidence rows).
        LoadObservationResources => "load_observation_resources",
        DecodeObservationFrame => "decode_observation_frame",
        EncodeObservationFact => "encode_observation_fact",
        ProjectObservation => "project_observation",
        EvaluatePages => "evaluate_pages",
        EvaluatePage => "evaluate_page",
        EvaluatePageTarget => "evaluate_page_target",
        EvaluateRequestedTarget => "evaluate_requested_target",
        EmulatorControlSupport => "emulator_control_support",
        // Workflow #386 SR-1: the observation whose sampling timed out (the `stage` of
        // `recognition_sample_deadline_exceeded` and `candidate_sample_deadline_exceeded`).
        ObservationEntry => "observation_entry",
        ObservationBeforeInput => "observation_before_input",
        ObservationAfterInput => "observation_after_input",
        ObservationPageWait => "observation_page_wait",
        // Workflow #308 SEL-L3: the stages of a select step's scan session (the `stage` of the
        // `selection_scan_` codes, frozen selector model S0 v2.1 §2.7).
        SelectScanStart => "select_scan_start",
        SelectScanSettle => "select_scan_settle",
        SelectScanAlign => "select_scan_align",
        SelectScanObserve => "select_scan_observe",
        SelectScanEnd => "select_scan_end",
        SelectScanDecide => "select_scan_decide",
        // Workflow #308 SEL-L4b: a select step's decision, the return to its chosen member, the
        // member's confirmation and the destination's `expect_identity` (S0 v2.1 §2.7).
        SelectDecide => "select_decide",
        SelectReturn => "select_return",
        SelectConfirm => "select_confirm",
        SelectExpectIdentity => "select_expect_identity",
        // Workflow #428 S168-4: a `read_list` step's scan (the `stage` of a scan failure that
        // ends a list reading's run; contracts/resource-readings.md, "List readings").
        ReadList => "read_list",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Which rule of a contained task's program refused it at admission (vocabulary
    /// `program_problem`, Workflow #411 A39): the value of `contained_task_program_invalid` where
    /// the refusal names its rule.
    pub enum ProgramProblem: "program_problem" {
        /// The task declares no operation, which only a zero-input fields task of task schema
        /// `0.8` or `0.9` without recovery may (contracts/ocr-fields.md).
        OperationsEmpty => "operations_empty",
        // #411 B36/B19 (A35-S3): the rules of a wait step and of a confirmation's wait page
        // (contracts/resource-declarations.md, "Wait steps and wait pages").
        /// A wait step declares a member it never takes: an input or its guard, a retry, a
        /// delay, an observation window, or a wait page of its own.
        WaitMemberRefused => "wait_member_refused",
        /// A wait step's `from` is not one page of the package, or is a target page or an error
        /// page.
        WaitFromInvalid => "wait_from_invalid",
        /// A wait step declares no destination (`to` or `expect_after`).
        WaitDestinationMissing => "wait_destination_missing",
        /// A wait step's or a wait page's `max_ms` is outside 1..=1800000.
        WaitMaxInvalid => "wait_max_invalid",
        /// A wait step is a designated operation or a member of a designated effect set.
        WaitDesignated => "wait_designated",
        /// A wait step's `on_timeout` names no mapping of the task's scheduling outcome that
        /// lists the step's `from` page.
        WaitTimeoutUnmapped => "wait_timeout_unmapped",
        /// The mapping a wait step's `on_timeout` names does not declare `busy`.
        WaitTimeoutNotBusy => "wait_timeout_not_busy",
        /// A confirmation's wait page is not one page of the package, or is a destination of its
        /// operation or an error page.
        WaitPageInvalid => "wait_page_invalid",
        // STORE-FG-1 (since 0.12.29; design-store-fg §2.3, §2.4, §2.5, §3): the cross-checks of a
        // control declaration's `store_update` (contracts/resource-declarations.md, "Store update
        // packages"); the refused member is in `control.json`.
        /// A store operation names no operation of the task, or one whose effect is no click
        /// that draws a tap (`point`, `rect`, `specific_rect`, `target`, `target_center`,
        /// `offset`), or one whose `from` is not one page of the package, or one without a guard
        /// on its `from` page (no `guard`, or `unguarded_trusted_coordinate`).
        StoreOperationInvalid => "store_operation_invalid",
        /// A store operation's proof target is no OCR target with an `expected` text, or does not
        /// stand directly in the `required` list of the operation's `from` page.
        StoreProofInvalid => "store_proof_invalid",
        /// A store update package declares no `application` operation that launches or restarts
        /// the assigned application.
        StoreWayBackMissing => "store_way_back_missing",
        // ACT-4 (Workflow #407, since 0.12.37): the targets of an `expect_after`'s
        // `target_present` and `target_gone` (contracts/resource-declarations.md, "Final-state
        // targets"); the refused member is the list entry.
        /// A target stands in both lists, or twice in one.
        ExpectTargetsOverlap => "expect_targets_overlap",
        /// A target names no target of the package's recognition pack.
        ExpectTargetUnknown => "expect_target_unknown",
        /// A target is not judged on one frame: no template, colour or colour share target, or one
        /// under target consensus.
        ExpectTargetKind => "expect_target_kind",
        /// A target stands in the rules of neither the operation's `from` page nor one of its
        /// destinations, directly or as a member of a check there.
        ExpectTargetUnreachable => "expect_target_unreachable",
        // Workflow #407 LOAD-2 (since 0.12.37): an `expect_after`'s `loading`
        // (contracts/resource-declarations.md, "Loading pages"); the refused member is in the
        // operation's `expect_after`.
        /// `loading` is `off` beside a wait page, or names `max_ms` beside a wait page's.
        LoadingConflict => "loading_conflict",
        /// An entry of `loading.except` names no loading page the package inherits, or repeats
        /// one.
        LoadingExceptUnknown => "loading_except_unknown",
        /// An entry of `loading.add` is not one page of the package, repeats one, or (page graph)
        /// is the operation's `from` page, one of its destinations or an error page.
        LoadingPageInvalid => "loading_page_invalid",
        /// Workflow #407 LOAD-4 (since 0.12.38): the confirmation has loading pages and no limit
        /// is named for them: no `loading.max_ms`, no wait page and no loading copy in the
        /// package.
        LoadingMaxMissing => "loading_max_missing",
        // MARK-LOUD ML8 (since 0.12.161): the public checks of a task declaration against its
        // schema and its package's control declaration (`TaskProgram::validate`); the refused
        // member is in the task declaration.
        /// The task declaration's `schema_version` is none this Runtime reads.
        SchemaVersionUnknown => "schema_version_unknown",
        /// `post_admission_ocr` is absent where the task's schema requires it (0.7, 0.8), declared
        /// where its schema has none (0.3 to 0.6), or not of its schema's form.
        PostAdmissionOcrInvalid => "post_admission_ocr_invalid",
        /// `entry_page` names a set of pages in a task schema before 0.9.
        EntryPageSetUnsupported => "entry_page_set_unsupported",
        /// `task_id` is not the control declaration's `entry_task_id`.
        TaskIdMismatch => "task_id_mismatch",
        /// `game` is not the control declaration's `game`.
        GameMismatch => "game_mismatch",
        /// `server_scope` lists servers and not the control declaration's `server`.
        ServerOutOfScope => "server_out_of_scope",
        /// `coordinate_space` is not the control declaration's `resolution` (its width or its
        /// height).
        CoordinateSpaceMismatch => "coordinate_space_mismatch",
        /// An entry of `error_pages` is empty or blank.
        ErrorPageBlank => "error_page_blank",
        /// `timeout_ms` is declared in a task schema before 0.7, or is not the control
        /// declaration's `timeout_ms`.
        TimeoutMismatch => "timeout_mismatch",
        /// `max_steps` is declared in a task schema before 0.7, is outside 1..=1000, or is not
        /// the control declaration's `max_steps`.
        MaxStepsMismatch => "max_steps_mismatch",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #407 LOAD-3 (vocabulary `loading_event`, since 0.12.37;
    /// contracts/resource-declarations.md, "Loading pages"): what a frame of a wait did with the
    /// package's loading pages, the value of the host's `contained_task_loading_recorded`.
    pub enum LoadingEventKind: "loading_event" {
        /// The first transition frame of a stretch of them.
        Entered => "entered",
        /// The first frame after a stretch of transition frames that is none.
        Left => "left",
        /// A transition frame after the input's allowance was spent.
        LimitReached => "limit_reached",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #469 V0 (vocabulary `confirmation_problem`, since 0.12.62; register §1.386): what
    /// the program saw where the confirmation of the page a step awaits ended, or the error page
    /// a run stood on, the value of `page_confirmation_failed`, `contained_task_step_unconfirmed`,
    /// `contained_task_error_page_reached`, `contained_task_linear_unrecorded_screen` and
    /// `contained_task_requires_scheduler`. One word per situation the kernel already tells apart
    /// there; it goes into the outcome's values, never into the detail text, so the failure
    /// identity and the streak stay as they are. The kernel slices set it.
    pub enum ConfirmationProblem: "confirmation_problem" {
        /// The program saw the step's own page at the end of the confirmation after the input and
        /// had seen no other page since the input (a linear step judges the frames in between, a
        /// page-graph step only the last frame).
        InputNotTaken => "input_not_taken",
        /// After the input the screen showed something else and was the step's own page (the
        /// page the input was sent from) again at the end (Workflow #469 K1 fix round 2).
        ReturnedToOwnPage => "returned_to_own_page",
        /// The awaited page appeared only after the confirmation wait.
        AwaitedPageLate => "awaited_page_late",
        /// The screen settled on another page the package declares.
        OtherPageShown => "other_page_shown",
        /// The screen settled on a declared loading page.
        LoadingPageShown => "loading_page_shown",
        /// The screen was still a loading transition when the wait ended.
        TransitionShown => "transition_shown",
        /// A shared interrupt page was on screen and was not handled.
        InterruptShown => "interrupt_shown",
        /// No declared page appeared and the screen kept changing.
        ScreenMoving => "screen_moving",
        /// The screen settled on a page the package never recorded.
        UnrecordedScreen => "unrecorded_screen",
        /// The last frame matched no declared page (page graph).
        NothingRecognised => "nothing_recognised",
        /// The screen stayed unchanged until the still limit (page graph).
        ScreenStill => "screen_still",
        /// The awaited page was on screen at the end, but the state the step declares for it did
        /// not hold (page graph, Workflow #469 K2 fix round 2).
        FinalStateUnmet => "final_state_unmet",
        /// A wait step's own page stayed on screen until its `max_ms` ran out (page graph,
        /// Workflow #469 K2 fix round 2).
        WaitMaxReached => "wait_max_reached",
        /// The wait ended on its loading allowance.
        LoadingLimit => "loading_limit",
        /// The step reached a page the package declares as an error page.
        ErrorPage => "error_page",
        /// The run stood on a declared error page that no operation of the page leaves.
        ErrorPageNoExit => "error_page_no_exit",
        /// The task's time ran out before the screen could be judged.
        DeadlineReached => "deadline_reached",
        /// The final look at the screen failed.
        CheckFailed => "check_failed",
        /// On the retry, neither the awaited page nor the step's own page appeared.
        NeitherPage => "neither_page",
        /// Not judged: the run is a layer's or the host's, not the task's own.
        UnjudgedLayerRun => "unjudged_layer_run",
        /// Not judged: the step ran inside an application restart.
        UnjudgedRestartSegment => "unjudged_restart_segment",
        /// Not judged: the package declares sample consensus.
        UnjudgedConsensus => "unjudged_consensus",
        /// Not judged: the step is an application entry.
        UnjudgedApplicationEntry => "unjudged_application_entry",
        /// Not judged: too little of the task's time was left.
        UnjudgedTimeShort => "unjudged_time_short",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #469 V0 (vocabulary `guard_problem`, since 0.12.62; register §1.386): why an
    /// operation's guard refused its input, the value of `contained_task_guard_refused`. The
    /// kernel slices set it.
    pub enum GuardProblem: "guard_problem" {
        /// The frame's page is not the page the guard expects.
        PageMismatch => "page_mismatch",
        /// The page is right and the guard's target did not pass on it.
        TargetNotPassed => "target_not_passed",
        /// The page changed during the wait before a trusted-coordinate input.
        PageMoved => "page_moved",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #501 S4 fix round 1 (vocabulary `external_handshake_failure`;
    /// `contracts/linear-steps.md`, "External steps", "The host"; `contracts/external-proxy.md`,
    /// "Handshake"): why the handshake of an external step's program failed, the value of
    /// `external_run_handshake_failed`. One word per situation; `exit_code` beside `exited`.
    pub enum ExternalHandshakeFailure: "external_handshake_failure" {
        /// No valid `ready` came within the handshake's time.
        NoReply => "no_reply",
        /// The `ready` carried another nonce than the greeting's.
        NonceMismatch => "nonce_mismatch",
        /// The `ready` named another protocol than the greeting's.
        ProtocolMismatch => "protocol_mismatch",
        /// The program's output began with something else than a valid `ready`: another kind,
        /// bytes that are no frame, a reply of another shape.
        OutputBeforeReply => "output_before_reply",
        /// The program's output ended before its `ready`, and the program had not exited within
        /// the handshake's time.
        OutputEnded => "output_ended",
        /// The program exited before its `ready`, or before it was told it may begin.
        Exited => "exited",
        /// The program's input did not take the greeting or the `begin` (it closed its input, or
        /// read nothing of it within the handshake's time).
        InputRefused => "input_refused",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #501 S4 fix round 1 (vocabulary `external_run_stage`; `contracts/linear-steps.md`,
    /// "External steps", "The host"): where the run of an external step's program failed, the
    /// value of `external_run_spawn_failed` (the steps before and of its start) and of
    /// `external_run_wait_failed` (`wait`, `read`; Workflow #501 P2: `write`; since 0.12.194
    /// `adb_server` on both); `os_error` beside it when the system gave one.
    pub enum ExternalRunStage: "external_run_stage" {
        /// Since 0.12.194 ("The adb guard"): the adb guard the Runtime hands an external program in
        /// place of adb is not there, or is not the one of the installed Tools; `state` says how
        /// where the run is refused before any of its layers.
        AdbGuard => "adb_guard",
        /// Since 0.12.194: the process that is the machine's adb server could not be read, before
        /// the program started or after it ended, so whether it is still the same is not known.
        AdbServer => "adb_server",
        /// The runner's working directory could not be made.
        WorkDir => "work_dir",
        /// The system's random generator gave no nonce for the greeting.
        Nonce => "nonce",
        /// The greeting could not be made.
        Greeting => "greeting",
        /// The program's path is not absolute.
        ProgramNotAbsolute => "program_not_absolute",
        /// The working directory's path is not absolute.
        DirectoryNotAbsolute => "directory_not_absolute",
        /// The program's path, the directory or an argument holds a NUL character.
        NulCharacter => "nul_character",
        /// This platform starts no process tree.
        Unsupported => "unsupported",
        /// The user's default environment could not be made.
        Environment => "environment",
        /// A pipe could not be made, or its inheritance set.
        Pipes => "pipes",
        /// The job could not be made, or its limits set.
        Job => "job",
        /// The list of the handles the program inherits could not be made.
        HandleList => "handle_list",
        /// The process could not be created.
        Create => "create",
        /// The process could not be put into its job.
        Assign => "assign",
        /// The process, in its job, could not be resumed.
        Resume => "resume",
        /// The wait for the started process failed.
        Wait => "wait",
        /// The read of what the process wrote to its standard output failed.
        Read => "read",
        /// Workflow #501 P2: the write of the Runtime's answer to a proxy program's request on
        /// the process's standard input failed.
        Write => "write",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #526 standby (vocabulary `standby_problem`, since 0.12.192;
    /// `contracts/runtime-config.md`, "The standby package"): why a package may not be an
    /// instance's standby package, or was set aside as one: the value of `config_value_invalid` on
    /// `idle.standby_package` and of `instance_idle_standby_set_aside`. The first rule it breaks,
    /// in the order they are asked (`PreparedContainedTask::standby_refusal`).
    pub enum StandbyProblem: "standby_problem" {
        /// The policy names no game and server for the instance, so no game root is its.
        GameUnknown => "game_unknown",
        /// The instance's game has no root below the standard-pack root, or its files do not read.
        RootUnreadable => "root_unreadable",
        /// The game root lists no such package.
        NotInstalled => "not_installed",
        /// The package is another server's.
        OtherServer => "other_server",
        /// The game root does not register the package as a standby package (`bundle.json`
        /// `maintenance[]` with the use `standby`).
        NotRegistered => "not_registered",
        /// The package, or one its prerequisite chain runs before it, does not read or is not
        /// admitted.
        PackageUnreadable => "package_unreadable",
        /// It updates its application in a store (`store_update`).
        StoreUpdate => "store_update",
        /// It writes resource readings as instance facts (`resource_readings`).
        ResourceReadings => "resource_readings",
        /// It adjusts instance facts by what it did (`resource_adjustments`).
        ResourceAdjustments => "resource_adjustments",
        /// It books what it spends or gains (`resource_bookings`).
        ResourceBookings => "resource_bookings",
        /// It reads a list as an instance fact (`read_list`).
        ReadList => "read_list",
        /// It goes round a bounded loop (`loop`), which buys round after round.
        LinearLoop => "linear_loop",
        /// It goes through a block of its steps again (`again`).
        LinearAgain => "linear_again",
        /// It presses a dialog's maximum.
        PressesMaximum => "presses_maximum",
        /// It lends the instance to an external runner.
        ExternalStep => "external_step",
        /// It groups fields into a list fact (`field_lists`).
        FieldLists => "field_lists",
        /// It declares something else no run the host starts itself may do.
        HostRunRefused => "host_run_refused",
        /// It reads fields after its admission (`post_admission_ocr`).
        PostAdmissionOcr => "post_admission_ocr",
        /// It names a designated operation or effect set: it does something, not only walks.
        DesignatedOperation => "designated_operation",
        /// It starts, restarts or stops the application.
        ApplicationEffect => "application_effect",
        /// It marks a capability it provides `irreversible`.
        Irreversible => "irreversible",
        /// It presses one control a declared number of times (`presses`, a number or one read from
        /// a fact), as a quantity is set.
        Presses => "presses",
        /// It chooses a candidate by a policy and presses it (`select`).
        SelectStep => "select_step",
        /// The game root registers that a run of it consumes a pool (`pool_id`).
        ConsumesPool => "consumes_pool",
        /// The game root registers that a run of it produces a pool (`pool_id`): it claims.
        ProducesPool => "produces_pool",
        /// The game root runs it as business: a rule of `schedule.json` that does not declare
        /// itself maintenance names it, a later step of a chain too, or its entry of
        /// `pack-catalog.json` gives a run of it a value or a mark.
        BusinessRule => "business_rule",
        /// The game root registers no return-home package for the server, so no page is known to
        /// lead home.
        ReturnHomeUndeclared => "return_home_undeclared",
        /// The pages its run may end on cannot be told.
        EndPageUnknown => "end_page_unknown",
        /// A page it may end on (`page_id`) is no page the return-home package knows and none of
        /// the root's `pages.json`.
        EndPageUnlisted => "end_page_unlisted",
        /// The return-home package does not know a page it may end on (`page_id`), and the game
        /// root has no `navigation.json`.
        NavigationMissing => "navigation_missing",
        /// The return-home package does not know a page it may end on (`page_id`), and no route of
        /// `navigation.json` leads from it to the home page.
        RouteMissing => "route_missing",
        /// It qualified and its run did not complete; the run's own records say why.
        RunFailed => "run_failed",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #506 S1 (vocabulary `rounds_source`, since 0.12.106; `contracts/linear-steps.md`,
    /// "A bounded loop"): which bound gave a linear loop's rounds in effect, the value of its
    /// three ends and of `contained_task_loop_condition_unresolved`.
    pub enum RoundsSource: "rounds_source" {
        /// A policy dispatch that carries `run_cap`: the lesser of it and `at_most`.
        RunCap => "run_cap",
        /// A policy dispatch whose spending nothing bounds (`spend_bounded` false): `at_most`.
        Unbounded => "unbounded",
        /// Any other policy dispatch: one round, the one run the evaluation judged.
        OneRun => "one_run",
        /// A run without a dispatch (a direct run, a Lab run, a trial): `at_most`.
        Requested => "requested",
    }
}
