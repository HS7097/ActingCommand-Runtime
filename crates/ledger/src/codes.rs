// SPDX-License-Identifier: AGPL-3.0-only

//! The ledger's outcome codes and locations (Workflow #378). Every entry is listed in the fragment
//! `contracts/outcome-codes/ledger.json`; the outcome guard (G1) checks both directions. Spellings
//! several owners share are the contract's (`SharedCode`, `ContractLocation`, decision D3). Every
//! entry added by A2c is pending (B3 settles them).

actingcommand_contract::outcome_codes! {
    /// The ledger's codes: the global ledger, its SQLite storage, retention, the owner
    /// journal and the critical ledger.
    pub enum LedgerCode {
        /// Error. A query on a selected ledger read (`GlobalLedger::open_selected`) named no
        /// event type, a type the read did not select, or a view (no keys).
        SelectionQueryUnsupported => "ledger_selection_query_unsupported": error / none,
        ArtifactAvailabilityProofInvalid => "artifact_availability_proof_invalid": error / none,
        ArtifactEventLinksMismatch => "artifact_event_links_mismatch": error / none,
        ArtifactEventNotFound => "artifact_event_not_found": error / none,
        ArtifactEvictionCloseConflict => "artifact_eviction_close_conflict": error / none,
        ArtifactEvictionFailed => "artifact_eviction_failed": error / none,
        ArtifactEvictionGuardRequired => "artifact_eviction_guard_required": error / none,
        ArtifactEvictionIntentInvalid => "artifact_eviction_intent_invalid": error / none,
        ArtifactEvictionIntentMissing => "artifact_eviction_intent_missing": error / none,
        ArtifactEvictionIntentPending => "artifact_eviction_intent_pending": error / none,
        ArtifactEvictionNotEligible => "artifact_eviction_not_eligible": error / none,
        ArtifactEvictionOutcomeConflict => "artifact_eviction_outcome_conflict": error / none,
        ArtifactEvictionOutcomeGuardConflict => "artifact_eviction_outcome_guard_conflict": error / none,
        ArtifactEvictionRootConflict => "artifact_eviction_root_conflict": error / none,
        ArtifactEvictionSettlementConflict => "artifact_eviction_settlement_conflict": error / none,
        ArtifactEvictionSettlementMissing => "artifact_eviction_settlement_missing": error / none,
        ArtifactEvictionSuccessMissing => "artifact_eviction_success_missing": error / none,
        ArtifactEvictionSummaryConflict => "artifact_eviction_summary_conflict": error / none,
        ArtifactEvictionSummaryMissing => "artifact_eviction_summary_missing": error / none,
        ArtifactEvictionTaskNotSuccessful => "artifact_eviction_task_not_successful": error / none,
        ArtifactEvictionTerminalMissing => "artifact_eviction_terminal_missing": error / none,
        ArtifactIdentityConflict => "artifact_identity_conflict": error / none,
        ArtifactLabPinReleaseRequestConflict => "artifact_lab_pin_release_request_conflict": error / none,
        ArtifactMaterialAdmissionClosed => "artifact_material_admission_closed": error / none,
        ArtifactPinNotReleasable => "artifact_pin_not_releasable": error / none,
        ArtifactPinReasonConflict => "artifact_pin_reason_conflict": error / none,
        ArtifactPinReleaseNotClosed => "artifact_pin_release_not_closed": error / none,
        ArtifactPinReleaseSourceMissing => "artifact_pin_release_source_missing": error / none,
        ArtifactPinTriggerConflict => "artifact_pin_trigger_conflict": error / none,
        ArtifactReferenceMismatch => "artifact_reference_mismatch": error / none,
        ArtifactReferenceNotFound => "artifact_reference_not_found": error / none,
        ArtifactRetentionClockFailed => "artifact_retention_clock_failed": error / none,
        ArtifactRetentionIdentityConflict => "artifact_retention_identity_conflict": error / none,
        ArtifactRetentionLinksConflict => "artifact_retention_links_conflict": error / none,
        ArtifactRetentionOriginInvalid => "artifact_retention_origin_invalid": error / none,
        ArtifactRetentionProofSourceMissing => "artifact_retention_proof_source_missing": error / none,
        ArtifactRetentionRecoveryPending => "artifact_retention_recovery_pending": error / none,
        ArtifactRetentionSnapshotGap => "artifact_retention_snapshot_gap": error / none,
        ArtifactRetentionSourceMissing => "artifact_retention_source_missing": error / none,
        ArtifactSnapshotPositionInvalid => "artifact_snapshot_position_invalid": error / none,
        ArtifactStoreVerificationFailed => "artifact_store_verification_failed": error / none,
        ArtifactStoreVerificationMismatch => "artifact_store_verification_mismatch": error / none,
        ArtifactStoreVerificationUnavailable => "artifact_store_verification_unavailable": error / none,
        CandidateProductionConflict => "candidate_production_conflict": error / none,
        CandidateSegmentRootPresent => "candidate_segment_root_present": error / none,
        ClockBeforeEpoch => "clock_before_epoch": error / none,
        CorruptLedgerRecord => "corrupt_ledger_record": error / none,
        CorruptRepairJournal => "corrupt_repair_journal": error / none,
        CorruptSegment => "corrupt_segment": error / none,
        CriticalActionIdMismatch => "critical_action_id_mismatch": error / none,
        CriticalCorrelationIdMismatch => "critical_correlation_id_mismatch": error / none,
        CriticalDuplicateEventId => "critical_duplicate_event_id": error / none,
        CriticalDuplicateEventType => "critical_duplicate_event_type": error / none,
        CriticalEffectDispositionMismatch => "critical_effect_disposition_mismatch": error / none,
        CriticalEventFamilyMismatch => "critical_event_family_mismatch": error / none,
        CriticalEventNotDurable => "critical_event_not_durable": error / none,
        CriticalMissingActionId => "critical_missing_action_id": error / none,
        CriticalMissingCorrelationId => "critical_missing_correlation_id": error / none,
        CriticalOutcomeRoleMismatch => "critical_outcome_role_mismatch": error / none,
        CriticalPayloadActionMismatch => "critical_payload_action_mismatch": error / none,
        CriticalStableLinkMismatch => "critical_stable_link_mismatch": error / none,
        CriticalUnsupportedIntent => "critical_unsupported_intent": error / none,
        DeferredAppendUnconfirmed => "deferred_append_unconfirmed": error / none,
        DeferredRepliesPoisoned => "deferred_replies_poisoned": error / none,
        DuplicateEventId => "duplicate_event_id": error / none,
        EventSerializationFailed => "event_serialization_failed": error / none,
        IngressFull => "ingress_full": error / none,
        InvalidArtifactRecord => "invalid_artifact_record": error / none,
        InvalidArtifactRetentionFact => "invalid_artifact_retention_fact": error / none,
        InvalidArtifactSelection => "invalid_artifact_selection": error / none,
        InvalidCutoverMarker => "invalid_cutover_marker": error / none,
        InvalidEventColumn => "invalid_event_column": error / none,
        InvalidEventInteger => "invalid_event_integer": error / none,
        InvalidEventLink => "invalid_event_link": error / none,
        InvalidEventQueryValue => "invalid_event_query_value": error / none,
        InvalidEvidencePrefix => "invalid_evidence_prefix": error / none,
        InvalidLedgerConfig => "invalid_ledger_config": error / none,
        InvalidPageLimit => "invalid_page_limit": error / none,
        InvalidQueryPage => "invalid_query_page": error / none,
        InvalidRedactorConfig => "invalid_redactor_config": error / none,
        InvalidRepairRecord => "invalid_repair_record": error / none,
        InvalidReplayPageSize => "invalid_replay_page_size": error / none,
        InvalidSequence => "invalid_sequence": error / none,
        InvalidSqliteValue => "invalid_sqlite_value": error / none,
        InvalidTypedPayload => "invalid_typed_payload": error / none,
        JointEventTypeUnsupported => "joint_event_type_unsupported": error / none,
        LabPinReleaseArtifactSealed => "lab_pin_release_artifact_sealed": error / none,
        LabPinReleaseArtifactUnknown => "lab_pin_release_artifact_unknown": error / none,
        LabPinReleaseIdentityMissing => "lab_pin_release_identity_missing": error / none,
        LabPinReleasePinConflict => "lab_pin_release_pin_conflict": error / none,
        LabPinReleasePinNotLab => "lab_pin_release_pin_not_lab": error / none,
        LabPinReleasePinUnknown => "lab_pin_release_pin_unknown": error / none,
        LabPinReleaseRequestConflict => "lab_pin_release_request_conflict": error / none,
        LabPinReleaseRequestMissing => "lab_pin_release_request_missing": error / none,
        LedgerCandidateNotProduction => "ledger_candidate_not_production": error / none,
        LedgerCaptureBufferBusy => "ledger_capture_buffer_busy": warning / none,
        LedgerCaptureBufferOverloaded => "ledger_capture_buffer_overloaded": warning / none,
        LedgerCaptureSpilled => "ledger_capture_spilled": warning / none,
        /// The background table check could not establish or maintain its resource budget.
        /// The daemon reports the cause. A failure after a table passed does not undo that check.
        LedgerCheckBudgetUnavailable => "ledger_check_budget_unavailable": warning / none,
        /// Warning (since 0.12.205, `contracts/ledger-observer.md` §15). A statement of the estimate
        /// before `check_table` failed for the linked cause; the table is begun as without an estimate.
        /// Said once in a round of the table. It is no finding about what the file holds.
        LedgerCheckEstimateFailed => "ledger_check_estimate_failed": warning / none,
        /// Available physical memory (`actual_bytes`) did not meet the current reserve
        /// (`limit_bytes`). Neither this nor a missing budget is an integrity finding.
        LedgerCheckMemoryLow => "ledger_check_memory_low": warning / none,
        /// Warning (since 0.12.196, `contracts/ledger-observer.md` §15). No round of the background
        /// check, a pass over every record and the check of the whole database file, has ended for
        /// `ledger_observer.scrub_overdue_days` (`check_missing`: whether the pass or only the check
        /// after it is missing); said once a day until one ends.
        LedgerCheckOverdue => "ledger_check_overdue": warning / none,
        /// Info (since 0.12.196). How far the background check is: recorded as its pass goes on, so
        /// that the next open goes on there, and said at each open. Since 0.12.200 also said for each
        /// table its whole-file check found sound, and, with the log's length, once for one during
        /// which the write-ahead log passed `ledger_observer.wal_limit_bytes`.
        LedgerCheckProgress => "ledger_check_progress": info / none,
        /// Info (since 0.12.196). A round of the background check ended: every record and the whole
        /// database file were read, and the ledger is sound.
        LedgerCheckRoundEnded => "ledger_check_round_ended": info / none,
        /// Warning (since 0.12.205). The background check put `check_table` off, or did not begin it,
        /// `count` times in a row without finding it sound, the latest time for the linked cause; said
        /// at each `ledger_observer.scrub_table_check_deferrals_warn` (`limit_count`) times.
        LedgerCheckTableDeferred => "ledger_check_table_deferred": warning / none,
        /// Info (since 0.12.205). The background check did not begin `check_table`: by its size, the
        /// pace of the check and the recent growth of the write-ahead log, the log would pass
        /// `ledger_observer.scrub_whole_file_check_wal_limit_bytes` before it was read. It is estimated
        /// again at the end of the next pass, and begun whatever is estimated once it was not for
        /// `ledger_observer.scrub_table_check_deferrals_warn` turns in a row (`check_not_begun`).
        LedgerCheckTableNotBegun => "ledger_check_table_not_begun": info / none,
        /// Error (#411 A51 R4). The close waited `ledger_observer.close_timeout_ms`
        /// (`timeout_ms`) for the writer to answer its shutdown and end, and the writer was still
        /// busy (`stage`, the operation of its command in progress, for `elapsed_ms`); the
        /// writer is left behind so the process can end. A restart clears it. Since 0.12.193 also
        /// the background copy of the write-ahead log (`stage` `ledger_wal_checkpoint`) that did
        /// not end within the same bound: it is left behind, and the close does not fail.
        LedgerCloseTimeout => "ledger_close_timeout": error / none,
        LedgerDatabaseRootMismatch => "ledger_database_root_mismatch": error / none,
        LedgerDumpFailed => "ledger_dump_failed": fatal / none,
        LedgerDumpImported => "ledger_dump_imported": info / none,
        LedgerDumpIncomplete => "ledger_dump_incomplete": warning / none,
        LedgerDumpInvalid => "ledger_dump_invalid": error / none,
        LedgerDumpUnsupported => "ledger_dump_unsupported": fatal / none,
        LedgerFlushDelayed => "ledger_flush_delayed": warning / none,
        LedgerFormatMarkerMismatch => "ledger_format_marker_mismatch": error / none,
        /// Fatal. The database holds a format-1 ledger (written by v0.11, ledger revision 2);
        /// ledger revision 3 refuses it after reading only its format, before any ledger row is
        /// read or written and, at the Runtime's start, before the owner journal and the writer
        /// lock (Workflow #378 A3, no compatibility path).
        LedgerFormatUnsupported => "ledger_format_unsupported": fatal / none,
        LedgerIndexMismatch => "ledger_index_mismatch": error / none,
        LedgerInitializationConflict => "ledger_initialization_conflict": error / none,
        LedgerInsertIncomplete => "ledger_insert_incomplete": error / none,
        LedgerIo => "ledger_io": error / none,
        LedgerJointTransactionUnsupported => "ledger_joint_transaction_unsupported": error / none,
        LedgerMetaMismatch => "ledger_meta_mismatch": error / none,
        LedgerMetaMissing => "ledger_meta_missing": error / none,
        LedgerMigrationConflict => "ledger_migration_conflict": error / none,
        LedgerNotAnEmptyRoot => "ledger_not_an_empty_root": error / none,
        LedgerPrefixBeyondHead => "ledger_prefix_beyond_head": error / none,
        LedgerPrefixIncomplete => "ledger_prefix_incomplete": error / none,
        LedgerPrefixUnsupported => "ledger_prefix_unsupported": error / none,
        LedgerProbeDone => "ledger_probe_done": info / none,
        LedgerReadBudgetExceeded => "ledger_read_budget_exceeded": error / none,
        /// Warning (since 0.12.206, Workflow #285 R2, `contracts/ledger-observer.md` §11.12). The
        /// background check cannot trust the row that says which of the `count` records from
        /// `ledger_sequence` on were reclaimed, so one missing among them is not told from a lost one.
        /// Said once a pass; nothing stops for it.
        LedgerReclaimedUnreadable => "ledger_reclaimed_unreadable": warning / none,
        /// Workflow #285 R4 (since 0.12.206): a database written anew without reclaimed records is not
        /// the same in everything else: the first check (`name`) it did not pass, and of how many
        /// (`count`). It is no database to use.
        LedgerReclaimBuildMismatch => "ledger_reclaim_build_mismatch": error / none,
        /// Workflow #285 R4 (since 0.12.206): a reclaim plan is not as it was written, was judged by
        /// other rules, or is not of this ledger: the member of `plan.json` (`field`). Nothing was
        /// written by it.
        LedgerReclaimPlanMismatch => "ledger_reclaim_plan_mismatch": error / none,
        /// Workflow #285 R4 (since 0.12.206): of an approved reclaim plan too little goes now: `count`
        /// records, and `limit_count` at least have to. `ledger_sequence` is the start line, from which
        /// on everything stays. Nothing was written.
        LedgerReclaimShortfall => "ledger_reclaim_shortfall": error / none,
        /// Workflow #285 R5 (since 0.12.206): a database was not put in the place of the Runtime's
        /// own, for it did not pass the check `name`. Neither file was moved.
        LedgerReclaimPlaceRefused => "ledger_reclaim_place_refused": error / none,
        /// Workflow #285 R5 (since 0.12.206): the state root and the two folders beside it do not
        /// have the database files that a swap or its undoing leaves at any of its steps. No file was
        /// moved.
        LedgerReclaimFilesUnexpected => "ledger_reclaim_files_unexpected": error / none,
        /// Workflow #285 R5 (since 0.12.206): the old database was not put back, for the new one has
        /// `count` records since the swap that may not be lost, the first of them at
        /// `ledger_sequence`. No file was moved.
        LedgerReclaimUndoRefused => "ledger_reclaim_undo_refused": error / none,
        /// Workflow #285 R5 (since 0.12.206): the database a record was to be written back from is not
        /// the one this ledger was made from, or this ledger is none that was: the check `name`.
        /// Nothing was written.
        LedgerReclaimSourceMismatch => "ledger_reclaim_source_mismatch": error / none,
        /// Warning (since 0.12.206, Workflow #285 R9a, `contracts/ledger-observer.md` §11.12). A row
        /// that says what was reclaimed of one run's records does not read, so the run's answer cannot
        /// say whether a step it lacks, or what one recognized, was reclaimed or never recorded. Only
        /// ever the `unread_code` of that answer, never a record.
        LedgerReclaimedRunUnreadable => "ledger_reclaimed_run_unreadable": warning / none,
        LedgerRecordMismatch => "ledger_record_mismatch": error / none,
        LedgerRecordMissing => "ledger_record_missing": error / none,
        LedgerRecordRejected => "ledger_record_rejected": error / none,
        /// Error (Workflow #468 S4a). A run `QueryRuns` would list has records that are no one
        /// run's status (the fold's anomaly, `anomaly=<kind>` in the detail); the page is
        /// refused.
        LedgerRunInconsistent => "ledger_run_inconsistent": error / none,
        LedgerSchemaIncomplete => "ledger_schema_incomplete": error / none,
        LedgerSnapshotBoundaryMismatch => "ledger_snapshot_boundary_mismatch": error / none,
        LedgerSnapshotOverflow => "ledger_snapshot_overflow": error / none,
        LedgerSourceIncomplete => "ledger_source_incomplete": error / none,
        LedgerSqlSelectionMismatch => "ledger_sql_selection_mismatch": error / none,
        LedgerSqliteFailed => "ledger_sqlite_failed": error / none,
        LedgerStatisticsIdentityFailed => "ledger_statistics_identity_failed": error / none,
        LedgerStatisticsPoisoned => "ledger_statistics_poisoned": error / none,
        LedgerStoreMismatch => "ledger_store_mismatch": error / none,
        LedgerStoreRevisionSkipped => "ledger_store_revision_skipped": error / none,
        LedgerTagIndexMismatch => "ledger_tag_index_mismatch": fatal / none,
        LedgerTagKeyUnclassified => "ledger_tag_key_unclassified": warning / none,
        LedgerTaggedEntriesDropped => "ledger_tagged_entries_dropped": info / none,
        LedgerTaggedStateLoaded => "ledger_tagged_state_loaded": info / none,
        LedgerTaggedStateSeeded => "ledger_tagged_state_seeded": info / none,
        LedgerTailUnconfirmed => "ledger_tail_unconfirmed": warning / none,
        LedgerTransactionOwnerMismatch => "ledger_transaction_owner_mismatch": error / none,
        LedgerViewSchemaMismatch => "ledger_view_schema_mismatch": error / none,
        /// Error (the production stop of 2026-12-27). The background copy of the write-ahead log
        /// into the database file failed (`segment_edge` `started`, with its cause) or goes through
        /// again (`ended`); the copy is tried again at every round, and no commit waits for it.
        LedgerWalCheckpointFailed => "ledger_wal_checkpoint_failed": error / none,
        /// Error. The write-ahead log stayed longer than `ledger_observer.wal_limit_bytes` (since
        /// 0.12.200, while the whole-file check reads a table, than
        /// `ledger_observer.scrub_whole_file_check_wal_limit_bytes`) for
        /// `ledger_observer.wal_over_limit_ms` although it is copied in the background
        /// (`started`), is twice as long as when that was last said (no `segment_edge`), or no
        /// longer is over it (`ended`).
        LedgerWalOverLimit => "ledger_wal_over_limit": error / none,
        /// Info. The scrub's whole-file check put a table off: it gave that table's read snapshot back
        /// because the write-ahead log was longer than
        /// `ledger_observer.scrub_whole_file_check_wal_limit_bytes` (the table is now the last of
        /// `check_tables_left`), or did not begin it because the log was not copied back (it stays the
        /// first). It found nothing, and reads the table again at the end of the next pass.
        LedgerWholeFileCheckStopped => "ledger_whole_file_check_stopped": info / none,
        LedgerWriteFailed => "ledger_write_failed": fatal / none,
        LedgerWriteRetried => "ledger_write_retried": warning / none,
        /// Error (incident 12-27, `contracts/ledger-observer.md` §8.2). The writer was stuck in
        /// something that is no write attempt (`stage`, a read or a wait, not moved for
        /// `elapsed_ms`, past `timeout_ms`): it is sealed and dumped as a stuck write is, but no
        /// write failed, and a restart most often clears it, so the watchdog considers one.
        LedgerWriterStuck => "ledger_writer_stuck": error / none,
        MalformedOwnerMetadata => "malformed_owner_metadata": error / none,
        MigrationBindingMismatch => "migration_binding_mismatch": error / none,
        MigrationCanonicalMismatch => "migration_canonical_mismatch": error / none,
        MigrationCompletionMissing => "migration_completion_missing": error / none,
        MigrationIdentityInvalid => "migration_identity_invalid": error / none,
        MigrationIdentityMismatch => "migration_identity_mismatch": error / none,
        MigrationPrefixInvalid => "migration_prefix_invalid": error / none,
        MigrationPrefixMismatch => "migration_prefix_mismatch": error / none,
        MigrationPrefixMissing => "migration_prefix_missing": error / none,
        MigrationProjectionMismatch => "migration_projection_mismatch": error / none,
        MigrationRecordInvalid => "migration_record_invalid": error / none,
        MigrationRequiresImportTransaction => "migration_requires_import_transaction": error / none,
        MigrationSourceChanged => "migration_source_changed": error / none,
        MigrationSourceIncomplete => "migration_source_incomplete": error / none,
        MigrationSourceInvalid => "migration_source_invalid": error / none,
        OutcomeProjectionAdmissionInvalid => "outcome_projection_admission_invalid": error / none,
        OutcomeProjectionAdmissionNotUnique => "outcome_projection_admission_not_unique": error / none,
        OutcomeProjectionIdentityInvalid => "outcome_projection_identity_invalid": error / none,
        OutcomeProjectionIdentityMismatch => "outcome_projection_identity_mismatch": error / none,
        OutcomeProjectionInvalid => "outcome_projection_invalid": error / none,
        OutcomeProjectionLeaseNotUnique => "outcome_projection_lease_not_unique": error / none,
        OutcomeProjectionPositionInvalid => "outcome_projection_position_invalid": error / none,
        OutcomeProjectionTerminalInvalid => "outcome_projection_terminal_invalid": error / none,
        OutcomeProjectionTerminalNotUnique => "outcome_projection_terminal_not_unique": error / none,
        OwnerCheckpointInvalid => "owner_checkpoint_invalid": error / none,
        OwnerCompactionIncompleteTail => "owner_compaction_incomplete_tail": error / none,
        OwnerCompactionMismatch => "owner_compaction_mismatch": error / none,
        OwnerCompactionRepairFailed => "owner_compaction_repair_failed": error / none,
        OwnerJournalTooLarge => "owner_journal_too_large": error / none,
        OwnerMetadataFailed => "owner_metadata_failed": error / none,
        OwnerMetadataSerializationFailed => "owner_metadata_serialization_failed": error / none,
        OwnerReadFailed => "owner_read_failed": error / none,
        OwnerRecordInvalid => "owner_record_invalid": error / none,
        OwnerTailSyncFailed => "owner_tail_sync_failed": error / none,
        OwnerTailTruncateFailed => "owner_tail_truncate_failed": error / none,
        PayloadSchemaMismatch => "payload_schema_mismatch": error / none,
        PayloadTypeMismatch => "payload_type_mismatch": error / none,
        PlanningRecoveryIntervalIncomplete => "planning_recovery_interval_incomplete": error / none,
        PlanningRecoveryIntervalInvalid => "planning_recovery_interval_invalid": error / none,
        PlanningRecoverySequenceOverflow => "planning_recovery_sequence_overflow": error / none,
        PlanningRecoveryUpperMissing => "planning_recovery_upper_missing": error / none,
        /// Error. A record closing a prior owner is not one its own writer's reconcile wrote at this
        /// place. Since 0.12.195 `prior_epoch_refusal` says why, and `path` names the ledger dump
        /// the record is in when a start refused it there.
        PriorEpochCloseAdmissionConflict => "prior_epoch_close_admission_conflict": error / none,
        PriorEpochCloseDeadline => "prior_epoch_close_deadline": error / none,
        PriorEpochCloseInvalid => "prior_epoch_close_invalid": error / none,
        PriorEpochCursorConflict => "prior_epoch_cursor_conflict": error / none,
        PriorEpochIdentifierFailed => "prior_epoch_identifier_failed": error / none,
        PriorEpochImportMissing => "prior_epoch_import_missing": error / none,
        PriorEpochImportPrefixConflict => "prior_epoch_import_prefix_conflict": error / none,
        PriorEpochImportSourceConflict => "prior_epoch_import_source_conflict": error / none,
        PriorEpochNativeProofConflict => "prior_epoch_native_proof_conflict": error / none,
        PriorEpochNativeProofMissing => "prior_epoch_native_proof_missing": error / none,
        PriorEpochSanitizeFailed => "prior_epoch_sanitize_failed": error / none,
        PriorEpochScopePrefixConflict => "prior_epoch_scope_prefix_conflict": error / none,
        PriorEpochScopeRangeConflict => "prior_epoch_scope_range_conflict": error / none,
        PriorEpochScopeSourceConflict => "prior_epoch_scope_source_conflict": error / none,
        PriorEpochStartupBarrierConflict => "prior_epoch_startup_barrier_conflict": error / none,
        PriorEpochUnprovenUnclassified => "prior_epoch_unproven_unclassified": error / none,
        PriorEpochWriterMissing => "prior_epoch_writer_missing": error / none,
        RecoveryEventFailed => "recovery_event_failed": error / none,
        ReleaseBaselineSourceConflict => "release_baseline_source_conflict": fatal / none,
        ReleaseLedgerSourceReferenceInvalid => "release_ledger_source_reference_invalid": fatal / none,
        ReleaseLedgerSourceReferenceMismatch => "release_ledger_source_reference_mismatch": fatal / none,
        ReleaseLedgerSourceStorageMissing => "release_ledger_source_storage_missing": fatal / none,
        ReleaseLedgerSourceTypeUnsupported => "release_ledger_source_type_unsupported": fatal / none,
        RepairRecoveryEventMismatch => "repair_recovery_event_mismatch": error / none,
        RepairRecoveryEventMissing => "repair_recovery_event_missing": error / none,
        RepairStateInconsistent => "repair_state_inconsistent": error / none,
        RepairTailMismatch => "repair_tail_mismatch": error / none,
        RuntimeEventQueryCursorInvalid => "runtime_event_query_cursor_invalid": error / none,
        ScheduledExecutionRecoveryAdmissionNotUnique => "scheduled_execution_recovery_admission_not_unique": error / none,
        ScheduledExecutionRecoveryClockRegressed => "scheduled_execution_recovery_clock_regressed": error / none,
        ScheduledExecutionRecoveryConflict => "scheduled_execution_recovery_conflict": error / none,
        ScheduledExecutionRecoveryDraftInvalid => "scheduled_execution_recovery_draft_invalid": error / none,
        ScheduledExecutionRecoveryDraftTypeInvalid => "scheduled_execution_recovery_draft_type_invalid": error / none,
        ScheduledExecutionRecoveryFactTypeInvalid => "scheduled_execution_recovery_fact_type_invalid": error / none,
        ScheduledExecutionRecoveryFailureConflict => "scheduled_execution_recovery_failure_conflict": error / none,
        ScheduledExecutionRecoveryFailureInvalid => "scheduled_execution_recovery_failure_invalid": error / none,
        ScheduledExecutionRecoveryFailureSeverityAmbiguous => "scheduled_execution_recovery_failure_severity_ambiguous": error / none,
        ScheduledExecutionRecoveryIntentNotUnique => "scheduled_execution_recovery_intent_not_unique": error / none,
        ScheduledExecutionRecoveryInterruptionConflict => "scheduled_execution_recovery_interruption_conflict": error / none,
        ScheduledExecutionRecoveryLeaseNotUnique => "scheduled_execution_recovery_lease_not_unique": error / none,
        ScheduledExecutionRecoveryLinksInvalid => "scheduled_execution_recovery_links_invalid": error / none,
        ScheduledExecutionRecoveryNotUnique => "scheduled_execution_recovery_not_unique": error / none,
        ScheduledExecutionRecoveryOrderInvalid => "scheduled_execution_recovery_order_invalid": error / none,
        ScheduledExecutionRecoveryOutcomeConflict => "scheduled_execution_recovery_outcome_conflict": error / none,
        ScheduledExecutionRecoveryPayloadConflict => "scheduled_execution_recovery_payload_conflict": error / none,
        ScheduledExecutionRecoveryRefusedForTest => "scheduled_execution_recovery_refused_for_test": error / none,
        ScheduledExecutionRecoveryReleaseInvalid => "scheduled_execution_recovery_release_invalid": error / none,
        ScheduledExecutionRecoveryReleaseNotUnique => "scheduled_execution_recovery_release_not_unique": error / none,
        ScheduledExecutionRecoverySeverityInvalid => "scheduled_execution_recovery_severity_invalid": error / none,
        ScheduledExecutionRecoverySuccessConflict => "scheduled_execution_recovery_success_conflict": error / none,
        ScheduledExecutionRecoveryTaskRequestNotUnique => "scheduled_execution_recovery_task_request_not_unique": error / none,
        ScheduledExecutionRecoveryTerminalNotUnique => "scheduled_execution_recovery_terminal_not_unique": error / none,
        ScheduledExecutionRecoveryTimeConflict => "scheduled_execution_recovery_time_conflict": error / none,
        ScheduledRecoveryActionIdFailed => "scheduled_recovery_action_id_failed": error / none,
        ScheduledRecoveryAdmissionNotUnique => "scheduled_recovery_admission_not_unique": error / none,
        ScheduledRecoveryCompletionConflict => "scheduled_recovery_completion_conflict": error / none,
        ScheduledRecoveryCompletionNotUnique => "scheduled_recovery_completion_not_unique": error / none,
        ScheduledRecoveryDraftTypeInvalid => "scheduled_recovery_draft_type_invalid": error / none,
        ScheduledRecoveryEventIdFailed => "scheduled_recovery_event_id_failed": error / none,
        ScheduledRecoveryExecutionLinksConflict => "scheduled_recovery_execution_links_conflict": error / none,
        ScheduledRecoveryExecutionNotUnique => "scheduled_recovery_execution_not_unique": error / none,
        ScheduledRecoveryFactTypeInvalid => "scheduled_recovery_fact_type_invalid": error / none,
        ScheduledRecoveryIntentNotUnique => "scheduled_recovery_intent_not_unique": error / none,
        ScheduledRecoveryLeaseNotUnique => "scheduled_recovery_lease_not_unique": error / none,
        ScheduledRecoveryLinksInvalid => "scheduled_recovery_links_invalid": error / none,
        ScheduledRecoveryPayloadConflict => "scheduled_recovery_payload_conflict": error / none,
        ScheduledRecoveryReleaseNotUnique => "scheduled_recovery_release_not_unique": error / none,
        ScheduledRecoveryReleaseOrderInvalid => "scheduled_recovery_release_order_invalid": error / none,
        ScheduledRecoverySanitizeFailed => "scheduled_recovery_sanitize_failed": error / none,
        ScheduledSettlementContinuationRequired => "scheduled_settlement_continuation_required": error / none,
        SegmentDiscontinuity => "segment_discontinuity": error / none,
        SequenceDiscontinuity => "sequence_discontinuity": error / none,
        SequenceExhausted => "sequence_exhausted": error / none,
        SignatureCatalogByteLimit => "signature_catalog_byte_limit": error / none,
        SignatureCatalogEventLimit => "signature_catalog_event_limit": error / none,
        SignatureCatalogIncomplete => "signature_catalog_incomplete": error / none,
        SignatureCursorOutOfRange => "signature_cursor_out_of_range": error / none,
        SignatureCursorSnapshotMismatch => "signature_cursor_snapshot_mismatch": error / none,
        SignatureDefinitionInvalid => "signature_definition_invalid": error / none,
        SignatureInputScopeInvalid => "signature_input_scope_invalid": error / none,
        SignaturePageInvalid => "signature_page_invalid": error / none,
        SignaturePrefixByteLimit => "signature_prefix_byte_limit": error / none,
        SignaturePrefixEncodingFailed => "signature_prefix_encoding_failed": error / none,
        SignaturePrefixEventLimit => "signature_prefix_event_limit": error / none,
        SignatureRegistrationConflict => "signature_registration_conflict": error / none,
        SignatureRegistrationNotActive => "signature_registration_not_active": error / none,
        SignatureResultInvalid => "signature_result_invalid": error / none,
        SignatureThroughZero => "signature_through_zero": error / none,
        SourceWriterNotClosed => "source_writer_not_closed": error / none,
        SubscriptionClosed => "subscription_closed": error / none,
        SubscriptionLagged => "subscription_lagged": error / none,
        SubscriptionReplayInvalid => "subscription_replay_invalid": error / none,
        SubscriptionSequenceInvalid => "subscription_sequence_invalid": error / none,
        SubscriptionTimeout => "subscription_timeout": error / none,
        UnsupportedEventSchema => "unsupported_event_schema": error / none,
        UnsupportedRepairSchema => "unsupported_repair_schema": error / none,
        UnsupportedWriterSchema => "unsupported_writer_schema": error / none,
        WriterConflict => "writer_conflict": error / none,
        WriterLockUnsafe => "writer_lock_unsafe": error / none,
        WriterMetadataChanged => "writer_metadata_changed": error / none,
        WriterMetadataTooLarge => "writer_metadata_too_large": error / none,
        WriterPanicked => "writer_panicked": error / none,
        WriterResponseTimeout => "writer_response_timeout": error / none,
        WriterSpawnFailed => "writer_spawn_failed": error / none,
        WriterStartCancelled => "writer_start_cancelled": error / none,
        WriterUnavailable => "writer_unavailable": error / none,
    }
}

/// Why the ledger refused a record closing a prior owner before it read what the record says
/// (since 0.12.195; `contracts/ledger-observer.md` §9.4): the value of
/// `prior_epoch_close_admission_conflict`. Written out, not by `outcome_vocabulary!`: the ledger's
/// owner guard reads every item of this crate and resolves the two registry macros only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PriorEpochRefusal {
    /// Its line in the dump is not marked as the record the dump's writer was writing itself:
    /// a dump of a build before 0.12.195, or a record a capture brought.
    NotMarkedOwn,
    /// It is marked so, but the dump's header names another owner than its writer, or none.
    DumpOwnerDiffers,
    /// Its writer is not the ledger's latest owner at its place: another start wrote records
    /// after its writer's.
    WriterNotLatest,
    /// Its origin or its links are not those the ledger gives such a record.
    RecordFormDiffers,
}

impl PriorEpochRefusal {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::NotMarkedOwn => "not_marked_own",
            Self::DumpOwnerDiffers => "dump_owner_differs",
            Self::WriterNotLatest => "writer_not_latest",
            Self::RecordFormDiffers => "record_form_differs",
        }
    }
}

/// The catalog vocabulary `prior_epoch_refusal`.
impl actingcommand_contract::outcome::VocabularyToken for PriorEpochRefusal {
    const VOCABULARY: &'static str = "prior_epoch_refusal";

    fn token(self) -> &'static str {
        self.as_str()
    }
}

actingcommand_contract::outcome_locations! {
    /// The ledger's operations and stages (the `operation` of its errors).
    pub enum LedgerLocation {
        /// Answering a query on a selected ledger read.
        QuerySelection => "ledger_query_selection",
        /// Workflow #383 AO-2: checking the capture queue's policy the writer is opened with.
        ConfigureLedgerCapture => "configure_ledger_capture",
        /// Workflow #383 AO-2: taking a record into the capture queue.
        LedgerCaptureRecord => "ledger_capture_record",
        /// Workflow #383 AO-2: the spill thread writing memory records to the dump file.
        LedgerSpillRecords => "ledger_spill_records",
        /// Workflow #383 AO-2: the flush thread committing captured records.
        LedgerFlushCaptured => "ledger_flush_captured",
        /// Workflow #383 AO-2: maintaining the index table in a batch's transaction.
        LedgerIndexRows => "ledger_index_rows",
        /// Workflow #383 AO-2: writing the previous epoch's tail gap at the start.
        LedgerTailGap => "ledger_tail_gap",
        /// Workflow #383 AO-2: reading the dump segment back from the dump file.
        LedgerReadSpilled => "ledger_read_spilled",
        AcquireWriterLock => "acquire_writer_lock",
        AdmitArtifactEviction => "admit_artifact_eviction",
        AppendDeferred => "append_deferred",
        AppendDurable => "append_durable",
        AppendEvent => "append_event",
        AppendSqliteEvent => "append_sqlite_event",
        AppendTransaction => "append_transaction",
        ApplyRepairCompleted => "apply_repair_completed",
        ApplyRepairPrepared => "apply_repair_prepared",
        ArtifactRetention => "artifact_retention",
        BeginLedgerClassification => "begin_ledger_classification",
        BeginLedgerSchema => "begin_ledger_schema",
        BeginLedgerViewSnapshot => "begin_ledger_view_snapshot",
        BeginLedgerViewUpgrade => "begin_ledger_view_upgrade",
        BeginRuntimeLedger => "begin_runtime_ledger",
        BeginSegmentImport => "begin_segment_import",
        BeginSqliteAppend => "begin_sqlite_append",
        BeginSqliteSnapshot => "begin_sqlite_snapshot",
        BoundReadOnlySegment => "bound_read_only_segment",
        BoundReadOnlySnapshot => "bound_read_only_snapshot",
        BoundReadOnlyWriterMetadata => "bound_read_only_writer_metadata",
        BoundSqliteSnapshot => "bound_sqlite_snapshot",
        BuildPolicyCompletionRecovery => "build_policy_completion_recovery",
        BuildScheduledPolicyRecovery => "build_scheduled_policy_recovery",
        CanonicalizeReadOnlyRoot => "canonicalize_read_only_root",
        CloseJointReadback => "close_joint_readback",
        CloseLedgerClassification => "close_ledger_classification",
        CloseLedgerViewSnapshot => "close_ledger_view_snapshot",
        CloseSqliteSnapshot => "close_sqlite_snapshot",
        CloseWriter => "close_writer",
        CommitLedgerSchema => "commit_ledger_schema",
        CommitLedgerViewUpgrade => "commit_ledger_view_upgrade",
        CommitLegacyWriterMetadata => "commit_legacy_writer_metadata",
        CommitRuntimeLedger => "commit_runtime_ledger",
        CommitSegmentImport => "commit_segment_import",
        CommitSqliteEvent => "commit_sqlite_event",
        ConfigureFingerprinter => "configure_fingerprinter",
        /// Workflow #383 AO-1: checking the write policy the ledger is opened with.
        ConfigureLedgerWritePolicy => "configure_ledger_write_policy",
        ConfigureRedactor => "configure_redactor",
        ConfigureSubscription => "configure_subscription",
        ConfirmDeferred => "confirm_deferred",
        ConvertReadOnlyCorruptLength => "convert_read_only_corrupt_length",
        ConvertReadOnlyCorruptOffset => "convert_read_only_corrupt_offset",
        CountObservedBytes => "count_observed_bytes",
        CountReadOnlyBytes => "count_read_only_bytes",
        CountReadOnlySegments => "count_read_only_segments",
        CountSqliteBytes => "count_sqlite_bytes",
        CountVerifiedPrefixBytes => "count_verified_prefix_bytes",
        CreateIdentifierIssuer => "create_identifier_issuer",
        CreateImportSchema => "create_import_schema",
        CreateLedgerViews => "create_ledger_views",
        CreateRuntimeLedger => "create_runtime_ledger",
        CreateRuntimeLedgerRoot => "create_runtime_ledger_root",
        CreateWriterLock => "create_writer_lock",
        DecodeCutoverMarker => "decode_cutover_marker",
        DecodeReadOnlySegment => "decode_read_only_segment",
        DecodeRepairJournal => "decode_repair_journal",
        DecodeSqliteColumn => "decode_sqlite_column",
        DecodeSqliteRecord => "decode_sqlite_record",
        DecodeWriterMetadata => "decode_writer_metadata",
        DeliverSubscription => "deliver_subscription",
        DeriveQuarantineKey => "derive_quarantine_key",
        DeriveRecoveryEventId => "derive_recovery_event_id",
        EncodeCutoverMarker => "encode_cutover_marker",
        EncodeImportRecord => "encode_import_record",
        EncodeLedgerQuery => "encode_ledger_query",
        EncodeMigrationIdentity => "encode_migration_identity",
        EncodeSourceMaterial => "encode_source_material",
        /// #422 RB-1: the reader pool's background build of its Lab relations at its start.
        BuildLabRelations => "build_lab_relations",
        /// #422 LN-7c R: the writer open's fill of the frame index (its gap and backfill).
        BuildLedgerFrameRefs => "build_ledger_frame_refs",
        /// Workflow #468 S1: the writer open's step of the run index (its tables and extent).
        BuildLedgerRunFacts => "build_ledger_run_facts",
        FinishArtifactEviction => "finish_artifact_eviction",
        /// #422 LN-7c Q: the writer keeps the objects of the live frames only, at a cleaner pass
        /// start.
        FrameRetentionLiveObjects => "frame_retention_live_objects",
        FrameRetentionView => "frame_retention_view",
        FreezeSegmentImportSource => "freeze_segment_import_source",
        /// Workflow #383 AO-1: importing a dump at the start, before any new record.
        ImportLedgerDump => "import_ledger_dump",
        IncrementReadOnlySequence => "increment_read_only_sequence",
        IncrementSequence => "increment_sequence",
        InitializeLedgerSchema => "initialize_ledger_schema",
        InitializeRuntimeLedger => "initialize_runtime_ledger",
        InitializeSqliteLedger => "initialize_sqlite_ledger",
        InsertSqliteRecord => "insert_sqlite_record",
        InspectCandidateFormat => "inspect_candidate_format",
        InspectCandidateWriterLock => "inspect_candidate_writer_lock",
        InspectEvidenceDatabase => "inspect_evidence_database",
        InspectEvidenceKey => "inspect_evidence_key",
        InspectLedgerMarkerSchema => "inspect_ledger_marker_schema",
        InspectLedgerSchema => "inspect_ledger_schema",
        InspectLedgerViews => "inspect_ledger_views",
        InspectLockedWriterMetadata => "inspect_locked_writer_metadata",
        InspectRuntimeLedger => "inspect_runtime_ledger",
        InspectWriterLock => "inspect_writer_lock",
        IssueRecoveryEventId => "issue_recovery_event_id",
        JoinCancelledWriter => "join_cancelled_writer",
        JoinWriter => "join_writer",
        LatestSequence => "latest_sequence",
        /// Workflow #383 AO-1: the probe that watches the start of the write attempt in progress.
        LedgerAttemptWatch => "ledger_attempt_watch",
        /// Workflow #383 AO-1: writing one record with its retries.
        LedgerWriteRetry => "ledger_write_retry",
        /// #422 LN-9: the paced background scrub of the whole chain on its own connection.
        LedgerScrub => "ledger_scrub",
        /// Workflow #468 S2a: the run index's background fill (the gap above its extent, then the
        /// records below it) on its own read connection, each page written on the shared one.
        LedgerRunFactsFill => "ledger_run_facts_fill",
        /// Copying the write-ahead log back into the database file on a thread and a connection of
        /// its own, so that no commit does it.
        LedgerWalCheckpoint => "ledger_wal_checkpoint",
        /// Workflow #285 M1: the usage tally, its tables at the writer open, its counts' write with
        /// a batch and at the close, and its read.
        LedgerUsageTally => "ledger_usage_tally",
        /// Workflow #285 R1: judging which records a reclaim would let go, on a stopped ledger or a
        /// marked copy of one.
        LedgerReclaimPlan => "ledger_reclaim_plan",
        /// Workflow #285 R4: writing a new database without the records an approved plan lets go.
        LedgerReclaimBuild => "ledger_reclaim_build",
        /// Workflow #285 R4: comparing a database written anew with the one it was made from.
        LedgerReclaimCompare => "ledger_reclaim_compare",
        /// Workflow #285 R5: putting a database written anew in the place of a stopped root's own.
        LedgerReclaimSwap => "ledger_reclaim_swap",
        /// Workflow #285 R5: putting the old database back.
        LedgerReclaimUndo => "ledger_reclaim_undo",
        /// Workflow #285 R5: writing reclaimed records back from the old database.
        LedgerReclaimRestore => "ledger_reclaim_restore",
        /// Workflow #285 (since 0.12.206): where a time stands among the ledger's records, where a
        /// run's records lie, or what was reclaimed of them, by point reads on a read-only connection.
        LedgerPointRead => "ledger_point_read",
        ListSegments => "list_segments",
        LocateReadOnlyCorruptTail => "locate_read_only_corrupt_tail",
        LockWriterWithoutMetadataWrite => "lock_writer_without_metadata_write",
        MaintainLedger => "maintain_ledger",
        MarkDatabaseFormat => "mark_database_format",
        OpenLedgerMetadata => "open_ledger_metadata",
        OpenMaintenanceWriterLock => "open_maintenance_writer_lock",
        OpenReadOnlySegment => "open_read_only_segment",
        OpenReadOnlyWriterMetadata => "open_read_only_writer_metadata",
        OpenRuntimeEvidence => "open_runtime_evidence",
        OpenRuntimeLedger => "open_runtime_ledger",
        OpenSqliteCandidate => "open_sqlite_candidate",
        OpenSqliteLedger => "open_sqlite_ledger",
        OpenWriterLock => "open_writer_lock",
        ParseReadOnlySegment => "parse_read_only_segment",
        ParseReadOnlyWriterMetadata => "parse_read_only_writer_metadata",
        ParseReadOnlyWriterMetadataBlank => "parse_read_only_writer_metadata_blank",
        ParseReadOnlyWriterMetadataTail => "parse_read_only_writer_metadata_tail",
        ParseRepairHash => "parse_repair_hash",
        ParseRepairJournal => "parse_repair_journal",
        ParseRepairJournalBlank => "parse_repair_journal_blank",
        ParseRepairJournalTail => "parse_repair_journal_tail",
        ParseSqliteRecord => "parse_sqlite_record",
        ParseWriterMetadata => "parse_writer_metadata",
        // `prepare_ledger_view_query`, `read_ledger_view_sequence` and `verify_ledger_prefix` are
        // retired in 0.12.200 (Workflow #378, the coordinator's ruling of 12-28): a view page reads
        // whole rows through the shared row reader and checks the stored head, and no prefix is kept.
        PrepareMigration => "prepare_migration",
        PrepareSqliteRead => "prepare_sqlite_read",
        ProjectEventPage => "project_event_page",
        ProjectEvents => "project_events",
        ProjectLedgerViewPage => "project_ledger_view_page",
        ProjectSchedulingOutcomes => "project_scheduling_outcomes",
        ProjectSqliteRecord => "project_sqlite_record",
        QueryEventPage => "query_event_page",
        QueryEvents => "query_events",
        /// #422 LN-7c Q: the frame cleaner's ledger query (statements W, L and K, a moved frame's
        /// owner point, a frame's verified row) on its own read-only connection.
        QueryFrameRetention => "query_frame_retention",
        /// Workflow #468 S4a: a `QueryRuns` page read by the reader pool in one read transaction
        /// (the run index's coverage and candidates, each run's own records).
        QueryLedgerRuns => "query_ledger_runs",
        QueryLedgerView => "query_ledger_view",
        QueryReadOnlyEventPage => "query_read_only_event_page",
        QuerySqliteRows => "query_sqlite_rows",
        ReadCanonicalRecord => "read_canonical_record",
        ReadClock => "read_clock",
        ReadCutoverMarker => "read_cutover_marker",
        ReadDatabaseFormat => "read_database_format",
        ReadJointCommit => "read_joint_commit",
        ReadLedgerView => "read_ledger_view",
        /// Workflow #383 AO-1: reading the ledger back before a failed write is tried again.
        ReadBackLedgerWrite => "read_back_ledger_write",
        ReadLockedWriterMetadata => "read_locked_writer_metadata",
        ReadOnlyEventSchema => "read_only_event_schema",
        ReadOnlySnapshot => "read_only_snapshot",
        ReadOwnerFile => "read_owner_file",
        ReadReadOnlySegment => "read_read_only_segment",
        ReadReadOnlyWriterMetadata => "read_read_only_writer_metadata",
        ReadRepairJournal => "read_repair_journal",
        ReadSegmentEntry => "read_segment_entry",
        ReadSqliteMeta => "read_sqlite_meta",
        ReadSqlitePrefix => "read_sqlite_prefix",
        ReadSqliteRow => "read_sqlite_row",
        ReadSqliteSnapshot => "read_sqlite_snapshot",
        ReadWriterHealth => "read_writer_health",
        ReadWriterMetadata => "read_writer_metadata",
        ReadWriterMetadataTail => "read_writer_metadata_tail",
        ReceiveSubscription => "receive_subscription",
        ReceiveSubscriptionTerminal => "receive_subscription_terminal",
        ReconcilePriorEpochCloses => "reconcile_prior_epoch_closes",
        ReconcileScheduledPolicySettlement => "reconcile_scheduled_policy_settlement",
        RecordCommitStatistics => "record_commit_statistics",
        RecoverEventIds => "recover_event_ids",
        RecoverEventSchema => "recover_event_schema",
        RecoverOwnerFile => "recover_owner_file",
        RecoverPlanningSignalPage => "recover_planning_signal_page",
        RecoverPolicyCompletion => "recover_policy_completion",
        RecoverSequence => "recover_sequence",
        RecoverSqliteSequence => "recover_sqlite_sequence",
        ReleaseWriterLock => "release_writer_lock",
        ReplaySubscription => "replay_subscription",
        ResolveCandidateRoot => "resolve_candidate_root",
        ResolveDatabaseRoot => "resolve_database_root",
        ResolveLedgerArtifact => "resolve_ledger_artifact",
        ResolveMaintenanceRoot => "resolve_maintenance_root",
        RetentionCandidates => "retention_candidates",
        RollbackImportDryRun => "rollback_import_dry_run",
        RollbackJointEvent => "rollback_joint_event",
        RollbackLedgerSchema => "rollback_ledger_schema",
        RollbackLedgerViewSnapshot => "rollback_ledger_view_snapshot",
        RollbackLedgerViewUpgrade => "rollback_ledger_view_upgrade",
        RollbackRuntimeLedger => "rollback_runtime_ledger",
        RollbackSegmentImport => "rollback_segment_import",
        SampleCommitStatistics => "sample_commit_statistics",
        SanitizeRecoveryEvent => "sanitize_recovery_event",
        SeekLockedWriterMetadata => "seek_locked_writer_metadata",
        SeekWriterMetadata => "seek_writer_metadata",
        SeekWriterMetadataAppend => "seek_writer_metadata_append",
        SeekWriterMetadataTail => "seek_writer_metadata_tail",
        SerializeEvent => "serialize_event",
        SerializeWriterMetadata => "serialize_writer_metadata",
        ShutdownWriter => "shutdown_writer",
        SpawnWriter => "spawn_writer",
        StartCommitStatistics => "start_commit_statistics",
        StartWriter => "start_writer",
        StatReadOnlyRoot => "stat_read_only_root",
        StatReadOnlySegment => "stat_read_only_segment",
        StatReadOnlyWriterMetadata => "stat_read_only_writer_metadata",
        SubscribeEvents => "subscribe_events",
        SyncWriterMetadata => "sync_writer_metadata",
        SyncWriterMetadataTail => "sync_writer_metadata_tail",
        TruncateWriterMetadataTail => "truncate_writer_metadata_tail",
        UnlockMaintenanceWriter => "unlock_maintenance_writer",
        UpdateSqliteHead => "update_sqlite_head",
        UpgradeLedgerViews => "upgrade_ledger_views",
        ValidateCutoverMarker => "validate_cutover_marker",
        ValidateImportRepairs => "validate_import_repairs",
        ValidateIngressCapacity => "validate_ingress_capacity",
        ValidateMaintenanceWriter => "validate_maintenance_writer",
        ValidateMigrationCompletion => "validate_migration_completion",
        ValidateMigrationRecord => "validate_migration_record",
        ValidateOwnerCheckpoint => "validate_owner_checkpoint",
        ValidateOwnerFile => "validate_owner_file",
        ValidateOwnerId => "validate_owner_id",
        ValidatePersistedEvent => "validate_persisted_event",
        ValidateReadOnlyLineType => "validate_read_only_line_type",
        ValidateReadOnlyPersistedEvent => "validate_read_only_persisted_event",
        ValidateReadOnlyRoot => "validate_read_only_root",
        ValidateRecoveredScheduledEvent => "validate_recovered_scheduled_event",
        ValidateRepairIdentity => "validate_repair_identity",
        ValidateRepairLengths => "validate_repair_lengths",
        ValidateRepairRecord => "validate_repair_record",
        ValidateRepairSegments => "validate_repair_segments",
        ValidateReplayPage => "validate_replay_page",
        ValidateRoot => "validate_root",
        ValidateSanitizedEvent => "validate_sanitized_event",
        ValidateSegmentImportSource => "validate_segment_import_source",
        ValidateSubscriptionCapacity => "validate_subscription_capacity",
        ValidateWriterMetadata => "validate_writer_metadata",
        VerifyCutoverPrefix => "verify_cutover_prefix",
        VerifyDatabaseFormat => "verify_database_format",
        VerifyEmptyLedgerFormat => "verify_empty_ledger_format",
        /// #422 LN-7c V: `ledger-maintenance verify`'s check of the frame cleaner's statements
        /// against the full view.
        VerifyFrameQuery => "verify_frame_query",
        VerifyImportQuarantine => "verify_import_quarantine",
        VerifyImportTransaction => "verify_import_transaction",
        /// #422 LN-7c R: the scrub's and `ledger-maintenance verify`'s check of the frame index.
        VerifyLedgerFrameRefs => "verify_ledger_frame_refs",
        /// Workflow #468 S1: the check of the run index's extent.
        VerifyLedgerRunFacts => "verify_ledger_run_facts",
        VerifyLedgerViews => "verify_ledger_views",
        VerifyRecoveryEvent => "verify_recovery_event",
        VerifyReleaseLedgerSource => "verify_release_ledger_source",
        VerifyRepairTail => "verify_repair_tail",
        VerifySqliteHead => "verify_sqlite_head",
        VerifySqlitePrefix => "verify_sqlite_prefix",
        VerifySqliteRecord => "verify_sqlite_record",
        VerifySqliteRelations => "verify_sqlite_relations",
        VerifyTransactionEvent => "verify_transaction_event",
        /// Workflow #383 AO-1: writing the dump file and stopping fatally.
        WriteLedgerDump => "write_ledger_dump",
        /// #422 LN-7c R: writing a batch's frame index rows and extent in its transaction.
        WriteLedgerFrameRefs => "write_ledger_frame_refs",
        /// Workflow #285 R1: writing the three files of a reclaim plan.
        WriteLedgerReclaimPlan => "write_ledger_reclaim_plan",
        /// Workflow #468 S1: writing a batch's run index rows and extent in its transaction.
        WriteLedgerRunFacts => "write_ledger_run_facts",
        WriteWriterMetadata => "write_writer_metadata",
    }
}
