// SPDX-License-Identifier: AGPL-3.0-only

//! The scheduling policy's outcome codes (Workflow #378). Every entry is listed in the fragment
//! `contracts/outcome-codes/policy.json`; the outcome guard (G1) checks both directions.
//! A decision reason carries its code as an outcome, with its values; its detail is
//! developer text only (Workflow #378 A2-P). Spellings several owners use with one meaning
//! are the contract's (`SharedCode`).

actingcommand_contract::outcome_codes! {
    /// The scheduling policy's codes: D2 S1 registered the first three ahead of the A2 sweep
    /// (Workflow #384); A2d registers the rest of the crate (Workflow #378); Workflow #411 B15
    /// R0 registers the remedy reasons at the end, ahead of the slices that emit them.
    pub enum PolicyCode {
        /// Warning. A candidate's selection document read a realistic instance fact key (one
        /// that recognition writes) whose value is unknown, and no reader can refresh it: the
        /// candidate is deferred with no wake, until the facts, the catalog or the
        /// configuration change (keys `instance_id`, `fact_key`, `unknown_reason`; optional
        /// `reader_problem`).
        FactRefreshUnbound => "fact_refresh_unbound": warning / none,
        /// Info (Workflow #384 D2-S4). The instance's recognition maintenance package is
        /// requested for a realistic key a candidate on the instance read as unknown: a reason
        /// of the package's own decision and dispatch chain, one per key (keys `instance_id`,
        /// `fact_key`, `unknown_reason`; optional `rule_id`).
        FactRefreshRequested => "fact_refresh_requested": info / none,
        /// Info (Workflow #384 D2-S4). A candidate waits for the instance's recognition
        /// maintenance package to read a key it reads: the package is selected this round, or
        /// is held back for now (keys `instance_id`, `fact_key`, `unknown_reason`, `package_id`;
        /// optional `gate_code`, `failure_code`, `next_eligible_unix_ms`).
        FactRefreshPending => "fact_refresh_pending": info / none,
        /// Warning (Workflow #384 D2-S4). The package's latest dispatch since the Runtime loaded
        /// the instance facts succeeded and still left the key unknown: it gave no reading of
        /// the key, or one recognition could not use (keys `instance_id`, `fact_key`,
        /// `unknown_reason`, `package_id`; optional `next_eligible_unix_ms`).
        FactRefreshUnresolved => "fact_refresh_unresolved": warning / none,
        /// Warning (Workflow #384 D2-S4). A limit holds the package back (keys `instance_id`,
        /// `fact_key`, `package_id`, `refresh_limit`; optional `gate_code`,
        /// `next_eligible_unix_ms`).
        FactRefreshExhausted => "fact_refresh_exhausted": warning / none,
        /// Info (Workflow #384 D2-S5). The candidates of an instance no longer wait for a key
        /// they waited for: only a transition of the fact refresh recorder, never a decision
        /// reason (keys `instance_id`, `fact_key`; optional `package_id`).
        FactRefreshResolved => "fact_refresh_resolved": info / none,
        /// Warning. A candidate's selection document read an input that no reading can
        /// supply (an instruction key, pack data, a fixed field or a lookup that covers no
        /// value) and found it unknown: the candidate is deferred with no wake, until the facts
        /// or the catalog change (keys `instance_id`, `rule_id`, `unknown_reason`).
        SelectionInputUnknown => "selection_input_unknown": warning / none,
        /// Warning. A scheduling-layer selection document declares a `drop_candidate` or a
        /// substitute clause, which the scheduling layer does not apply (keys `rule_id`,
        /// `unknown_clause`).
        SelectionUnknownClauseIgnored => "selection_unknown_clause_ignored": warning / declaration_error,
        // Catalog compile diagnostics (`CatalogDiagnosticCode`); the spellings other owners also
        // use are the contract's `SharedCode`s.
        CatalogTooLarge => "catalog_too_large": error / none,
        UnknownField => "unknown_field": error / none,
        DescriptorMismatch => "descriptor_mismatch": error / none,
        PredicateUnreachable => "predicate_unreachable": error / none,
        PredicateUncomputable => "predicate_uncomputable": error / none,
        LoopBudgetMissing => "loop_budget_missing": error / none,
        EffectIncompatible => "effect_incompatible": error / none,
        ApprovalMissing => "approval_missing": error / none,
        PrioritySelectionWithoutDocument => "priority_selection_without_document": error / none,
        PrioritySelectionPercentileInvalid => "priority_selection_percentile_invalid": error / none,
        // Policy evaluation failures (`PolicyEvaluationError`).
        PolicyEvaluationInputInvalid => "policy_evaluation_input_invalid": error / none,
        PolicyEvaluationFactTypeMismatch => "policy_evaluation_fact_type_mismatch": error / none,
        PolicyEvaluationNumericOverflow => "policy_evaluation_numeric_overflow": error / none,
        ScoreOverflow => "score_overflow": error / none,
        SelectionPolicyInvalid => "selection_policy_invalid": error / none,
        // Scheduling decision reasons.
        ScopeWithoutInstance => "scope_without_instance": info / none,
        FailureRetryImmediate => "failure_retry_immediate": info / none,
        TriggerFalse => "trigger_false": info / none,
        TriggerUnknown => "trigger_unknown": info / none,
        FeedbackStopTrue => "feedback_stop_true": info / none,
        FeedbackStopUnknown => "feedback_stop_unknown": info / none,
        TaskCooldownActive => "task_cooldown_active": info / none,
        InstanceAlreadySelected => "instance_already_selected": info / none,
        /// Info. A heavy candidate waits: the host's heavy-scene slots are taken by heavy
        /// dispatches admitted or running and by heavy ones chosen earlier in the round (keys
        /// `used`, `limit_count`, `admitted_count`, `round_selected_count`; Workflow #427-B).
        /// `host_budget_deferred`, the in-round CPU/GPU/IO deduction's reason, is retired.
        HeavySceneBudgetDeferred => "heavy_scene_budget_deferred": info / none,
        PlacementSelected => "placement_selected": info / none,
        RankBreakdown => "rank_breakdown": info / none,
        DecisionRecord => "decision_record": info / none,
        InstanceUnavailable => "instance_unavailable": info / none,
        CapabilityMissing => "capability_missing": info / none,
        InstanceOverrideDisabled => "instance_override_disabled": info / none,
        ActivityProfileMissing => "activity_profile_missing": info / none,
        /// Info. A heavy candidate is blocked at placement: the heavy dispatches admitted or
        /// running already take every heavy-scene slot of its host (keys `used`, `limit_count`,
        /// `admitted_count`, `round_selected_count` 0; Workflow #427-B).
        HeavySceneBudgetExhausted => "heavy_scene_budget_exhausted": info / none,
        HostCapacityInsufficient => "host_capacity_insufficient": info / none,
        ScoreDeferred => "score_deferred": info / none,
        ScorePromoted => "score_promoted": info / none,
        ScoreAgingCap => "score_aging_cap": info / none,
        TimelineUnavailable => "timeline_unavailable": info / none,
        TimelineActive => "timeline_active": info / none,
        /// Info (Workflow #361 R7). A clock predicate with `missed: skip_after` is not due: its
        /// latest occurrence was not served before its grace ran out, so the clock waits for
        /// its next occurrence (keys `occurrence_unix_ms`, `grace_ms`).
        ClockOccurrenceExpired => "clock_occurrence_expired": info / none,
        // Resource target reasons and failures.
        ResourceTargets => "resource_targets": info / none,
        ResourceWeights => "resource_weights": info / none,
        ResourceTargetPolicyIgnored => "resource_target_policy_ignored": warning / none,
        ResourceTargetPolicyUnreadable => "resource_target_policy_unreadable": warning / none,
        ResourceTargetPolicyExpired => "resource_target_policy_expired": info / none,
        ResourceTargetTasksUnevaluable => "resource_target_tasks_unevaluable": warning / none,
        ResourceTargetsParserCodeUnexpected => "resource_targets_parser_code_unexpected": error / none,
        ResourceTargetsCanonicalEncodeFailed => "resource_targets_canonical_encode_failed": error / none,
        ResourceTargetsViewEncodeFailed => "resource_targets_view_encode_failed": error / none,
        MalformedRows => "malformed_rows": error / none,
        // Forward projection (`ForwardError`) and its evidence gaps.
        ForwardProjectionInvalid => "forward_projection_invalid": error / none,
        ForwardProjectionOverflow => "forward_projection_overflow": error / none,
        StepBudgetExhausted => "step_budget_exhausted": warning / none,
        EffectEvidenceInsufficient => "effect_evidence_insufficient": warning / none,
        // Strategic report projection (`StrategyError`) and its planning-lane reasons.
        StrategyReportInvalid => "strategy_report_invalid": error / none,
        StrategyCatalogMismatch => "strategy_catalog_mismatch": error / none,
        StrategyTemplateAmbiguous => "strategy_template_ambiguous": error / none,
        StrategyNumericOverflow => "strategy_numeric_overflow": error / none,
        ExecutionContinues => "execution_continues": info / none,
        NoConditionalTemplateMatched => "no_conditional_template_matched": info / none,
        PinnedObservationMissing => "pinned_observation_missing": info / none,
        /// Info. Workflow #378 A2-P.
        TaskEligible => "task_eligible": info / none,
        /// Info. Workflow #378 A2-P.
        RankAssigned => "rank_assigned": info / none,
        /// Info. Workflow #378 A2-P.
        ScoreComputed => "score_computed": info / none,
        /// Info. Workflow #378 A2-P (keys `rule_id`).
        ScoreUnknown => "score_unknown": info / none,
        /// Info. Workflow #378 A2-P.
        ScoreCostUnknown => "score_cost_unknown": info / none,
        /// Info. Workflow #378 A2-P (keys `task_id`).
        DecisionCandidateNotSelected => "decision_candidate_not_selected": info / none,
        /// Info. Workflow #378 A2-P (keys `resource_target_id`).
        ResourceTargetUnmapped => "resource_target_unmapped": info / none,
        /// Info. Workflow #378 A2-P (keys `resource_target_id`).
        ResourceTargetOverride => "resource_target_override": info / none,
        /// Info. Workflow #378 A2-P (keys `resource_target_id`).
        ResourceTargetPending => "resource_target_pending": info / none,
        /// Info. Workflow #378 A2-P (keys `resource_target_id`).
        ResourceTargetSatisfied => "resource_target_satisfied": info / none,
        /// Info. Workflow #378 A2-P (keys `resource_target_id`).
        ResourceTargetApplied => "resource_target_applied": info / none,
        // ---- Workflow #411 B15 R0 (declared remedies, `contracts/remedies.md`): registered
        // ahead of the slices that emit them (R2 the evaluator's plan, R4 the host's signals);
        // begin ----
        /// Info. A blocked task is held until the remedy its result declares is served (keys
        /// `task_id`, `instance_id`, `outcome_key`, `need`, `decision_id`; optional `gate_code`,
        /// `next_eligible_unix_ms`; R2).
        PolicyRemedyWaiting => "policy_remedy_waiting": info / none,
        /// Info. A provider of an allowed capability is treated as triggered and promoted for a
        /// blocked task (keys `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`,
        /// `capability`, `capabilities_allowed`, `capabilities_declared`, `remedy_source`,
        /// `remedy_depth`, `count`, `limit_count`, `irreversible`; R2).
        PolicyRemedyRequested => "policy_remedy_requested": info / none,
        /// Info. A blocked task is retried once after its remedy ran (keys `task_id`,
        /// `instance_id`, `decision_id`, `outcome_key`, `capability`, `remedy_depth`, `count`,
        /// `limit_count`; R2).
        PolicyRemedyRetry => "policy_remedy_retry": info / none,
        /// Warning. A blocked task stopped for a person: no source allows a usable remedy (keys
        /// `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`, `remedy_problem`,
        /// `remedy_inputs_digest`; optional `remedy_source`, `capability`; R2, R4).
        PolicyRemedyUnchosen => "policy_remedy_unchosen": warning / none,
        /// Error. A blocked task stopped for a person: an allowed remedy has no task that can
        /// serve it (keys as `PolicyRemedyUnchosen`; R2, R4).
        PolicyRemedyUnavailable => "policy_remedy_unavailable": error / none,
        /// Warning. A blocked task stopped for a person: its remedies ran as often as the round
        /// allows, or the chain reached three layers (keys as `PolicyRemedyUnchosen`, and
        /// `count`, `limit_count`, `remedy_depth`; R2, R4).
        PolicyRemedyExhausted => "policy_remedy_exhausted": warning / none,
        /// Info. A stopped blocked task was released: its remedy inputs changed or a person
        /// lifted it (keys `task_id`, `instance_id`, `decision_id`, `remedy_inputs_digest`; R2,
        /// R4).
        PolicyRemedyLifted => "policy_remedy_lifted": info / none,
        /// Warning. A remedy round ended with its activity window before the remedy was served
        /// (keys `task_id`, `instance_id`, `decision_id`, `outcome_key`, `need`,
        /// `window_end_unix_ms`; optional `gate_code`; R2, R4).
        PolicyRemedyExpired => "policy_remedy_expired": warning / none,
        /// Info. The read-only parameters a policy dispatch hands to its run (keys
        /// `run_parameters`; R2; the channel Workflow #411 B8 shares).
        PolicyDispatchParameters => "policy_dispatch_parameters": info / none,
        // ---- Workflow #411 B15 R0: end ----
        // ---- Workflow #405 W1 (fact-time wake, `contracts/scheduling/README.md`, "Fact-time
        // wake"): begin ----
        /// Info. A `fact_time_reached` predicate is false because the time its fact holds plus
        /// its `offset_ms` has not come yet; the evaluation wakes at that instant (keys
        /// `fact_key`, `next_eligible_unix_ms`).
        FactTimePending => "fact_time_pending": info / none,
        /// Info. A `fact_time_reached` predicate is false because its fact gives no time; no
        /// fact refresh is requested (keys `fact_key`, `fact_time_problem`).
        FactTimeUnavailable => "fact_time_unavailable": info / none,
        // ---- Workflow #405 W1: end ----
        // ---- Workflow #411 B41 (chain handover, `contracts/scheduling/README.md`, "Chain
        // Handover"): begin ----
        /// Info. A candidate waits for the chain step that goes first on its instance: a chain's
        /// predecessor run ended on a page the step's package starts on, and the step is
        /// dispatched this round (keys `instance_id`, `task_id` the step, `page_id` the page).
        PolicyChainHandoverWaiting => "policy_chain_handover_waiting": info / none,
        // ---- Workflow #411 B41: end ----
        // ---- Workflow #411 B16 part 2 (task reserves, `contracts/scheduling/README.md`, "Task
        // Reserves"): begin ----
        /// Info. A candidate is not admitted this round: running it would leave a pool below the
        /// reserve its task declares, alone or after the consumption that goes first (keys
        /// `pool_id`, `reserve_at_least`; optional `amount_after`, absent when the pool's amount
        /// is unknown, and `task_id`, the task whose consumption goes first).
        ResourceReserveInsufficient => "resource_reserve_insufficient": info / none,
        // ---- Workflow #411 B16 part 2: end ----
        // ---- SCH-M CF-1 (condition edges, `contracts/scheduling/README.md`, "Condition
        // edges"): begin ----
        /// Info. A `dependency_completed` predicate with `since_own_run` is false: the
        /// predecessor's latest terminal is accepted, but this task's latest run succeeded and
        /// was dispatched no earlier than the predecessor's latest dispatch, so it already served
        /// that terminal (keys `task_id` this task, `predecessor_task_id`).
        DependencyAlreadyServed => "dependency_already_served": info / none,
        /// Info. A `fact_time_reached` predicate with `once_per_reading` is false: the time its
        /// fact holds was served by this task's latest run, which succeeded and was dispatched at
        /// or after that time plus the offset and the reading's observation; no wake, the next
        /// reading wakes the scheduler (keys `fact_key`, `served_by_dispatch_unix_ms`).
        FactTimeServed => "fact_time_served": info / none,
        // ---- SCH-M CF-1: end ----
        // ---- #386 CF-4 (fact references, `contracts/scheduling/README.md`, "Fact
        // references"): begin ----
        /// Info. A `fact` predicate that compares its fact with another fact plus an offset is
        /// false because the referenced fact gives no integer: it is missing, its confidence is
        /// 0, it is older than the predicate's `max_age_ms`, it is past its own expiry, or it
        /// holds no integer. No wake and no fact refresh (keys `fact_key` the referenced fact,
        /// `unknown_reason`). #386 CF-5: likewise a `resource_projection` whose value is a fact
        /// of the pool's scope plus an offset.
        FactReferenceUnavailable => "fact_reference_unavailable": info / none,
        // ---- #386 CF-4: end ----
        // ---- Workflow #427-B (shared run limits, `contracts/scheduling/README.md`, "Shared
        // run limits"): begin ----
        /// Info. A candidate waits: `performance.pacing.max_concurrent_runs` policy dispatches
        /// are admitted or running across every instance, or chosen earlier in the round
        /// (keys `used`, `limit_count`, `admitted_count`, `round_selected_count`).
        PolicyConcurrentRunsDeferred => "policy_concurrent_runs_deferred": info / none,
        // ---- Workflow #427-B: end ----
        // ---- SS-5 (self-read fact probe, `contracts/scheduling/README.md`, "Self-read fact
        // probe"): begin ----
        /// Info. A `fact` predicate with `on_unknown: probe` reads its fact as unknown. Without
        /// `served_by_dispatch_unix_ms` the predicate is true: the task is admitted so that its
        /// run reads the fact, and no fact refresh is requested. With it the predicate is false,
        /// no wake: this task's latest run succeeded and was dispatched in the fact's current
        /// unknown period, after the latest reset that clears the key and after the expiry of the
        /// fact's last reading (keys `fact_key`, `unknown_reason`; optional
        /// `served_by_dispatch_unix_ms`).
        FactProbe => "fact_probe": info / none,
        // ---- SS-5: end ----
        // ---- SS-4 (the no-progress guard, `contracts/scheduling/README.md`, "No-progress
        // guard"): begin ----
        /// Info. The pair's latest run succeeded, and since its admission none of the facts the
        /// admission read for it (its basis) has a reading whose value differs from the one the
        /// admission read: the pair is not dispatched, no wake, until one has (keys
        /// `basis_readings` one record per basis key with the admission's reading, at most 32,
        /// Workflow #522 BOOK-B4a-2: with `pool_amount_source` where it was the key's booked value;
        /// `served_by_dispatch_unix_ms` the run's dispatch).
        PolicyNoProgress => "policy_no_progress": info / none,
        // ---- SS-4: end ----
        // ---- SS-2b (net benefit within a tier, `contracts/scheduling/README.md`, "Net benefit
        // within a tier"): begin ----
        /// Info. A judged candidate's net benefit is known and not positive: it is not dispatched
        /// (keys `benefit_milli`, `expected_duration_ms`).
        PolicyBenefitNonpositive => "policy_benefit_nonpositive": info / none,
        /// Info. A judged candidate's net benefit is unknown: it declares no effect, an entry or
        /// a pool valuation it touches is pending or missing, or a reading the cost of a pool it
        /// consumes needs is unknown or expired. It is not dispatched (keys `benefit_gap`;
        /// optional `pool_id`, `fact_key`, `unknown_reason`).
        BenefitUnknown => "benefit_unknown": info / none,
        // ---- SS-2b: end ----
        // ---- SS-2d (the zero band, `contracts/scheduling/README.md`, "Net benefit within a
        // tier", "Within tolerance"): begin ----
        /// Info. A judged candidate's exact net benefit `S` is within its rounding error,
        /// `|S| ≤ ε`: its sign is not trusted. Released into the last place of its tier, or
        /// deferred (keys `benefit_milli` ⌊S⌋, `tolerance_milli` ⌈ε⌉, `zero_tier`).
        BenefitWithinTolerance => "benefit_within_tolerance": info / none,
        /// Error (catalog compile diagnostic). The tasks marked `benefit_realization` form a
        /// cycle through the pools they consume and produce.
        RealizationCycle => "realization_cycle": error / none,
        // ---- SS-2d: end ----
        // ---- SS-2h (pool lines and the capped spending order, `contracts/scheduling/README.md`,
        // "Pool lines", "Capped spending order"): begin ----
        /// Info. A dispatch the capped spending order chose: the head of its pool's frozen order
        /// on the instance (keys `pool_id`, `pool_capacity`, `stop_line`, `hard_line`,
        /// `capped_episode`, `capped_round`, `capped_rank`, `pool_reading`; SCHED-C1c: optional
        /// `trigger_line`, when the pool writes one; SCHED-C1e: `lines_source`).
        CappedSpend => "capped_spend": info / none,
        /// Info. A judged candidate a pool's lines hold back this round (keys `pool_line_hold`,
        /// `pool_id`; optional `pool_reading`, `pool_capacity`, `stop_line`, `hard_line`,
        /// `capped_episode`, `capped_round`, `amount_after`, `task_id`, `gate_code`, `fact_key`,
        /// `unknown_reason`; SCHED-C1c: `trigger_line` on `lines_invalid` of a pool that writes
        /// one; SCHED-C1e: `lines_source` on every hold that carries the lines).
        PoolLineHeld => "pool_line_held": info / none,
        /// Error (catalog compile diagnostic). A pool's `stop_line` and `hard_line` break their
        /// rules: one without the other, the stop line not above the hard line, or a line above
        /// the pool's capacity.
        PoolLinesInvalid => "pool_lines_invalid": error / none,
        /// Warning (catalog compile diagnostic; SS-2h fix 1). A pool writes `stop_line` and
        /// `hard_line` but no declared valuation: only a valued pool's lines take part, so these
        /// are carried and change nothing. The catalog compiles.
        PoolLinesUnvalued => "pool_lines_unvalued": warning / none,
        // ---- SS-2h: end ----
        // ---- SCHED-C1a (a rule's fixed value, `contracts/scheduling/README.md`, "Fixed values
        // written in the pack"): begin ----
        /// Info. A judged candidate's net benefit was computed from its task's fixed value `V`,
        /// the value of one run without the cost of the pools it consumes; carried before the
        /// decision's other reasons, whatever the gate then decides (keys `benefit_milli`,
        /// `fixed_value_milli`, `expected_duration_ms`).
        BenefitFixedValue => "benefit_fixed_value": info / none,
        /// Error (catalog compile diagnostic). A task's `benefit_fixed_value_milli` beside
        /// `benefit_realization: true`: the task would have two values. #503 FIXV (register
        /// §1.550): no longer beside a `produces` entry on a pool whose valuation is declared or
        /// pending, which stands beside the fixed value.
        FixedValueConflict => "fixed_value_conflict": error / none,
        // ---- SCHED-C1a: end ----
        // ---- SCHED-C1c (a pool its lines cannot spend, `contracts/scheduling/README.md`, "Pool
        // lines"): begin ----
        /// Warning. A valued pool's lines cannot spend it on the instance: every judged consumer
        /// of the pool there consumes more in one run than the pool's capacity less its hard
        /// line, so no run can start from the capacity without leaving the pool below its hard
        /// line. At or above the pool's trigger line no capped episode begins (one under way
        /// waits) and its judged candidates are deferred (keys `pool_id`, `pool_capacity`,
        /// `stop_line`, `hard_line`, `least_consumption` the least consumption among them;
        /// SCHED-C1e: `lines_source`). Also a
        /// catalog compile diagnostic, a warning at the pool's `hard_line`, where the compiler can
        /// tell; the catalog compiles.
        PoolLinesUnspendable => "pool_lines_unspendable": warning / none,
        // ---- SCHED-C1c: end ----
        // ---- SCHED-C1f1 (a run's consumption read from a fact, `contracts/scheduling/README.md`,
        // "A run's consumption read from a fact"): begin ----
        /// Warning. A task's consumption of a pool is read from a fact, and the instance holds a
        /// record of it that is present and current but not usable (a confidence of 0, or a value
        /// of another kind or an integer out of range): the decision reads the fallback. It is the
        /// decision's first reason, once per pool, on every decision of the task on the instance in
        /// the evaluation, and never settles it (keys `task_id`, `pool_id`, `fact_key`,
        /// `unknown_reason`, `consumption` the whole units the decision reads with the fallback).
        ConsumptionFactUnusable => "consumption_fact_unusable": warning / none,
        // ---- SCHED-C1f1: end ----
        // ---- Workflow #437 MAPP-1 (`contracts/device-group.md`, "One pick per device per
        // round"): begin ----
        /// Info. A candidate of a member of a device group waits because another member of its
        /// device has the device (keys `instance_id` the candidate's alias, `alias` the member
        /// that has the device, `device_group_wait`; `task_id` that member's task with `selected`
        /// and `held`, `holder_kind` with `held`). It takes the place of the code a lone
        /// instance's candidate would give and has no wake of its own.
        DeviceGroupWaiting => "device_group_waiting": info / none,
        // ---- Workflow #437 MAPP-1: end ----
        // ---- Workflow #455 G-R2s (`contracts/resource-targets.md`, "A task that can do
        // something irreversible"): begin ----
        // (`resource_target_package_irreversible` is retired in 0.12.77, Workflow #455 G-R2x,
        // register §1.499: a task's irreversible mark no longer leaves a record out.)
        /// Info. Round 2: the Runtime's scheduler workbench cannot compose the root of the
        /// candidate's game (its metadata cannot be read, it is damaged, or the composition is
        /// refused as a whole) and the instance holds a resource target record: the record's
        /// targets are left out for this candidate, which is weighed exactly as on an instance
        /// without a record, until a composition of its game succeeds (no keys).
        ResourceTargetRootUncomposed => "resource_target_root_uncomposed": info / none,
        // ---- Workflow #455 G-R2s: end ----
        // ---- #486 ASLEEP-1 (register §1.497; `contracts/scheduling/README.md`, "An asleep
        // instance"): begin ----
        /// Info. The candidate the round would select on an asleep instance (its emulator stands
        /// stopped by its idle action, and nothing but that stop withdrew its availability): the
        /// task the instance is woken for. It is not selected and has no dispatch; its wake is the
        /// evaluation's time (key `instance_id` the candidate's alias).
        InstanceAsleepWakeDue => "instance_asleep_wake_due": info / none,
        // ---- #486 ASLEEP-1: end ----
        // ---- #503 WAKE (register §1.549; `contracts/scheduling/README.md`, "An asleep instance",
        // "Below a pool's trigger line"): begin ----
        /// Info. A judged consumer that would pass on an asleep instance while a regenerating pool
        /// it consumes reads below its trigger line, with no capped episode under way: it is no
        /// reason to wake the instance before `next_eligible_unix_ms` (the earlier of the time the
        /// pool's projection reaches the line and the end of the task's chance less its expected
        /// duration). It is not selected and has no dispatch; it is judged again then, or as soon
        /// as the instance is awake for anything else (keys `instance_id`, `pool_id` the pool whose
        /// line comes first, `pool_reading`, `trigger_line`, `next_eligible_unix_ms`,
        /// `lines_source`).
        InstanceAsleepBelowTriggerLine => "instance_asleep_below_trigger_line": info / none,
        // ---- #503 WAKE: end ----
        // ---- #455 RR3e (register §1.560; `contracts/scheduling/README.md`, "The list's reader"):
        // begin ----
        /// Info. The task whose scheduled run published the list `fact_key` is treated as
        /// triggered once on the instance: runs left the pool `pool_id`, read from rows of that
        /// list, unread, and a candidate there waits on it. It passes no gate (not promoted, not
        /// past its cooldown); its own limits, window and budget and the Runtime's gates decide
        /// when it runs (keys `fact_key`, `pool_id`). Fix round 1: where its own trigger is true
        /// already, or its cooldown holds it, its decision only carries this reason.
        ListReadingOwed => "list_reading_owed": info / none,
        // ---- #455 RR3e: end ----
        // ---- Workflow #455 RR3 (register §1.538; `contracts/resource-targets.md`, "Needs
        // computed from the records"): begin ----
        /// Info. A pool has a need computed from the instance's stored records, and its stacked
        /// goal covers the candidate (key `pool_id` the pool as the root's files write it): what
        /// the characters need, the stock its stored goal asks, the holding, how much of it goes
        /// to the characters, the gap and the tables' sha256 are in its text.
        GoalRecordsNeed => "goal_records_need": info / none,
        /// Warning. A stored record the root in force does not declare, which adds nothing (key
        /// `goal_problem` the word a goal edit of it would be refused with now: `name_unknown` for
        /// an entry that applies no table, `not_an_option` for a key, `out_of_range` or
        /// `wrong_type` for its target, `record_unreadable` for a stored record the reader does
        /// not read), or, fix round 1, a record whose table and key an earlier stored record
        /// names already under another entry (`key_repeated`: a key is walked once).
        GoalRecordsNotApplied => "goal_records_not_applied": warning / none,
        /// Info. The table's `held_by` list, read whole, holds no row of a record's key: the
        /// character is not held, and the record adds nothing (no keys).
        GoalRecordsNotHeld => "goal_records_not_held": info / none,
        /// Info. A list a record's column reads, or the table's `held_by` list, gives no reading
        /// (keys `fact_key` the list, `unknown_reason`: `fact_missing`, `fact_expired`,
        /// `fact_low_confidence` or `type_mismatch`): that column, or the whole record, adds
        /// nothing until it is read.
        GoalRecordsProgressUnknown => "goal_records_progress_unknown": info / none,
        /// Info (fix round 1: its own cause). A list a record's column reads, other than the
        /// table's `held_by` list, is known and holds no row of the key: its reading has not
        /// covered the character (key `fact_key`); that column adds nothing until a reading holds
        /// the row.
        GoalRecordsRowMissing => "goal_records_row_missing": info / none,
        /// Info. A list a record's column reads holds the key's row without the column's reading
        /// column: the package that reads the list does not write it, which no later reading of
        /// the same package mends (key `fact_key`); that column adds nothing.
        GoalRecordsReadingMissing => "goal_records_reading_missing": info / none,
        /// Info. A record's column reads a position its ladder does not hold (a reading that is
        /// neither a whole number nor, since 0.12.96, a truth value, which reads as 0 or 1; or a
        /// tuple equal to no position); that column adds nothing (no keys).
        GoalRecordsPositionUnknown => "goal_records_position_unknown": info / none,
        /// Info. The holding of an item with a recipe is not known (key `pool_id` its pool;
        /// `unknown_reason` the observation's, absent when the pool names no pool of the
        /// instance): nothing below it is taken apart.
        GoalRecordsHoldingUnknown => "goal_records_holding_unknown": info / none,
        /// Info. An item without a recipe and without a pool that the characters need: shown,
        /// weighing nothing (no keys).
        GoalRecordsItemUnweighed => "goal_records_item_unweighed": info / none,
        /// Info. A step the walk takes is asked a condition that is no column's, which asks for
        /// nothing countable (no keys).
        GoalRecordsCondition => "goal_records_condition": info / none,
        /// Warning. The instance's stored target record is a v1 policy, which weighs its named
        /// tasks alone: the needs its stored records compute are not stacked on it (no keys).
        GoalRecordsNotStacked => "goal_records_not_stacked": warning / none,
        // ---- Workflow #455 RR3: end ----
        // ---- #455 SL3 (register §1.559; `contracts/scheduling/README.md`, "A pool whose spending
        // a line governs"): begin ----
        /// Info. A judged candidate's run would leave a pool whose spending a line governs below
        /// the line in effect on its instance: its net benefit was charged the pressing for the
        /// units it takes from below the line, at a price that rises with the shortfall; carried
        /// before the decision's other reasons, whatever the gate then decides (keys `pool_id`,
        /// `line_at_least`, `pool_reading`, `consumption`, `line_shortfall`, `pressing_milli`).
        SpendLinePressed => "spend_line_pressed": info / none,
        // ---- #455 SL3: end ----
        // ---- #503 PLACE-R fix round 1 (register §1.569; `contracts/remedies.md` sections 3.3
        // and 7.1): begin ----
        /// Warning. A provider's dispatch by its own rule is withheld at position 8a: a value
        /// stored for one of its parameters (the target record's or a configuration row) names
        /// no option its package declares for it, so its run would read the declared default
        /// instead. No wake of its own; it ends at the first evaluation where the value resolves
        /// (keys `task_id`, `remedy_source`, `capability`, `parameter_name`).
        PolicyRemedyParameterInvalid => "policy_remedy_parameter_invalid": warning / none,
        // ---- #503 PLACE-R fix round 1: end ----
    }
}

// ---- Workflow #437 MAPP-1: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a member of a device group waits for the device (the vocabulary `device_group_wait`),
    /// a value of `device_group_waiting`.
    pub enum DeviceGroupWait: "device_group_wait" {
        /// The other member's candidate won the device this round.
        Selected => "selected",
        /// A claim or a run of the other member holds the device, or waits for it first.
        Held => "held",
        /// A person holds the device through the other member.
        PlayerHold => "player_hold",
        /// The other member is fenced.
        Fenced => "fenced",
        /// Workflow #437 G1 (since 0.12.67): the other member is fenced with its close not
        /// confirmed, and the device is held for it until its fence is lifted.
        CloseUnconfirmed => "close_unconfirmed",
        /// #479 PERSON (since 0.12.116): the other member waits for a person (its
        /// `health.application.person_required` names a page), and the device is left as it is
        /// until a person lets that member go.
        PersonRequired => "person_required",
    }
}
// ---- Workflow #437 MAPP-1: end ----

// ---- SS-2h: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a pool's lines hold a judged candidate back (the vocabulary `pool_line_hold`), a value
    /// of `pool_line_held`.
    pub enum PoolLineHold: "pool_line_hold" {
        /// Below the cap: its run would leave the pool below its hard line.
        WouldCrossHardLine => "would_cross_hard_line",
        /// Capped: it could not be dispatched when its round's order was frozen, or cannot now
        /// (`gate_code` its own reason), or a later gate of its own refused it in the round, which
        /// passed it (`gate_code` that gate's code).
        CappedNotDispatchable => "capped_not_dispatchable",
        /// Capped, from an episode's second round on: its runs are limited, so only the first
        /// round takes it.
        CappedLimitedSpent => "capped_limited_spent",
        /// Capped: its run, in the round's order, would leave the pool below its hard line.
        CappedWouldCrossHardLine => "capped_would_cross_hard_line",
        /// Capped: the round lists no task, so the episode ends.
        CappedRoundEmpty => "capped_round_empty",
        /// Capped: another consumer of the pool is the head of the order (`task_id`).
        CappedNotHead => "capped_not_head",
        /// The pool's capacity, its reading or a line's fact gives no value, so its lines cannot
        /// be kept and no capped state is entered.
        CappedCapUnknown => "capped_cap_unknown",
        /// The lines read at the evaluation break their rules: the stop line not above the hard
        /// line, or a line above the capacity or below 0.
        LinesInvalid => "lines_invalid",
        /// Workflow #522 BOOK-B4a-2: no line of a pool it consumes. A goal on a pool it produces
        /// (`pool_id`) bounds the turns its dispatch would be told, and the row of that pool's key
        /// in the instance's resource book stopped, so what the goal lacks is not known until the
        /// key is read.
        GoalPoolBookStopped => "goal_pool_book_stopped",
    }
}
// ---- SS-2h: end ----

// ---- #428 SCHED-C1e (`contracts/scheduling/README.md`, "Lines for one instance"): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Where the lines of a pool in effect on an instance come from (the vocabulary
    /// `lines_source`), a value of `pool_line_held`, `capped_spend` and `pool_lines_unspendable`.
    pub enum LinesSource: "lines_source" {
        /// The instance's own `instance.<instance id>.scheduling.pool_lines` names the pool: its
        /// set replaces the catalog's lines whole.
        Instance => "instance",
        /// The catalog's `stop_line` and `hard_line` (and `trigger_line`) of the pool.
        Catalog => "catalog",
        /// Neither: the stop line is the capacity, the hard line 0 and the trigger line the
        /// capacity.
        Defaults => "default",
    }
}
// ---- #428 SCHED-C1e: end ----

// ---- #428 SCHED-C1f1 (`contracts/scheduling/README.md`, "A run's consumption read from a fact"):
// begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Where the amount of a task's consumption of a pool read from a fact comes from in an
    /// evaluation (the vocabulary `consumption_source`), a value of `pool_line_held`,
    /// `capped_spend`, `resource_reserve_insufficient` and `pool_lines_unspendable`.
    pub enum ConsumptionSource: "consumption_source" {
        /// The value of the fact's usable record of the instance.
        Fact => "fact",
        /// The fallback the entry writes: the instance holds no usable record of the fact.
        Fallback => "fallback",
    }
}
// ---- #428 SCHED-C1f1: end ----

// ---- Workflow #522 BOOK-B4a-2 (`contracts/scheduling/README.md`, "Pool lines"): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Where the pool amount a reason names comes from when it is not the reading of the pool's
    /// record (the vocabulary `pool_amount_source`), a value of `pool_line_held`, `capped_spend`,
    /// `spend_line_pressed`, `resource_reserve_insufficient` and
    /// `instance_asleep_below_trigger_line`, and of a basis reading of `policy_no_progress`; absent
    /// for the record's reading.
    pub enum PoolAmountSource: "pool_amount_source" {
        /// The row in force of the pool's key in the instance's resource book.
        Book => "book",
        /// Workflow #522 BOOK-B4b-3: the lower of the record's reading and the row's amount, both
        /// without a gain the row booked and no reading showed: that gain is all the held candidate
        /// lacks, and the key's reading is asked for.
        BookGainUnread => "book_gain_unread",
    }
}
// ---- Workflow #522 BOOK-B4a-2: end ----

// ---- SS-2b: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a judged candidate's net benefit is unknown (the vocabulary `benefit_gap`), a value of
    /// `benefit_unknown`.
    pub enum BenefitGap: "benefit_gap" {
        /// The task declares no `produces` and no `consumes` entry.
        NoEffects => "no_effects",
        /// An entry's `amount` is the pending marker.
        EntryPending => "entry_pending",
        /// A pool the task touches has the pending marker for its valuation.
        ValuationPending => "valuation_pending",
        /// A pool the task touches has no valuation for the instance.
        ValuationMissing => "valuation_missing",
        /// A regenerating pool the task consumes has a reading that is unknown or expired; #455
        /// SL3 (register §1.559): or a pool whose spending a line in effect governs.
        ReadingUnknown => "reading_unknown",
    }
}
// ---- SS-2b: end ----

// ---- SS-2d: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// What became of a judged candidate within its rounding error (the vocabulary `zero_tier`),
    /// a value of `benefit_within_tolerance`.
    pub enum ZeroTier: "zero_tier" {
        /// Marked `benefit_realization`, its `B` known, a pool it produces weighed above 0 on its
        /// instance and its latest run there not failed: it takes part in the allocation, last in
        /// its tier.
        Released => "released",
        /// Its task is not marked `benefit_realization`: deferred.
        Unmarked => "unmarked",
        /// No pool it produces is weighed above 0 on its instance: deferred.
        NoDownstreamValue => "no_downstream_value",
        /// Its latest run on the instance failed: deferred; the failure keeps its own path.
        LatestFailed => "latest_failed",
    }
}
// ---- SS-2d: end ----

// ---- Workflow #386 SR-0 (scheduling rules): registered ahead of their slices; begin ----
actingcommand_contract::outcome_codes! {
    /// Codes the scheduling rules (Workflow #386) register in the documentation slice SR-0,
    /// ahead of the slices that emit them (named on each entry). Contracts:
    /// `contracts/scheduling/README.md`, `contracts/instance-fact-store.md`. Workflow #429 R-8:
    /// public, since the Runtime host emits the pack schedule's two codes, as it judges the pack
    /// schedule where it judges the blackouts.
    pub enum SchedulingRulePolicyCode {
        /// Info. A candidate is deferred because a `session.feature.*` record of its instance
        /// says a feature the task needs is locked (keys `fact_key`, and
        /// `next_eligible_unix_ms` when the record expires; SR-5a).
        FeatureLocked => "feature_locked": info / none,
        /// Error. A decision that is not selected ended without a reason: a programming error.
        /// The candidate is still deferred and the round goes on (keys `task_id`,
        /// `instance_id`; SR-6a).
        DecisionReasonMissing => "decision_reason_missing": error / none,
        /// Info. A candidate's task package is not schedulable at this time by the instance's
        /// pack schedule (keys `package_id`, and `next_eligible_unix_ms` when the covering row
        /// ends; SR-11).
        PackScheduleClosed => "pack_schedule_closed": info / none,
        /// Info. A pack schedule row names a package no task of the active catalog uses;
        /// reported once per cycle, not an error (keys `package_id`; SR-11).
        PackScheduleUnknownPackage => "pack_schedule_unknown_package": info / none,
    }
}
// ---- Workflow #386 SR-0 (scheduling rules): end ----

// ---- Workflow #384 D2-S4: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Which limit holds an instance's recognition maintenance package back (the vocabulary
    /// `refresh_limit`, D2 model §3.7 row 4, §7.3).
    pub enum RefreshLimit: "refresh_limit" {
        /// The package's dispatches today reached `scheduling.fact_refresh.daily_limit`.
        DailyLimit => "daily_limit",
        /// Its failed runs in a row reached `scheduling.fact_refresh.max_consecutive_failures`
        /// today.
        FailurePause => "failure_pause",
        /// The instance's schedulable-pack state does not include the package now.
        SchedulableState => "schedulable_state",
        /// The instance's activity window is closed or its activity budget spent.
        ActivityWindow => "activity_window",
        /// The instance cannot place the package.
        Placement => "placement",
    }
}
// ---- Workflow #384 D2-S4: end ----

// ---- Workflow #405 W1: begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Why a `fact_time_reached` predicate's fact gives no time (the vocabulary
    /// `fact_time_problem`).
    pub enum FactTimeProblem: "fact_time_problem" {
        /// No fact with this key exists in the predicate's scope.
        Missing => "missing",
        /// The fact's confidence is 0.
        LowConfidence => "low_confidence",
        /// The fact was observed longer ago than the predicate's `max_age_ms`.
        Stale => "stale",
        /// The fact is past its own expiry.
        Expired => "expired",
        /// The fact's value is not a `timestamp_ms` value.
        NotATime => "not_a_time",
    }
}
// ---- Workflow #405 W1: end ----

// ---- ISO-PE (#419; a rejected evaluation input names itself): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// Which input of a policy evaluation a check refused (the vocabulary `policy_input`), a
    /// value of `policy_evaluation_input_invalid`.
    pub enum PolicyInput: "policy_input" {
        /// An observed fact.
        Fact => "fact",
        /// A settled run's observed outcome.
        Outcome => "outcome",
        /// A (task, instance) pair's runtime state.
        TaskState => "task_state",
        /// The activity window a pair's settled run completed.
        CompletedWindow => "completed_window",
        /// A resource pool reading.
        Pool => "pool",
        /// A manual priority offset.
        PriorityOffset => "priority_offset",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// Why a check refused a policy evaluation input (the vocabulary `policy_input_problem`), a
    /// value of `policy_evaluation_input_invalid`.
    pub enum PolicyInputProblem: "policy_input_problem" {
        /// The input was observed later than the evaluation's time.
        ObservedAfterEvaluation => "observed_after_evaluation",
        /// The input names a task, an instance or a pool the evaluation does not know.
        UnknownReference => "unknown_reference",
        /// Two inputs share one identity.
        Duplicate => "duplicate",
        /// The input's metadata or value breaks a rule.
        ValueInvalid => "value_invalid",
    }
}
// ---- ISO-PE: end ----

// ---- Workflow #411 A26 (why a listed candidate did not run, persisted): begin ----
actingcommand_contract::outcome_vocabulary! {
    /// The state of a scheduling decision (the vocabulary `decision_state`): the state a
    /// dispatch decision record gives each candidate it lists (`decision_candidate_not_selected`).
    pub(crate) enum DecisionStateToken: "decision_state" {
        /// Nothing deferred or blocked the candidate this round.
        Eligible => "eligible",
        /// Something holds the candidate back for now; a later round may run it.
        Deferred => "deferred",
        /// The candidate cannot run until its inputs change.
        Blocked => "blocked",
        /// The candidate was dispatched this round.
        Selected => "selected",
    }
}

actingcommand_contract::outcome_vocabulary! {
    /// The eligibility of a scheduling decision (the vocabulary `eligibility`): what its trigger
    /// and feedback stop decided, as a dispatch decision record gives it for each candidate it
    /// lists (`decision_candidate_not_selected`).
    pub(crate) enum EligibilityToken: "eligibility" {
        /// The trigger passed and the feedback stop did not fire.
        True => "true",
        /// Not eligible: the trigger is false, the feedback stop fired, or the scope matches no
        /// instance.
        False => "false",
        /// Not decided: a predicate is unknown, or the candidate was settled before its
        /// trigger was read.
        Unknown => "unknown",
    }
}
// ---- Workflow #411 A26: end ----
