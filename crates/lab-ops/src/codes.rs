// SPDX-License-Identifier: AGPL-3.0-only

//! actingctl's outcome codes (Workflow #378 A2a). Every entry is listed in the fragment
//! `contracts/outcome-codes/actingctl.json`; the outcome guard (G1) checks both directions.
//! Codes several owners emit with one meaning are the contract's (`SharedCode`, decision D3).

actingcommand_contract::outcome_codes! {
    /// actingctl's own codes: the CLI's refusals, MCP tool errors and warnings, and the watchdog's
    /// decisions, log codes and failures (decision D7).
    pub enum ActingctlCode {
        ActingctlUsageInvalid => "actingctl_usage_invalid": error / none,
        ActingctlPackageResolutionFailed => "actingctl_package_resolution_failed": error / none,
        ActingctlFactRecordInvalid => "actingctl_fact_record_invalid": error / none,
        ActingctlOutputFailed => "actingctl_output_failed": error / none,
        ResourceTargetsFileInvalid => "resource_targets_file_invalid": error / none,
        TaskOffsetScopeAmbiguous => "task_offset_scope_ambiguous": error / none,
        ClockUnavailable => "clock_unavailable": error / none,
        ConfigFactsMissing => "config_facts_missing": error / none,
        ShutdownWaitTimeout => "shutdown_wait_timeout": error / none,
        ShutdownWaitJournalUnreadable => "shutdown_wait_journal_unreadable": error / none,
        ArgumentsInvalid => "arguments_invalid": error / none,
        // `tier_not_enabled` is retired in 0.12.168 (Workflow #434 LAB-7): the first MCP server's
        // tiers left with it.
        OutputBudgetExceeded => "output_budget_exceeded": error / none,
        JobCapacityExhausted => "job_capacity_exhausted": error / none,
        JobStartFailed => "job_start_failed": error / none,
        // Workflow #469 D4a (since 0.12.62): a warning beside a result, never the top of one.
        CallBudgetExhausted => "call_budget_exhausted": warning / none,
        HandleUnknown => "handle_unknown": error / none,
        SinceOutOfRange => "since_out_of_range": error / none,
        ErrorsQueryInvalid => "errors_query_invalid": error / none,
        CursorInvalid => "cursor_invalid": error / none,
        CursorEncodeFailed => "cursor_encode_failed": error / none,
        InstanceAmbiguous => "instance_ambiguous": error / none,
        InstallBuildManifestUnreadable => "install_build_manifest_unreadable": warning / none,
        InstallStateRootUnresolved => "install_state_root_unresolved": error / none,
        // `install_process_root_mismatch`, `install_process_state_root_mismatch`,
        // `watchdog_root_mismatch` and `start_runtime_started` are retired in 0.12.200 (Workflow
        // #378, the coordinator's ruling of 12-28) with the two-slot (A/B) installation: no program
        // runs under a selection any more, and the manual start of such a root, the one start
        // beside `restart`, went with it.
        InstallRootUnresolved => "install_root_unresolved": error / none,
        MaterialRefInvalid => "material_ref_invalid": error / none,
        MaterialRefUnknown => "material_ref_unknown": error / none,
        MaterialQueryInvalid => "material_query_invalid": error / none,
        MaterialNotText => "material_not_text": error / none,
        MaterialTooLarge => "material_too_large": error / none,
        MaterialExportFailed => "material_export_failed": error / none,
        RunUnknown => "run_unknown": error / none,
        ResourceTargetsDocumentTooLarge => "resource_targets_document_too_large": error / none,
        LabToolUnavailable => "lab_tool_unavailable": error / none,
        LabProcessFailed => "lab_process_failed": error / none,
        LabProcessTimeout => "lab_process_timeout": error / none,
        AnswerExported => "answer_exported": warning / none,
        ClientActionWithoutReqId => "client_action_without_req_id": warning / none,
        ClientActionNotRecorded => "client_action_not_recorded": warning / none,
        BindingRequiresUnavailable => "binding_requires_unavailable": warning / none,
        PreflightFailed => "preflight_failed": warning / none,
        CheckConfigUnavailable => "check_config_unavailable": warning / none,
        CheckConfigFailed => "check_config_failed": error / none,
        SuspendedReportReaderPanicked => "suspended_report_reader_panicked": error / none,
        SuspendedReportSpawnFailed => "suspended_report_spawn_failed": error / none,
        SuspendedReportIoFailed => "suspended_report_io_failed": error / none,
        SuspendedReportTimeout => "suspended_report_timeout": error / none,
        SuspendedReportStateRootMismatch => "suspended_report_state_root_mismatch": error / none,
        SuspendedReportUnreadable => "suspended_report_unreadable": error / none,
        McpWorkersUnavailable => "mcp_workers_unavailable": error / none,
        McpToolPanicked => "mcp_tool_panicked": error / none,
        WatchdogAlive => "watchdog_alive": info / none,
        WatchdogFormalClose => "watchdog_formal_close": info / none,
        WatchdogGrace => "watchdog_grace": info / none,
        WatchdogInstallerBusy => "watchdog_installer_busy": info / none,
        WatchdogNeverStarted => "watchdog_never_started": info / none,
        WatchdogOwnerLockHeld => "watchdog_owner_lock_held": info / none,
        WatchdogRunInProgress => "watchdog_run_in_progress": info / none,
        WatchdogRuntimeProcessPresent => "watchdog_runtime_process_present": info / none,
        WatchdogSelectionChanged => "watchdog_selection_changed": info / none,
        WatchdogStartedRuntime => "watchdog_started_runtime": info / none,
        WatchdogMisconfigured => "watchdog_misconfigured": error / none,
        WatchdogStartFailed => "watchdog_start_failed": error / none,
        WatchdogOwnerRetainedUnconfirmed => "watchdog_owner_retained_unconfirmed": error / none,
        WatchdogRuntimeProcessWithoutOwner => "watchdog_runtime_process_without_owner": error / none,
        WatchdogBudgetExhausted => "watchdog_budget_exhausted": error / none,
        WatchdogFatalHold => "watchdog_fatal_hold": fatal / none,
        WatchdogFormalStartObserved => "watchdog_formal_start_observed": info / none,
        WatchdogInstalled => "watchdog_installed": success / none,
        WatchdogUninstalled => "watchdog_uninstalled": success / none,
        WatchdogStateReset => "watchdog_state_reset": warning / none,
        WatchdogConfigUnreadable => "watchdog_config_unreadable": error / none,
        WatchdogDirectoryUnavailable => "watchdog_directory_unavailable": error / none,
        WatchdogJournalUnreadable => "watchdog_journal_unreadable": error / none,
        WatchdogJournalUnrecognised => "watchdog_journal_unrecognised": error / none,
        WatchdogLauncherMissing => "watchdog_launcher_missing": error / none,
        WatchdogLayoutUnknown => "watchdog_layout_unknown": error / none,
        WatchdogLogDirectoryUnreadable => "watchdog_log_directory_unreadable": error / none,
        WatchdogLogUnreadable => "watchdog_log_unreadable": error / none,
        WatchdogLogUnwritable => "watchdog_log_unwritable": error / none,
        WatchdogRootUnavailable => "watchdog_root_unavailable": error / none,
        WatchdogRunLockFailed => "watchdog_run_lock_failed": error / none,
        WatchdogStateRootInvalid => "watchdog_state_root_invalid": error / none,
        WatchdogStateUnreadable => "watchdog_state_unreadable": error / none,
        WatchdogStateUnwritable => "watchdog_state_unwritable": error / none,
        WatchdogTaskDeleteFailed => "watchdog_task_delete_failed": error / none,
        WatchdogTaskMismatch => "watchdog_task_mismatch": error / none,
        WatchdogTaskQueryFailed => "watchdog_task_query_failed": error / none,
        WatchdogTaskRegisterFailed => "watchdog_task_register_failed": error / none,
        WatchdogUserUnavailable => "watchdog_user_unavailable": error / none,
        WatchdogWmiPathUnsafe => "watchdog_wmi_path_unsafe": error / none,
        WatchdogWriterLockFailed => "watchdog_writer_lock_failed": error / none,
        EntryMissing => "entry_missing": error / none,
        LogCreateFailed => "log_create_failed": error / none,
        SpawnFailed => "spawn_failed": error / none,
        WmiStartFailed => "wmi_start_failed": error / none,
        ExitedDuringStartup => "exited_during_startup": error / none,
        StartTimeout => "start_timeout": error / none,
        ProcessProbeFailed => "process_probe_failed": error / none,
        // #389 U-0's `lab_tool_option_disabled` and `mcp_tier_retired`, planned for U-3's
        // `actingctl mcp-serve`, which was not built, are retired in 0.12.180 (Workflow #378, the
        // coordinator's ruling of 12-20): nothing emits them.
        // Workflow #389 MCP-10: `actingctl start` and `actingctl restart`.
        StartRuntimeAlreadyRunning => "start_runtime_already_running": error / none,
        StartWaitIdleExpired => "start_wait_idle_expired": error / none,
        // ---- Workflow #389 MCP-11: `packs` / `ac_packs`.
        PackageBindingUnreadable => "package_binding_unreadable": warning / none,
        // ---- end of MCP-11
        // ---- Workflow #389 MCP-9a: `overview` / `ac_overview` (command table §4.10).
        ConfigGenerationMismatch => "config_generation_mismatch": warning / none,
        // ---- end of MCP-9a
        // ---- Workflow #389 MCP-14: `codes` / `ac_outcome_code` (command table §4.15).
        // Its refusals outcome_code_unknown and outcome_catalog_unreadable are the contract's
        // (`SharedCode`, #378 A8b): actingledger codes emits them too.
        OutcomeCodesReported => "outcome_codes_reported": success / none,
        // ---- end of MCP-14
        // ---- Workflow #389 MCP-6: `run evidence` / `ac_run_evidence` (command table §4.7).
        RunEvidenceReported => "run_evidence_reported": success / none,
        // ---- end of MCP-6
        // ---- Workflow #398 RD-1c: `devices list|bind|unbind` / `ac_devices`,
        // `ac_device_bind`, `ac_device_unbind` (model-398 §3.3, §10.1).
        DeviceListReported => "device_list_reported": success / none,
        DeviceBindingChanged => "device_binding_changed": success / none,
        DeviceHandleUnknown => "device_handle_unknown": error / none,
        DeviceListFailed => "device_list_failed": error / none,
        DeviceKindUnsupported => "device_kind_unsupported": error / none,
        DeviceBindingsInvalid => "device_bindings_invalid": error / none,
        DeviceBindingsWriteFailed => "device_bindings_write_failed": error / none,
        // #398 DB-2 (since 0.12.72): `devices bind --device-key`, a key no row adb lists now
        // carries; every bind, a row that cannot be a handset's device (`device_row_problem`).
        DeviceKeyUnknown => "device_key_unknown": error / none,
        DeviceRowUnbindable => "device_row_unbindable": error / none,
        // Workflow #479 F-2 (since 0.12.74): a bind of an iOS handset whose list of phones `acib`
        // did not give (`ios_list_problem`), and one whose configuration provides no installation
        // secret to write its phone's key under.
        DeviceIosListFailed => "device_ios_list_failed": error / none,
        DeviceBindingSecretMissing => "device_binding_secret_missing": error / none,
        // ---- end of RD-1c
        // ---- Workflow #410 item 6: `capability-gap` / `ac_capability_gap`.
        ActingctlCapabilityGapRecorded => "actingctl_capability_gap_recorded": success / none,
        ActingctlCapabilityGapWriteFailed => "actingctl_capability_gap_write_failed": error / none,
        // ---- end of #410 item 6
        // ---- Workflow #432 AGT-T1: `agent-channel`, one code for its results and one for its
        // failures; the text of a failure is the developer line's.
        AgentChannelReported => "agent_channel_reported": success / none,
        AgentChannelFailed => "agent_channel_failed": error / none,
        // ---- end of AGT-T1
        // ---- Workflow #378 A5 (begin): the CLI's success codes (model §7.3), the MCP
        // transport and Lab codes, and the watchdog's report v2 and launcher codes (§7.5).
        AgentFactsPublished => "agent_facts_published": success / none,
        ResourceTargetsApplied => "resource_targets_applied": success / none,
        TaskOffsetPublished => "task_offset_published": success / none,
        RuntimeShutdownRequested => "runtime_shutdown_requested": success / none,
        RuntimeShutdownCompleted => "runtime_shutdown_completed": success / none,
        // Workflow #434 LAB-6S4a: `install_transition_reported`, `install_transition_failed` and
        // `install_transition_aborted` are retired in 0.12.63 with `actingctl install-transition`.
        InstanceResetDone => "instance_reset_done": success / none,
        InstanceObserved => "instance_observed": success / none,
        // `runtime_status_reported`, `monitor_status_reported` and `instance_status_reported` are
        // retired in 0.12.168 (Workflow #434 LAB-7): actingctl's `status`, `monitor-status` and
        // `emulator status` left with it (the Lab's `status` answers `runtime_overview_reported`).
        RuntimeConfigReported => "runtime_config_reported": success / none,
        ConfigSettingsChanged => "config_settings_changed": success / none,
        RuntimeFactsReported => "runtime_facts_reported": success / none,
        MonitorPolicySet => "monitor_policy_set": success / none,
        MonitorPolicyCleared => "monitor_policy_cleared": success / none,
        InstanceEmulatorControlled => "instance_emulator_controlled": success / none,
        InstancesDiscovered => "instances_discovered": success / none,
        RuntimeSchedulingPaused => "runtime_scheduling_paused": success / none,
        RuntimeSchedulingResumed => "runtime_scheduling_resumed": success / none,
        InstanceSelfCheckReported => "instance_self_check_reported": success / none,
        InstanceSelfCheckFailed => "instance_self_check_failed": error / none,
        InstanceFramesCaptured => "instance_frames_captured": success / none,
        TaskRunReported => "task_run_reported": success / none,
        RuntimeEventsReported => "runtime_events_reported": success / none,
        InstanceFrameExported => "instance_frame_exported": success / none,
        RunListReported => "run_list_reported": success / none,
        // Workflow #389 MCP-4: `facts --instance`.
        InstanceFactsReported => "instance_facts_reported": success / none,
        // Workflow #503 FACT-P fix round 1 (since 0.12.105): a warning beside the answer of
        // `facts --instance` read in pages while the instance's view changed.
        InstanceFactsViewChanged => "instance_facts_view_changed": warning / none,
        RuntimeDiagnosisReported => "runtime_diagnosis_reported": success / none,
        // Workflow #389 MCP-8: `overview`.
        RuntimeOverviewReported => "runtime_overview_reported": success / none,
        // Workflow #390 DRILL-1: `ladder-drill`, a drill of an instance's ladder admitted.
        RecoveryLadderDrillQueued => "recovery_ladder_drill_queued": success / none,
        // Workflow #432 AGT-1b: `agent-wake-test`, a test wake queued for the worker.
        AgentWakeTestQueued => "agent_wake_test_queued": success / none,
        // `runtime_performance_reported` (Workflow #385 P-m: `perf-status`) and
        // `runtime_fact_refresh_reported` (Workflow #384 D2-S5: `fact-refresh`) are retired in
        // 0.12.168 (Workflow #434 LAB-7): the two actingctl commands left with it.
        // Workflow #386 SR-6b, MCP-19 (registered by MCP-19a, emitted from MCP-19b on):
        // `schedule`.
        RuntimeScheduleReported => "runtime_schedule_reported": success / none,
        PackageBindingsReported => "package_bindings_reported": success / none,
        StartRuntimeRestarted => "start_runtime_restarted": success / none,
        StartRuntimeRefused => "start_runtime_refused": error / none,
        MaterialUnavailable => "material_unavailable": error / none,
        SuspendedReportFailed => "suspended_report_failed": error / none,
        LabToolFailed => "lab_tool_failed": error / none,
        McpParamsInvalid => "mcp_params_invalid": error / none,
        McpMessageMalformed => "mcp_message_malformed": error / none,
        McpMessageTooLarge => "mcp_message_too_large": error / none,
        McpBatchEmpty => "mcp_batch_empty": error / none,
        McpBatchUnsupported => "mcp_batch_unsupported": error / none,
        McpRequestInvalid => "mcp_request_invalid": error / none,
        McpMethodUnknown => "mcp_method_unknown": error / none,
        McpProtocolVersionUnsupported => "mcp_protocol_version_unsupported": error / none,
        McpProtocolVersionMissing => "mcp_protocol_version_missing": error / none,
        McpRequestIdInUse => "mcp_request_id_in_use": error / none,
        McpServerStartFailed => "mcp_server_start_failed": error / none,
        McpInputFailed => "mcp_input_failed": error / none,
        McpFileTooLarge => "mcp_file_too_large": error / none,
        // `mcp_config_program_unresolved` and `mcp_config_program_unsupported` are retired in
        // 0.12.168 (Workflow #434 LAB-7): actingctl's `mcp-config` left with it.
        // Workflow #434 LAB-6S4a: `mcp_identity_card_refused` is retired in 0.12.63 with the
        // identity card MCP declared before a write.
        WatchdogStartDue => "watchdog_start_due": info / none,
        WatchdogStartPending => "watchdog_start_pending": info / none,
        WatchdogOwnerLockUnanswered => "watchdog_owner_lock_unanswered": warning / none,
        WatchdogFormalCloseUnlogged => "watchdog_formal_close_unlogged": warning / none,
        WatchdogLastStartFailed => "watchdog_last_start_failed": warning / none,
        WatchdogRestartsRepeated => "watchdog_restarts_repeated": warning / none,
        WatchdogTaskMissing => "watchdog_task_missing": warning / none,
        // Since 0.12.166: status's attention when the last `runtime_shutdown_accepted` line of a
        // formally closed owner's log cannot be read (`log`, and `name`, the value).
        WatchdogShutdownLineUnrecognised => "watchdog_shutdown_line_unrecognised": warning / none,
        WatchdogInstallRefused => "watchdog_install_refused": error / none,
        WatchdogLauncherMisplaced => "watchdog_launcher_misplaced": error / none,
        WatchdogLauncherLogUnavailable => "watchdog_launcher_log_unavailable": error / none,
        WatchdogLauncherWriterLockFailed => "watchdog_launcher_writer_lock_failed": error / none,
        // `watchdog_launcher_spawn_failed` is retired in 0.12.47 (Workflow #434 LAB-4): the
        // launcher runs the tick itself, so no fixed entry can fail to run.
        // ---- Workflow #378 A5 (end)
        // ---- Workflow #421 INST-0 (begin): `actingctl install`, the command-line installer
        // (contracts/install-cli.md, "Outcome codes"). Folded by ruling 54 (#420 S4): one domain
        // code per kind of outcome, the value `operation` naming the command (`InstallLocation`).
        // Kept apart: the watchdog decision row 7a″ and the fatal interrupted operation.
        InstallCommandDone => "install_command_done": success / none,
        InstallCaveatNoted => "install_caveat_noted": warning / none,
        WatchdogInstallerUnfinished => "watchdog_installer_unfinished": warning / none,
        InstallCommandRefused => "install_command_refused": error / none,
        InstallOperationInterrupted => "install_operation_interrupted": fatal / none,
        // ---- Workflow #421 INST-0 (end)
        // ---- Workflow #434 LAB-2 (pending; registered here since LAB-5G1b, actinglab's before):
        // the success of an operation of the Lab whose source has no success code of its own,
        // whichever program serves it (the core rows' serving code, `core_ops`, and actinglab's
        // own commands).
        LabOperationCompleted => "lab_operation_completed": success / none,
        // ---- end of LAB-2
        // ---- Workflow #467 RPT-1 (contracts/problem-report.md): `report export`, the archive
        // of the errors view written, its output refused inside the installation root or the
        // state root, its write failed, a part of it that could not be read, and the parts its
        // size bound left out.
        ReportExported => "report_exported": success / none,
        ReportOutputRefused => "report_output_refused": error / none,
        ReportWriteFailed => "report_write_failed": error / none,
        ReportPartMissing => "report_part_missing": warning / none,
        ReportTrimmed => "report_trimmed": warning / none,
        // ---- end of RPT-1
        // ---- #480 PG-2c fix round 2 (`contracts/scheduling-pause.md`, "Two modes"): a tool's
        // hold (the rescue module's, a recording's) whose pause the Runtime answered Completed
        // with a cause under its success code did not get a quiet instance
        // (`scheduling::hold_not_quiet`).
        SchedulingHoldNotQuiet => "scheduling_hold_not_quiet": error / none,
        // ---- end of PG-2c fix round 2
        // ---- Realtime S4 (since 0.12.182; `crate::takeover`): `takeover --mode realtime` of an
        // application another party's pause without a deadline holds, which the takeover borrows:
        // it holds nothing of its own to declare the mode under, so nothing is held or sent.
        LabRealtimeHoldBorrowed => "lab_realtime_hold_borrowed": error / none,
        // ---- end of Realtime S4
        // ---- Realtime S5 (since 0.12.182; actinglab's `realtime` module): a press sent after a
        // status read that failed, so whether its application was under a realtime takeover is
        // not known and no judgement was asked; and a realtime row of an application whose status
        // shows no Lab takeover's hold, so nothing was sent.
        LabRealtimeStatusUnread => "lab_realtime_status_unread": warning / none,
        LabRealtimeTakeoverMissing => "lab_realtime_takeover_missing": error / none,
        // ---- end of Realtime S5
        // ---- A press that resumes its battle first (since 0.12.195; actinglab's `realtime` module;
        // the coordinator's rulings of 12-27 on it): it was not sent, the screen no running battle
        // when its turn came (`realtime_screen` what it was).
        LabRealtimePressNotSent => "lab_realtime_press_not_sent": error / none,
        // ---- end of the press
        // ---- Workflow #468 S5 (the coordinator's ruling of 12-20; `run_index`): a run reader's
        // question read the old way because the Runtime's run index does not answer it, and a
        // later page of a question the index answered that it no longer covers.
        RunIndexNotCovering => "run_index_not_covering": warning / none,
        RunIndexCoverageChanged => "run_index_coverage_changed": error / none,
        // ---- end of #468 S5
        // ---- The console's live view, the Lab's probe (since 0.12.183; `crate::live_view_probe`;
        // the coordinator's rulings of 12-20 on the probe, item 12): `live-view probe` could not
        // map or read the surface of the view the Runtime opened (`live_view_probe_step` the step,
        // `os_error` the system's code where a call refused); the view was closed.
        LabLiveViewSurfaceUnreadable => "lab_live_view_surface_unreadable": error / none,
        // Since 0.12.205 (`crate::live_view_probe::control`): `live-view control` sent the Runtime no
        // tap (`live_view_tap_stop` why); the Runtime refused nothing.
        LabLiveViewTapNotSent => "lab_live_view_tap_not_sent": error / none,
        // ---- end of the probe
    }
}

// ---- Workflow #378 A5 (begin): the vocabularies actingctl's outcomes carry. ----

actingcommand_contract::outcome_vocabulary! {
    /// What is wrong with one command-line flag or MCP tool argument (vocabulary
    /// `argument_problem`, the value `argument_problem` of `arguments_invalid` and
    /// `actingctl_usage_invalid`; Workflow #378 A5).
    pub enum ArgumentProblem: "argument_problem" {
        /// Not a flag of the command or an argument of the tool.
        Unknown => "unknown",
        /// A required flag or argument is absent.
        Required => "required",
        /// Given more than once.
        Repeated => "repeated",
        /// A flag without its value.
        ValueMissing => "value_missing",
        /// A command-line word that is not UTF-8.
        NotUtf8 => "not_utf8",
        /// Not of the type it must have (a string, a number, a boolean, an object, a list).
        WrongType => "wrong_type",
        /// A number or a length outside its range (`range_min`, `range_max`).
        OutOfRange => "out_of_range",
        /// Text that is none of the spellings or forms it may take.
        NotRecognised => "not_recognised",
        /// Excludes, or needs, another flag or argument that was given (or not).
        Conflicting => "conflicting",
        /// Names something that cannot be used: unreadable, not of its kind, or refused.
        Unusable => "unusable",
        /// Workflow #434 LAB-5G2b: a path that is not absolute where an absolute one is required
        /// (the Lab's MCP server, whose current directory means nothing to its caller).
        NotAbsolute => "not_absolute",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// #398 DB-2: why a device row adb lists cannot be bound to a handset instance (vocabulary
    /// `device_row_problem`, the value of `device_row_unbindable`).
    pub enum DeviceRowProblem: "device_row_problem" {
        /// adb reports the row in another state than `device`, the state of an authorized device
        /// that is online (`unauthorized`, `offline`, no permissions and the like).
        StateNotDevice => "state_not_device",
        /// The row's transport is not the one the handset instance declares (`device.transport`,
        /// `usb` when it names none): a `tcp` row, an emulator's loopback row among them.
        TransportMismatch => "transport_mismatch",
        /// Workflow #479 F-2: the row is a phone of another device system than the handset
        /// instance declares (`device.system`): an Android device's key or handle named for an
        /// iOS handset, or an iOS phone's key for an Android one.
        SystemMismatch => "system_mismatch",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Workflow #479 F-2 (vocabulary `ios_list_problem`): why `acib`, the project's iOS device
    /// bridge, gave no list of iOS phones: one of its own words for `acib devices`, or one of the
    /// Lab's (three, fix round 1's three and fix round 2's one). A listing says it in its member
    /// `ios_devices_unlisted` and lists its Android rows as before; a bind of an iOS handset is
    /// refused `device_ios_list_failed` with it.
    pub enum IosListProblem: "ios_list_problem" {
        /// `acib` is not installed: no file at the install root's `tools\acib.exe`.
        NotInstalled => "not_installed",
        /// The file is there but the system could not start it.
        NotStarted => "not_started",
        /// `acib` ran but its line is not one of its `devices` answers (no line, a line its output
        /// could not be read for, not JSON of its shape, or a word of none of these).
        AnswerUnreadable => "answer_unreadable",
        /// `acib`'s word: its command line was refused.
        CommandLineInvalid => "command_line_invalid",
        /// `acib`'s word: its asynchronous runtime could not start.
        AsyncRuntimeFailed => "async_runtime_failed",
        /// `acib`'s word: its listing did not finish within its deadline.
        DeadlinePassed => "deadline_passed",
        /// `acib`'s word: Apple's device service (usbmuxd) does not answer.
        UsbmuxdUnreachable => "usbmuxd_unreachable",
        /// `acib`'s word: usbmuxd answered but its device list could not be read.
        UsbmuxdListFailed => "usbmuxd_list_failed",
        /// `acib`'s word: the salt it was given for the keys is unusable.
        KeySaltUnusable => "key_salt_unusable",
        /// `acib`'s word: the salt it was given for the binding keys is unusable.
        BindingSaltUnusable => "binding_salt_unusable",
        /// Workflow #479 F-2 fix round 1: `acib` had not ended with its answer when the Lab's
        /// wait (a little above the deadline it gives `acib`) passed; the Lab ended it.
        NoAnswerInTime => "no_answer_in_time",
        /// Workflow #479 F-2 fix round 1: `acib` printed more than the Lab reads of one of its
        /// streams; the Lab ended it.
        AnswerTooLong => "answer_too_long",
        /// Workflow #479 F-2 fix round 1: the Lab asked `acib` to end (past its wait, past its cap,
        /// or after a stream or its state could not be read) and ending it failed: it may still
        /// run. Fix round 2: this cause alone.
        NotEnded => "not_ended",
        /// Workflow #479 F-2 fix round 2: the Lab could not read whether `acib` had ended, so it
        /// ended it, and ending it succeeded: it runs no more, and what it answered is not known.
        StateUnreadable => "state_unreadable",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The state of a Runtime material read (vocabulary `material_state`; the contract's
    /// `RuntimeMaterialReadState`, Workflow #378 A5).
    pub enum MaterialState: "material_state" {
        Verified => "verified",
        NotProvided => "not_provided",
        Missing => "missing",
        IntegrityFailed => "integrity_failed",
        SourceIncomplete => "source_incomplete",
        RequestDenied => "request_denied",
        ReadFailed => "read_failed",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a Runtime material read stopped short (vocabulary `material_limit`; the contract's
    /// `RuntimeMaterialReadLimit`, Workflow #378 A5).
    pub enum MaterialLimit: "material_limit" {
        PendingEviction => "pending_eviction",
        Evicted => "evicted",
        EvictionFailed => "eviction_failed",
        BudgetExceeded => "budget_exceeded",
        ReplyBytes => "reply_bytes",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The state of a contained run as its ledger events show it (vocabulary `run_state`; the
    /// runtime client's `ContainedRunState`, Workflow #378 A5).
    pub enum RunState: "run_state" {
        NotFound => "not_found",
        Admitted => "admitted",
        Running => "running",
        Succeeded => "succeeded",
        Failed => "failed",
        Cancelled => "cancelled",
        InterruptedUnterminated => "interrupted_unterminated",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why the Runtime refused a resource-targets document (vocabulary
    /// `resource_targets_rejection_reason`; the contract's `ResourceTargetsRejectionReason`,
    /// Workflow #378 A5).
    pub enum ResourceTargetsRejectionReason: "resource_targets_rejection_reason" {
        InvalidJson => "invalid_json",
        DuplicateKey => "duplicate_key",
        UnknownField => "unknown_field",
        MissingField => "missing_field",
        InvalidType => "invalid_type",
        InvalidValue => "invalid_value",
        OutOfRange => "out_of_range",
        UnsupportedSchemaVersion => "unsupported_schema_version",
        DuplicateId => "duplicate_id",
        UnknownInstance => "unknown_instance",
        ValidityOutOfRange => "validity_out_of_range",
        CatalogUnavailable => "catalog_unavailable",
        UnknownResource => "unknown_resource",
        ResourceNotObservable => "resource_not_observable",
        ResourceOutOfScope => "resource_out_of_scope",
        UnknownTask => "unknown_task",
        TaskOutOfScope => "task_out_of_scope",
        TaskDisabled => "task_disabled",
        UnmappedTask => "unmapped_task",
        DuplicateTask => "duplicate_task",
    }
}

impl RunState {
    /// The token of a contained run's state.
    pub fn of(state: actingcommand_runtime_client::ContainedRunState) -> Self {
        use actingcommand_runtime_client::ContainedRunState as State;
        match state {
            State::NotFound => Self::NotFound,
            State::Admitted => Self::Admitted,
            State::Running => Self::Running,
            State::Succeeded => Self::Succeeded,
            State::Failed => Self::Failed,
            State::Cancelled => Self::Cancelled,
            State::InterruptedUnterminated => Self::InterruptedUnterminated,
        }
    }
}

impl ResourceTargetsRejectionReason {
    /// The token of a resource-targets document rejection reason.
    pub fn of(reason: actingcommand_contract::ResourceTargetsRejectionReason) -> Self {
        use actingcommand_contract::ResourceTargetsRejectionReason as Reason;
        match reason {
            Reason::InvalidJson => Self::InvalidJson,
            Reason::DuplicateKey => Self::DuplicateKey,
            Reason::UnknownField => Self::UnknownField,
            Reason::MissingField => Self::MissingField,
            Reason::InvalidType => Self::InvalidType,
            Reason::InvalidValue => Self::InvalidValue,
            Reason::OutOfRange => Self::OutOfRange,
            Reason::UnsupportedSchemaVersion => Self::UnsupportedSchemaVersion,
            Reason::DuplicateId => Self::DuplicateId,
            Reason::UnknownInstance => Self::UnknownInstance,
            Reason::ValidityOutOfRange => Self::ValidityOutOfRange,
            Reason::CatalogUnavailable => Self::CatalogUnavailable,
            Reason::UnknownResource => Self::UnknownResource,
            Reason::ResourceNotObservable => Self::ResourceNotObservable,
            Reason::ResourceOutOfScope => Self::ResourceOutOfScope,
            Reason::UnknownTask => Self::UnknownTask,
            Reason::TaskOutOfScope => Self::TaskOutOfScope,
            Reason::TaskDisabled => Self::TaskDisabled,
            Reason::UnmappedTask => Self::UnmappedTask,
            Reason::DuplicateTask => Self::DuplicateTask,
        }
    }
}

impl MaterialState {
    /// The token of a material read state.
    pub fn of(state: actingcommand_contract::RuntimeMaterialReadState) -> Self {
        use actingcommand_contract::RuntimeMaterialReadState as State;
        match state {
            State::Verified => Self::Verified,
            State::NotProvided => Self::NotProvided,
            State::Missing => Self::Missing,
            State::IntegrityFailed => Self::IntegrityFailed,
            State::SourceIncomplete => Self::SourceIncomplete,
            State::RequestDenied => Self::RequestDenied,
            State::ReadFailed => Self::ReadFailed,
        }
    }
}

impl MaterialLimit {
    /// The token of a material read limit.
    pub fn of(limit: actingcommand_contract::RuntimeMaterialReadLimit) -> Self {
        use actingcommand_contract::RuntimeMaterialReadLimit as Limit;
        match limit {
            Limit::PendingEviction => Self::PendingEviction,
            Limit::Evicted => Self::Evicted,
            Limit::EvictionFailed => Self::EvictionFailed,
            Limit::BudgetExceeded => Self::BudgetExceeded,
            Limit::ReplyBytes => Self::ReplyBytes,
        }
    }
}

// ---- Workflow #378 A5 (end) ----

// ---- Workflow #421 INST-0 (begin): the locations and vocabularies of `actingctl install`. ----

actingcommand_contract::outcome_locations! {
    /// The commands of `actingctl install` (contracts/install-cli.md), the value `operation` of
    /// `install_command_done`, `install_command_refused`, `install_caveat_noted` and
    /// `install_operation_interrupted` (Workflow #421 INST-0, ruling 54). INST-1 runs the release,
    /// adopt, update, rollback, undo, resume, status and leftovers commands; the later slices
    /// run the rest.
    pub enum InstallLocation {
        ReleaseVerify => "install_release_verify",
        ReleaseStage => "install_release_stage",
        Adopt => "install_adopt",
        UpdatePlan => "install_update_plan",
        UpdateApply => "install_update_apply",
        RollbackPlan => "install_rollback_plan",
        RollbackApply => "install_rollback_apply",
        Undo => "install_undo",
        Resume => "install_resume",
        Status => "install_status",
        Leftovers => "install_leftovers",
        // Workflow #421 MCP-ENTRY: `actingctl mcp-entry plan` and `list`.
        McpEntryPlan => "install_mcp_entry_plan",
        McpEntryList => "install_mcp_entry_list",
        Stop => "install_stop",
        Start => "install_start",
        ReleaseHold => "install_release_hold",
        GuardsReport => "install_guards_report",
        ConfigShow => "install_config_show",
        ConfigDiff => "install_config_diff",
        ConfigSet => "install_config_set",
        ConfigBind => "install_config_bind",
        ConfigPolicy => "install_config_policy",
        ConfigLabOptions => "install_config_lab_options",
        ConfigCommitPlan => "install_config_commit_plan",
        ConfigCommitApply => "install_config_commit_apply",
        ConfigDiscard => "install_config_discard",
        ConfigRestore => "install_config_restore",
        InstanceAdd => "install_instance_add",
        InstanceRemove => "install_instance_remove",
        // `install_pack_plan` is retired in 0.12.180 (Workflow #378, the coordinator's ruling of
        // 12-20): `install pack plan` was not built; the rescue module's `place --plan` answers
        // `install_pack_place`.
        PackPlace => "install_pack_place",
        PackRemovePlan => "install_pack_remove_plan",
        PackRemoveApply => "install_pack_remove_apply",
        PackRestore => "install_pack_restore",
        New => "install_new",
        // Workflow #434 LAB-3 (since 0.12.48; contracts/lab-two-entries.md §7): the operations of
        // the Lab's rescue module that no `actingctl install` command has: the composites `deploy`
        // and `config replace`, `alive`, and `unlock`, `check-config` and `ledger verify`, which run
        // actingd's commands.
        Deploy => "install_deploy",
        ConfigReplace => "install_config_replace",
        Alive => "install_alive",
        Unlock => "install_unlock",
        CheckConfig => "install_check_config",
        LedgerVerify => "install_ledger_verify",
        // Workflow #434 LAB-5G5b (since 0.12.57): the rescue module's `mcp config`, the
        // registration snippet of the MCP entry's second generation (its `mcp plan` and `mcp
        // entries` answer as `install_mcp_entry_plan` and `install_mcp_entry_list`).
        McpConfig => "install_mcp_config",
        // Workflow #453 S10 (since 0.12.59): the rescue module's `emulators`, the live build's
        // `actingd discover` of the root's configuration, read only.
        Emulators => "install_emulators",
        // Workflow #453 S7 (since 0.12.60): the rescue module's `vision manifest` and `vision
        // check`, the live build's `actingd vision manifest|check`, read only.
        VisionManifest => "install_vision_manifest",
        VisionCheck => "install_vision_check",
        // Workflow #453 S9 (since 0.12.60): the rescue module's `vision place`, the files of the
        // configured vision root's manifest placed from a folder a person gives.
        VisionPlace => "install_vision_place",
        // Workflow #453 S12 (since 0.12.60): the rescue module's `state-root claim`, the live
        // build's `actingd claim-state-root` of the root's configuration while the Runtime is
        // stopped.
        StateRootClaim => "install_state_root_claim",
        // Workflow #479 INST-H (since 0.12.117): the rescue module's `instance device`, which
        // changes what device drives an instance of the root's configuration.
        InstanceDevice => "install_instance_device",
        // The private binding of one ungrouped handset. The configured instance stays as it is.
        InstanceBinding => "install_instance_binding",
        // Rebind a named handset group in one operation, including a named group of one.
        InstanceGroupBinding => "install_instance_group_binding",
        // External runners E2 (since 0.12.190): the rescue module's `external-runner`, the external
        // runners a configuration registers, and `external-runner check`, every file of theirs with
        // its state now; both read only.
        ExternalRunner => "install_external_runner",
        ExternalRunnerCheck => "install_external_runner_check",
        // External runners E3 (since 0.12.191): the rescue module's `external-runner add`,
        // `external-runner remove` and `external-runner update`, which change one entry of a
        // configuration's external runners.
        ExternalRunnerAdd => "install_external_runner_add",
        ExternalRunnerRemove => "install_external_runner_remove",
        ExternalRunnerUpdate => "install_external_runner_update",
        // External runners L2 (since 0.12.196): the rescue module's `external-runner inspect`, which
        // program is in a folder and what an `external-runner add` of it would register; read only.
        ExternalRunnerInspect => "install_external_runner_inspect",
        // External runners L3 (since 0.12.198): the rescue module's `external-runner host place`, one
        // version of a runner's host placed in the root from an attachment, and `external-runner host
        // list`, the hosts placed there and which registered runner uses each; the second read only.
        ExternalRunnerHostPlace => "install_external_runner_host_place",
        ExternalRunnerHostList => "install_external_runner_host_list",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why an installer command refused or failed without leaving an unfinished operation
    /// (vocabulary `install_refusal`, the value `install_refusal` of `install_command_refused`;
    /// Workflow #421 INST-0, folded by ruling 54).
    pub enum InstallRefusal: "install_refusal" {
        NotSingleLocation => "not_single_location",
        LayoutAbUnsupported => "layout_ab_unsupported",
        NotAdopted => "not_adopted",
        StateInvalid => "state_invalid",
        OperationUnfinished => "operation_unfinished",
        ForeignPart => "foreign_part",
        WriterLockFailed => "writer_lock_failed",
        ReleaseCheckFailed => "release_check_failed",
        LiveBuildInvalid => "live_build_invalid",
        LiveBuildModified => "live_build_modified",
        BuildNotKept => "build_not_kept",
        BuildInvalid => "build_invalid",
        ConfigUnreadable => "config_unreadable",
        InstallSectionInvalid => "install_section_invalid",
        ConfigRefusedByTarget => "config_refused_by_target",
        CheckConfigUnanswered => "check_config_unanswered",
        ConfigBaseChanged => "config_base_changed",
        LabOptionsLocked => "lab_options_locked",
        CatalogPlanUnexpected => "catalog_plan_unexpected",
        RuntimeRunning => "runtime_running",
        OwnerLockHeld => "owner_lock_held",
        ProcessesUnreadable => "processes_unreadable",
        RunningImageBlocks => "running_image_blocks",
        InterfaceEdge => "interface_edge",
        LedgerVerifyFailed => "ledger_verify_failed",
        LedgerHeadUnreadable => "ledger_head_unreadable",
        PlanChanged => "plan_changed",
        RollbackGateFailed => "rollback_gate_failed",
        GuardFailed => "guard_failed",
        RuntimeStartFailed => "runtime_start_failed",
        PackInvalid => "pack_invalid",
        PackBindingBroken => "pack_binding_broken",
        PackMaintenanceDrift => "pack_maintenance_drift",
        InstancesNotIdle => "instances_not_idle",
        InstanceInvalid => "instance_invalid",
        // Workflow #421 INST-2 (#421 deploy design §4, §8): no Runtime answers where the command
        // needs one (`--stop`, `release-hold`); the formal close did not complete; a fail-class
        // post-start check failed and no rollback was possible; the composite rolled back.
        RuntimeNotRunning => "runtime_not_running",
        RuntimeStopFailed => "runtime_stop_failed",
        PostCheckFailed => "post_check_failed",
        DeployRolledBack => "deploy_rolled_back",
        // Workflow #434 LAB-3 fix 1 (since 0.12.48; contracts/lab-two-entries.md §5): the Lab's
        // rescue module hands back only its own hold; a reason no journal of the module recorded
        // in its pause step, a `down` reason an instance shows already, or a pause that no longer
        // shows the revision the module recorded is not its own (`hold_reason`, `aliases`).
        HoldNotOwned => "hold_not_owned",
        // Workflow #434 LAB-5G5b (since 0.12.57): the rescue module's `mcp plan` finds no
        // `actinglab-mcp.exe` in the manifests of the installed build (`commit_sha`, `path`).
        McpServerNotInBuild => "mcp_server_not_in_build",
        // MCP-OPTIONAL (since 0.12.195): the rescue module's `mcp plan` on a root that does without
        // the MCP programs by the choice `new` or `adopt` was given (`--mcp false`): the
        // installation is whole and its build may carry them (`commit_sha`, `path`).
        McpNotInstalled => "mcp_not_installed",
        // Workflow #453 S10 (since 0.12.59): the rescue module's `emulators` got no completed
        // discovery from the live build's `actingd discover` (its outcome, or the child's failure,
        // is the cause; fix 1: a child ended at the row's bound has `timeout_ms` and no cause).
        EmulatorDiscoveryFailed => "emulator_discovery_failed",
        // Workflow #453 S7 (since 0.12.60; fix 1: only where a root really is not resolved): the
        // rescue module's `vision check` got the live build's `actingd vision check` refusal of
        // the configuration or of the vision root it names (actingd's outcome is the cause).
        VisionRootUnresolved => "vision_root_unresolved",
        // Workflow #453 S7 fix 1 (since 0.12.60): the rescue module's `vision manifest` or
        // `vision check` got no usable report from the live build's `actingd vision`: it did not
        // run, printed none (a build without the subcommand), refused its command line, could not
        // read its own registry, or was ended at the row's bound (`timeout_ms`, no cause).
        VisionReportUnanswered => "vision_report_unanswered",
        // Workflow #453 S4 (since 0.12.60): the rescue module's `new` builds only into an absent or
        // empty folder: its new root (`path`), and the state root it is to create (`path`), each
        // refused before anything is written when it exists and is not empty.
        RootNotEmpty => "root_not_empty",
        StateRootNotEmpty => "state_root_not_empty",
        // Workflow #453 S9 (since 0.12.60): a file the rescue module's `vision place` would place
        // does not hold its pin: below `--from` before anything is written (missing, another size
        // or another SHA-256, or unreadable), or its copy or the placed file during the operation
        // (`path` the file).
        VisionSourceInvalid => "vision_source_invalid",
        // Workflow #453 S12 (since 0.12.60): the rescue module's `state-root claim` got no report
        // from the live build's `actingd claim-state-root`: it did not run, printed none, or was
        // left running at its deadline.
        StateRootClaimUnanswered => "state_root_claim_unanswered",
        // #285 S2 (since 0.12.205): the rescue module's `unlock` got no report from the live
        // build's `actingd unlock-owner`: it did not run, printed none, or was left running at its
        // deadline (`pid`, `config_key`), when it may hold the owner lock with the release already
        // recorded; the answer's `released` and `owner_lock` say what could be read of it.
        UnlockUnanswered => "unlock_unanswered",
        // Workflow #463 S3-2 (since 0.12.64): the rescue module's `place` of a plan that changes
        // something names no authorization (`--authorization` absent or blank); its `--enables`
        // is not the plan's `enters` (the answer's `expected` and `given`); the plan answers no
        // `enters` (the zip's side unread), so the packages the placement would enable cannot be
        // named (the plan's `schedule_changes` beside it). Each before the hold and before any
        // write.
        PlaceAuthorizationMissing => "place_authorization_missing",
        PlaceEnablesMismatch => "place_enables_mismatch",
        PlaceEnablesUnknown => "place_enables_unknown",
        // Workflow #479 INST-H (since 0.12.117): the rescue module's `instance device` meets a
        // run-time instruction the running Runtime holds for the instance that its new entry
        // cannot carry (`alias`, the instruction's `config_key`), before anything is written; the
        // second of the two swaps of `instance add --handset` or `instance device` failed and the
        // first could not be put back (`path` the copy kept), the cause of
        // `install_operation_interrupted`.
        InstanceInstructionConflict => "instance_instruction_conflict",
        SwapNotReversed => "swap_not_reversed",
        // Workflow #479 INST-H fix round 1 (since 0.12.117): the private binding file is no longer
        // the version the command's part was staged against (`path` the file), before the
        // operation opens or at its swap; `instance device --restore` finds no journal of the root
        // that made the instance a handset from an emulator (`alias`), or the copy of the
        // configuration that operation kept cannot be read or holds no emulator entry of it
        // (`path` the copy, `install_operation_id` the operation).
        BindingsChanged => "bindings_changed",
        DeviceChangeUnrecorded => "device_change_unrecorded",
        DeviceChangeBackupUnusable => "device_change_backup_unusable",
        // A conditional binding distinguishes an obsolete comparison, an ineligible source,
        // an unavailable target, a proven non-submission and a still unresolved apply.
        BindingTicketChanged => "binding_ticket_changed",
        BindingSourceInvalid => "binding_source_invalid",
        BindingTargetInvalid => "binding_target_invalid",
        BindingNotSubmitted => "binding_not_submitted",
        BindingOutcomeUnconfirmed => "binding_outcome_unconfirmed",
        // Workflow #513 B1-2 (since 0.12.132): the undo of the rescue module's `instance add` whose
        // change a running Runtime was asked to apply, answered or not (`alias`,
        // `install_operation_id`): only removing the instance takes it back; nothing moved.
        ChangeApplied => "change_applied",
        // #503 INST-DISK (since 0.12.132): an operation that stops the Runtime and starts it again
        // (and the plan of such an update or rollback), before anything is paused, closed or
        // swapped: the volume of the state root (`path`) holds less free space (`free_bytes`) than
        // the configuration's soft line (`limit_bytes`); or that free space could not be read
        // (`path`, `limit_bytes`, the read's failure as the cause).
        StateDiskLow => "state_disk_low",
        StateDiskUnreadable => "state_disk_unreadable",
        // INSTALL-BUSY: a release of a hold (`release-hold`, a composite's release, the hand-back
        // after a refusal) whose resume an answering Runtime refused otherwise than for a busy
        // device (`alias` the instance, none for the global pause; the Runtime's refusal the
        // cause); every other pause was still asked, the hold stays on that one.
        HoldReleaseRefused => "hold_release_refused",
        // Workflow #515 START-ROLLBACK fix round 1 (contracts/install-cli.md, "The return to the
        // replaced configuration"): a `config_replace` operation with a hold whose new file did not
        // start returned by itself to the file it replaced and every step of that return ran
        // (`install_operation_id`; the new start's `runtime_start_failed` the cause).
        ConfigRolledBack => "config_rolled_back",
        // External runners E2 (since 0.12.190; contracts/install-cli.md, "The external runners of a
        // configuration"): the rescue module's `external-runner check` names a runner
        // (`external_runner`, when it is of an identifier's form) the configuration (`path`) does
        // not register. External runners E3: or its `external-runner remove` or `external-runner
        // update`.
        RunnerNotRegistered => "runner_not_registered",
        // External runners E3 (since 0.12.191; contracts/install-cli.md, "Changing one external
        // runner"; contracts/external-runner-declaration.md), each before anything is written:
        // `external-runner add` names a runner (`external_runner`) the configuration (`path`)
        // registers already; the declaration (`path`) does not read or is of another shape
        // (`json_pointer` the member at fault, the reader's failure as the cause); no file or
        // folder is where the declaration's item (`json_pointer`) or the registered entry names one
        // (`path` the place looked at); the declaration (`path`) matches more files (`count`) than
        // one may (`limit_count`); the entry composed now (`actual_sha256`) is not the one
        // `--expect` names (`expected_sha256`).
        RunnerExists => "runner_exists",
        RunnerDeclarationInvalid => "runner_declaration_invalid",
        RunnerFileUnmatched => "runner_file_unmatched",
        RunnerFilesTooMany => "runner_files_too_many",
        RunnerEntryChanged => "runner_entry_changed",
        // External runners L1 (since 0.12.194; contracts/install-cli.md, "Changing one external
        // runner", *Attached to an application*), each of `external-runner add` or `external-runner
        // update` and before anything is written: the entry would be the copy of a program another
        // runner (`external_runner`) is registered with already (`path` that copy's folder, `alias`
        // the application it is attached to, when it is); the application (`alias`) has a runner of
        // that kind (`external_runner`) already; the folder given (`path`) is not one the runner's
        // program (`external_runner`) lies in or an argument of it names. Fix round 1: the first
        // with what of the entry is that copy (`json_pointer`), and the third too for a folder the
        // program lies in that no argument names while one names another (`json_pointer`).
        RunnerHomeInUse => "runner_home_in_use",
        RunnerKindInUse => "runner_kind_in_use",
        RunnerHomeUnrelated => "runner_home_unrelated",
        // External runners L1 fix round 1 (since 0.12.194): an `external-runner update` without a
        // declaration, which computes no digest again, follows a runner (`external_runner`) to
        // another folder, before anything is written: a file there (`path`) is not the one
        // registered (`expected_sha256`, `actual_sha256`); an argument (`json_pointer`) goes on
        // naming the folder it had (`path`), in a spelling `{home}` does not stand for.
        RunnerFileChanged => "runner_file_changed",
        RunnerHomeLeftNamed => "runner_home_left_named",
        // External runners L2 (since 0.12.196; contracts/external-runner-declaration.md, "The second
        // version"), of `external-runner inspect`, `external-runner add` and `external-runner update`,
        // before anything is written: no declaration looked at (`count`) knows the program in the
        // folder given (`path`; `json_pointer` the file the one the caller named asks for that is not
        // there), and more than one does (`count`). A declaration that does not read is a related link.
        RunnerNotRecognised => "runner_not_recognised",
        RunnerKindAmbiguous => "runner_kind_ambiguous",
        // External runners L2 fix round 1 (since 0.12.196), of the same three rows and before anything
        // is written: the folder a declaration of the second version takes for the program's own
        // (`path`) is the one the declaration is in, its host's, lies in it or holds it (`json_pointer`
        // the declaration's `home`).
        RunnerHomeOfHost => "runner_home_of_host",
        // External runners L3 (since 0.12.198; contracts/install-cli.md, "The hosts placed in the
        // root"), of `external-runner host place`: the attachment is not one a host can be placed from
        // (`runner_host_problem`, `path` what of it), and the root holds that version already (`path`
        // its folder), each before anything is written; and of the undo of one, before anything is
        // moved: a registered runner (`external_runner`, `alias`) uses the version's folder (`path`).
        RunnerHostAttachmentInvalid => "runner_host_attachment_invalid",
        RunnerHostVersionExists => "runner_host_version_exists",
        RunnerHostVersionInUse => "runner_host_version_in_use",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// External runners L3 (since 0.12.198; contracts/external-runner-declaration.md, "The attachment
    /// of a host"): what is wrong with the attachment a host is placed from (vocabulary
    /// `runner_host_problem`, the value `runner_host_problem` of `install_command_refused` with
    /// `install_refusal` `runner_host_attachment_invalid`).
    pub enum RunnerHostProblem: "runner_host_problem" {
        /// The zip does not open, or a file of it does not unpack to what was packed.
        ZipUnreadable => "zip_unreadable",
        /// The `SHA256SUMS` is no text or does not list the zip.
        SumsMissing => "sums_missing",
        /// The zip's SHA-256 is another one than the one it is to have.
        SumsMismatch => "sums_mismatch",
        /// An entry's name is no plain relative path of a file or folder of this system.
        MemberPath => "member_path",
        /// An entry is a link, or no file and no folder.
        MemberLink => "member_link",
        /// Two entries lead to one place, or a folder is written in two ways.
        MemberRepeated => "member_repeated",
        /// More files than a host may have (`count`, `limit_count`).
        FilesTooMany => "files_too_many",
        /// More bytes than an attachment may have, packed or unpacked (`limit_bytes`).
        BytesTooMany => "bytes_too_many",
        /// A file every attachment has, or one the declaration names (`json_pointer`), is not there.
        FileMissing => "file_missing",
        /// The declaration is none of a host in an attachment (`json_pointer`).
        DeclarationUnfit => "declaration_unfit",
        /// The file `describe` names does not say the host's name or version (`json_pointer`).
        AboutUnread => "about_unread",
        /// The identifier or the version names no folder (`json_pointer`).
        NameInvalid => "name_invalid",
        /// A file this system or a host runs, a zip among them, is one the declaration does not name
        /// (`count`).
        ExecutableUnnamed => "executable_unnamed",
        /// What was written into the root is not what the zip holds.
        WrittenDiffers => "written_differs",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// What an installer command noted while its work went on (vocabulary `install_caveat`, the
    /// value `install_caveat` of `install_caveat_noted`; Workflow #421 INST-0, folded by
    /// ruling 54).
    pub enum InstallCaveat: "install_caveat" {
        ReleaseUnconfirmed => "release_unconfirmed",
        McpClientsOnPreviousBuild => "mcp_clients_on_previous_build",
        PackDeclarationUnknown => "pack_declaration_unknown",
        PostCheckMismatch => "post_check_mismatch",
        RestartRequired => "restart_required",
        ConfigOverriddenByInstruction => "config_overridden_by_instruction",
        PackRestartNeeded => "pack_restart_needed",
        PackFullCheckSkipped => "pack_full_check_skipped",
        // Workflow #421 INST-1b-F (#421 deploy design §4, §8 S1): the rollback gate's open-time
        // part found no open of the target build on this root and used another build's.
        OpenTimeFromOtherBuild => "open_time_from_other_build",
        // Workflow #421 INST-1b-F fix round 1 (review S1 F1): the target's check-config does not
        // take `--install-root` (a build before `actingd-config` revision 17) and judged the
        // configuration from its kept folder.
        CheckConfigWithoutInstallRoot => "check_config_without_install_root",
        // Workflow #421 INST-2 (#421 deploy design §4, §7; decision 75 of 10-27 14:2x): the
        // start looks stalled (no log growth, or reads past the key); a close whose terminal
        // outcome was not `runtime_stopped` or was not found. HOLD-WAIT removed the third, runs
        // the hold's drain stopped at a checkpoint: a tool's hold stops no run any more.
        StartStalled => "start_stalled",
        StopTerminalUnconfirmed => "stop_terminal_unconfirmed",
        // Workflow #421 INST-2 fix round 1 (review S2 M6; decision 75 of 10-27): the owed idle
        // wakes of the held instances could not be read and are derived again by the Runtime;
        // (decision 75, `actingd-config` revision 18) the configuration names a retired key of
        // the `install` section, which has no effect.
        IdleWakesRederived => "idle_wakes_rederived",
        ConfigKeyRetired => "config_key_retired",
        // Workflow #434 LAB-3 (since 0.12.48; contracts/lab-two-entries.md §6): in the Lab's
        // rescue module a guard that fails or is not evaluated is noted, never refused; the guards
        // as `install_guards`.
        GuardFailed => "guard_failed",
        // Workflow #434 LAB-3 fix 3 (since 0.12.48; contracts/lab-two-entries.md §5): the rescue
        // module could not read whether a hold is its own (the reason does not parse, the root or
        // its operations folder cannot be read), so its `next` leaves the `release-hold` out and
        // the answer says so (`hold_reason` when the reason parses, the failure as the cause).
        HoldOwnershipUnconfirmed => "hold_ownership_unconfirmed",
        // Workflow #434 LAB-5G5b (since 0.12.57): the rescue module's `mcp config` gave the
        // snippet of an entry program that is not placed in `mcp-entry\g2\` (`path`).
        McpEntryNotPlaced => "mcp_entry_not_placed",
        // Workflow #453 S7 (since 0.12.60): the rescue module's `vision check` found files of the
        // manifest or models that do not match (`count`).
        VisionIncomplete => "vision_incomplete",
        // Workflow #453 S12 (since 0.12.60): the rescue module's `state-root claim` replaced a
        // record of another installation, or one that could not be read: the ledger's records
        // that carry fingerprints were made with the salt of the configuration that wrote them.
        FingerprintsDiscontinuous => "fingerprints_discontinuous",
        // Workflow #463 S3-18 (since 0.12.69): the undo of a `pack_place` operation (done, or its
        // plan form) lets packages enter scheduling or take a role again (`names` them); or the
        // game root as it would leave it cannot be read, so what it changes of scheduling is not
        // known (that failure as the cause). Each a note; the undo goes on.
        UndoEntersScheduling => "undo_enters_scheduling",
        UndoSchedulingUnknown => "undo_scheduling_unknown",
        // #503 INST-KEEP (since 0.12.133; contracts/install-cli.md, "What an update keeps"): the
        // `prune` step that ends an update that succeeded dropped entries of the listing of kept
        // builds whose folder is gone (`count`, `names` the commits); left an item it would remove
        // because a running process's image is it or lies below it (`path`, `commit_sha` of a
        // build), because its removal or a read it needed failed (`path`, the OS failure as the
        // cause), or because a build's folder is or holds a junction or another reparse point, or
        // `install\`, `install\builds\` or a program folder is one (`path` that point,
        // `commit_sha` of a build); removed nothing because the running processes could not be
        // read (`count` the items left, the probe's failure as the cause). Each a note; the
        // update stands.
        BuildFolderMissing => "build_folder_missing",
        PruneItemHeld => "prune_item_held",
        PruneItemFailed => "prune_item_failed",
        PruneBuildLinked => "prune_build_linked",
        PruneUnprobed => "prune_unprobed",
        // C2 fix round 1 (since 0.12.145; contracts/install-cli.md, "`place --check`"): the
        // rescue module's `place --check` found rows of its checks `not_evaluated` (`game`,
        // `count`, `names` the rows), which prove nothing. A note of its top.
        CheckNotEvaluated => "check_not_evaluated",
        // Since 0.12.200 (contracts/install-cli.md, "An instance the start left without an
        // emulator"): the start of an operation came ready and left instances without an emulator,
        // the discovery having refused their entries alone (`count`, `names` their aliases). A note
        // of the operation's outcome, whether it is done or refused.
        EmulatorsUnresolved => "emulators_unresolved",
        // Since 0.12.205 (contracts/install-cli.md, "A handset without a phone"): the configuration an
        // operation started, updated under or put in place has handsets the private binding file binds
        // no device to (`count`, `names` their aliases), on which the Runtime schedules nothing. A note
        // of the operation's outcome.
        HandsetsUnbound => "handsets_unbound",
        // Workflow #453 P3 (since 0.12.205; contracts/install-cli.md, "The packages its server
        // declares"): `instance add` without `--like` took no startup package, no recognition
        // package, or neither, because the game's bundle declares none for the server (`game`,
        // `path` its `bundle.json`, `names` the entry's members left unwritten). A note of every
        // answer that names the instance as added.
        DefaultPackagesUndeclared => "default_packages_undeclared",
        // Since 0.12.205 (contracts/install-cli.md, "Settling a change whose Runtime is gone"): a
        // hot-only removal never sent, or refused, went back to the file from before after a start on
        // the file without the application (`names` its alias) took the state root and was not ready.
        // That start may have dropped the application's pause. A note of the operation's outcome.
        PauseMayBeDropped => "pause_may_be_dropped",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// A check of a release folder (vocabulary `release_check`, the items of `release_checks` of
    /// `install_command_refused` with `install_refusal` `release_check_failed`; Workflow #421
    /// INST-0).
    pub enum ReleaseCheck: "release_check" {
        ZipSet => "zip_set",
        SumsMissing => "sums_missing",
        SumsMismatch => "sums_mismatch",
        FactsMissing => "facts_missing",
        FactsInvalid => "facts_invalid",
        DigestMismatch => "digest_mismatch",
        FactsCommitMismatch => "facts_commit_mismatch",
        TagMismatch => "tag_mismatch",
        CommitPrefixMismatch => "commit_prefix_mismatch",
        ZipUnreadable => "zip_unreadable",
        ManifestInvalid => "manifest_invalid",
        ManifestLayout => "manifest_layout",
        ManifestRepository => "manifest_repository",
        ManifestCommit => "manifest_commit",
        FileSet => "file_set",
        FileMismatch => "file_mismatch",
        InterfacesInvalid => "interfaces_invalid",
        InterfacesDiffer => "interfaces_differ",
        // Workflow #429 R-15b (since 0.12.35, A.4 b): a UI build's manifest whose
        // `installation_selection_schema` disagrees with its `install-selection` range; since
        // 0.12.200 none beside [0, 0] agrees.
        SelectionSchemaMismatch => "selection_schema_mismatch",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// A part of the rollback gate (vocabulary `rollback_gate_part`, the items of
    /// `rollback_gate_parts` of `install_command_refused` with `install_refusal`
    /// `rollback_gate_failed`; Workflow #421 INST-0).
    pub enum RollbackGatePart: "rollback_gate_part" {
        InterfaceEdges => "interface_edges",
        LedgerReadability => "ledger_readability",
        OpenTime => "open_time",
        Config => "config",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// An installer guard (vocabulary `install_guard`, the items of `install_guards` of
    /// `install_command_refused` with `install_refusal` `guard_failed`; Workflow #421 INST-0;
    /// INST-2 evaluates them).
    pub enum InstallGuard: "install_guard" {
        Memory => "memory",
        // Informational since Alice's decision 75 of 10-27: listed, never refused.
        ScheduleNear => "schedule_near",
        // Retired with `install.guard.blocked_windows` (decision 75, `actingd-config` revision
        // 18): kept registered, never evaluated.
        BlockedWindow => "blocked_window",
        ForeignPauses => "foreign_pauses",
        LadderHolding => "ladder_holding",
        Adb => "adb",
        // Workflow #429 R-7a's guard (contracts/player-hold.md, "Interactions"; registered by
        // R-15b, since 0.12.35): no guard list of this build evaluates it, and `install guards`
        // and the `--ack-guard` list do not take it. The A/B layout's four other guards left with
        // it in 0.12.78 (Workflow #429 AB-1).
        PlayerHolds => "player_holds",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// External runners E2 (since 0.12.190; contracts/install-cli.md, "The external runners of a
    /// configuration"): whether the configuration file a row of the rescue module read is the one
    /// the running Runtime uses (vocabulary `config_in_effect`, the member `in_effect` of the
    /// answers of `external-runner` and `external-runner check`, and (External runners E3) of
    /// `external-runner add`, `remove` and `update`; no value of an outcome). The word
    /// `runtime_stopped` is of this vocabulary, not actingd's code of that spelling.
    pub enum ConfigInEffect: "config_in_effect" {
        /// The running Runtime uses this file as it is now.
        Yes => "yes",
        /// The running Runtime uses another file, or this one as it was before a change.
        No => "no",
        /// No Runtime runs; its next start reads the root's file.
        RuntimeStopped => "runtime_stopped",
        /// A Runtime runs and what it uses could not be read (the answer's `warnings` say why), or
        /// it records none.
        Unknown => "unknown",
        /// The file is a candidate named by `--config`; no Runtime was asked.
        NotApplicable => "not_applicable",
    }
}

// ---- Workflow #421 INST-0 (end) ----

// ---- Workflow #467 RPT-1 fix round 1 (begin): the vocabularies of `report export`'s codes
// (contracts/problem-report.md section 9; the coordinator's ruling of 11-15, provisional): each a
// required value, so that one code never stands for situations a reader cannot tell apart. ----

actingcommand_contract::outcome_vocabulary! {
    /// Which part of a problem report could not be read (vocabulary `report_part`, the value
    /// `report_part` of `report_part_missing`).
    pub enum ReportPart: "report_part" {
        /// The listing of an instance's failed and unfinished runs (`alias`).
        RunListing => "run_listing",
        /// The listing of the run before the newest on its instance (`alias`).
        RunBefore => "run_before",
        /// A run's status, as `run show` reads it (`request_id`).
        RunStatus => "run_status",
        /// A run's steps, as `run evidence` reads them (`request_id`).
        RunSteps => "run_steps",
        /// A run's geometry observations (`request_id`).
        RunGeometry => "run_geometry",
        /// The failing step's recognition records (`request_id`).
        RunScores => "run_scores",
        /// The failing step's records of the run's diagnostic stream (`request_id`).
        RunExcerpt => "run_excerpt",
        /// A frame of a run (`request_id`, `file`).
        Frame => "frame",
        /// The errors view of an instance (`alias`).
        ErrorsView => "errors_view",
        /// The installation's bundle sources (`versions.json`).
        Versions => "versions",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a part of a problem report is missing (vocabulary `report_part_reason`, the value
    /// `report_part_reason` of `report_part_missing`).
    pub enum ReportPartReason: "report_part_reason" {
        /// The read stopped before its end (its own limit, or the Runtime's read budget): what it
        /// holds may miss what came after.
        NotReadToEnd => "not_read_to_end",
        /// The report's read budget was spent before the read began or while it ran.
        BudgetSpent => "budget_spent",
        /// The Runtime answered the read with its refusal.
        RuntimeRefused => "runtime_refused",
        /// The read failed: the connection, the client's own check, or the file system.
        ReadFailed => "read_failed",
        /// The run records no such part (a run without a diagnostic stream).
        NotRecorded => "not_recorded",
        /// The part is larger than the bound it is read with.
        TooLarge => "too_large",
        /// What was read is not what it must be (a line of the stream that is no record, a file
        /// that is no JSON).
        Unreadable => "unreadable",
        /// Fix round 2, item 5: the search for the newest rows read its largest window of
        /// sequences without reaching the window's first record; older rows were not searched.
        SearchWindowsSpent => "search_windows_spent",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The step of writing a problem report that failed (vocabulary `report_write_step`, the
    /// value `report_write_step` of `report_write_failed`).
    pub enum ReportWriteStep: "report_write_step" {
        /// Packing the archive in memory.
        Pack => "pack",
        /// Making the output directory.
        CreateDirectory => "create_directory",
        /// A file of the archive's name is already there.
        NameExists => "name_exists",
        /// Creating or writing the partial file.
        WritePartial => "write_partial",
        /// Moving the partial file into place.
        Rename => "rename",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Whether a problem report fits its size bound after the parts the bound may leave out were
    /// left out (vocabulary `report_fit`, the value `report_fit` of `report_trimmed`).
    pub enum ReportFit: "report_fit" {
        /// The archive is within the bound.
        Fits => "fits",
        /// Every part the bound may leave out was left out and the archive is still over it.
        StillOver => "still_over",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The root a refused output of a problem report lies in (vocabulary `report_output_root`,
    /// the value `report_output_root` of `report_output_refused`).
    pub enum ReportOutputRoot: "report_output_root" {
        /// The installation root (`install_root`).
        InstallRoot => "install_root",
        /// The Runtime's state root (`state_root`).
        StateRoot => "state_root",
    }
}

// ---- Workflow #467 RPT-1 fix round 1 (end) ----

// ---- The console's live view, the Lab's probe (since 0.12.183; begin): the step its code names. ----

actingcommand_contract::outcome_vocabulary! {
    /// The step at which `live-view probe` could not map or read the surface of the view the
    /// Runtime opened (vocabulary `live_view_probe_step`, the value of
    /// `lab_live_view_surface_unreadable`; the coordinator's rulings of 12-20 on the probe, item
    /// 12). A system call is the surface crate reader's own, word for word, its code `os_error`.
    pub enum LiveViewProbeStep: "live_view_probe_step" {
        /// The surface's name the Runtime answered is no name of a surface.
        Name => "name",
        /// Opening the section by its name (`OpenFileMappingW`) failed: a Lab in another logon
        /// session than the Runtime's finds no section of that name.
        OpenFileMapping => "open_file_mapping",
        /// Mapping a read-only view of the section failed.
        MapViewOfFile => "map_view_of_file",
        /// Reading the size of the mapped view back failed.
        VirtualQuery => "virtual_query",
        /// What was mapped is no surface of layout v1.
        Layout => "layout",
        /// The header held a number no word of its vocabulary has, or members that contradict
        /// each other.
        Header => "header",
        /// The latest frame's slot held such a number or such members.
        Frame => "frame",
        /// An error only the surface's writer gives reached the reader: a defect of the crate.
        WriterError => "writer_error",
        /// The platform has no surface (it exists on Windows only).
        Platform => "platform",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why `live-view control` sent the Runtime no tap although the Runtime refused nothing
    /// (vocabulary `live_view_tap_stop`, the value of `lab_live_view_tap_not_sent`, since 0.12.205).
    /// The row then hands the window back, as after every other end.
    pub enum LiveViewTapStop: "live_view_tap_stop" {
        /// The window ended, or its surface showed no live video in the time the row waits for it: the
        /// device was not asked for.
        WindowNotLive => "window_not_live",
        /// The takeover still waited for the device when the row's own wait ended.
        ControlWaiting => "control_waiting",
        /// The device is held, and the Runtime offers no tap on it.
        TapNotOffered => "tap_not_offered",
        /// The view's surface did not show the frame the Runtime's refresh answered or, of a tap on
        /// the live video (since 0.12.206), no whole frame.
        FrameNotShown => "frame_not_shown",
        /// Of a point on the live video (since 0.12.206, as the two below): the caller did not say of
        /// how large a picture it is a pixel. The device was not asked for.
        PictureNotGiven => "picture_not_given",
        /// The window's picture has another size than the one the caller says the point is a pixel of:
        /// before the device was asked for, or, turned since, on the frame the tap was to name.
        PictureDiffers => "picture_differs",
        /// The window's frame does not say which part of the device's screen it shows, so a plan of the
        /// taps cannot tell where they would land. The device was not asked for.
        PictureNotPlaced => "picture_not_placed",
    }
}

// ---- The console's live view, the Lab's probe (end) ----

// ---- A press that resumes its battle first (since 0.12.195; begin): the screen its code names. ----

actingcommand_contract::outcome_vocabulary! {
    /// What the screen was, by the Runtime's judgements, when a press that was to resume its battle
    /// first was not sent (vocabulary `realtime_screen`, the value of
    /// `lab_realtime_press_not_sent`; the coordinator's rulings of 12-27 on it): the caller sends the
    /// press another way for each.
    pub enum RealtimeScreen: "realtime_screen" {
        /// A page of the declaration's package that is no battle's: from the start, or after the
        /// resume was pressed and still there when the judging ended. The press is sent without
        /// `resume_first`.
        OutOfBattle => "out_of_battle",
        /// The resume was pressed, another page came, and the battle that showed after it was
        /// paused again. The press is sent with `resume_first`.
        PausedAgain => "paused_again",
    }
}

// ---- A press that resumes its battle first (end) ----
