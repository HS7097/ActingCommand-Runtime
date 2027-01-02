// SPDX-License-Identifier: AGPL-3.0-only

use super::*;
use crate::codes::{HostCode, HostLocation, PacingCode, ProbeKind};
use crate::events::is_sanitization_failure;
use crate::performance::{
    PacingBackendRole, PacingSample, PacingSampleSource, PipelineActivity, rejected_event_outcome,
};
use crate::planning::collect_maintenance_evidence;
use actingcommand_contract::codes::ContractLocation;
use actingcommand_policy::assess_predictive_maintenance;

pub(super) enum CapacityUse {
    Business,
    Drain,
}

/// One observation event's append: recorded, or its draft rejected by contract sanitization.
enum ObservationAppend {
    Recorded,
    Rejected(RuntimeHostError),
}

impl HostShared {
    pub(super) fn assess_and_publish_predictive_maintenance(
        &self,
        query: &MaintenanceLedgerQuery,
    ) -> RuntimeHostResult<MaintenanceAssessment> {
        let result: RuntimeHostResult<MaintenanceAssessment> = (|| {
            let evidence = collect_maintenance_evidence(&self.ledger, query)?;
            let assessment = assess_predictive_maintenance(&evidence, query.trend_policy())
                .map_err(|error| {
                    RuntimeHostError::request(
                        error.code(),
                        ContractLocation::AssessPredictiveMaintenance,
                        RuntimeErrorCode::InvalidRequest,
                    )
                })?;
            if assessment.recheck_suggested() {
                let observed_at_unix_ms = evidence
                    .durations
                    .iter()
                    .map(|sample| sample.observed_at_unix_ms)
                    .chain(
                        evidence
                            .confidences
                            .iter()
                            .map(|sample| sample.observed_at_unix_ms),
                    )
                    .max()
                    .ok_or_else(|| {
                        RuntimeHostError::fatal(
                            HostCode::MaintenanceEvidenceTimestampMissing,
                            ContractLocation::AssessPredictiveMaintenance,
                            RuntimeErrorCode::RuntimeHalted,
                        )
                    })?;
                self.record_policy_planning_signal(PolicyPlanningSignalEventData {
                    signal_id: format!("signal:{}", assessment.assessment_id),
                    instance_id: query.instance_id().to_owned(),
                    task_id: Some(query.task_id().to_owned()),
                    kind: actingcommand_contract::PolicyPlanningSignalKind::DriftPredicted,
                    outcome: actingcommand_contract::outcome::Outcome::new(
                        HostCode::MaintenanceRecheckSuggested,
                    ),
                    observed_at_unix_ms,
                    detection_budget: None,
                })?;
            }
            Ok(assessment)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// One performance tick. `read_clock` is read under the monitor's lock, and the tick has one
    /// time, settled there (`PerformanceMonitor::tick_time`; the coordinator's ruling): a record
    /// another thread handed over while this tick waited is never later than it. Workflow #513: the
    /// tick takes the sampling period in effect, for the sleep that follows it: its capacity sample
    /// stays fresh by that period, and the controller's window by it from the next tick on.
    fn sample_performance(
        &self,
        read_clock: impl FnOnce() -> RuntimeHostResult<u64>,
    ) -> RuntimeHostResult<bool> {
        // Drain-only confirmation of deferred appends on the tick that hosts the summary
        // producer; a failed reply ends the monitor through its existing fatal path.
        self.confirm_deferred_appends(Duration::ZERO, HostLocation::ConfirmDeferredAppends)?;
        // Workflow #385 P-m: the section in effect and the registered instances, each read and
        // released before the monitor's lock.
        let measurement = self.performance_measurement()?;
        let instances = self.pacing_instances()?;
        let sample_interval = self.performance_sample_interval()?;
        let (observed_at_unix_ms, tick, control_observation, pipeline, slow_records) = {
            let mut performance = lock(&self.performance, HostLocation::SamplePerformance)?;
            if let Some(sample_interval) = sample_interval {
                performance.take_capacity_interval(sample_interval);
            }
            let observed_at_unix_ms = performance.tick_time(read_clock()?);
            let mut tick = if performance.counters_enabled() {
                // The shadow evaluates first, so this tick's summary carries its views; it acts
                // on nothing (coordinator ruling 7 of wave 13).
                let mut events =
                    performance.evaluate_pacing(observed_at_unix_ms, &measurement, &instances)?;
                let mut tick = performance.tick(observed_at_unix_ms)?;
                events.append(&mut tick.events);
                tick.events = events;
                tick
            } else {
                PerformanceTick {
                    events: Vec::new(),
                    stop_sampling: true,
                }
            };
            // The one summary producer runs after this tick's system sample is ingested.
            performance.sample_and_record_capacity(&self.ledger, &self.events)?;
            tick.stop_sampling &= !performance.capacity_enabled();
            performance.attach_ledger_sample(&mut tick, &self.ledger)?;
            let (observation, pipeline) = if performance.counters_enabled() {
                (
                    performance.control_observation(observed_at_unix_ms)?,
                    Some(performance.pipeline_activity(observed_at_unix_ms)?),
                )
            } else {
                (None, None)
            };
            if let Some(sample_interval) = sample_interval {
                performance.take_sample_interval(sample_interval);
            }
            // Since 0.12.179: what this tick's evaluation judged of slow signals.
            let slow_records = performance.take_slow_records();
            (
                observed_at_unix_ms,
                tick,
                observation,
                pipeline,
                slow_records,
            )
        };
        let PerformanceTick {
            events,
            stop_sampling,
        } = tick;
        self.record_performance_events(&events)?;
        self.record_capacity_gate()?;
        self.record_slow_signals(slow_records)?;
        // Workflow #531: once a minute, what the captures of no run measured.
        self.record_capture_timing_window(observed_at_unix_ms)?;
        self.reconcile_tick_control(observed_at_unix_ms, control_observation, pipeline)?;
        Ok(stop_sampling)
    }

    /// Workflow #513: how long the performance loop sleeps after a tick: the period that tick took,
    /// `slept` (the loop's last) for a monitor that holds none. A poisoned lock stops the Runtime,
    /// as in a tick.
    fn next_sample_interval(&self, slept: Duration) -> RuntimeHostResult<Duration> {
        match lock(&self.performance, HostLocation::SamplePerformance) {
            Ok(performance) => Ok(performance.sample_interval().unwrap_or(slept)),
            Err(error) => {
                self.fatal.mark(error.clone())?;
                Err(error)
            }
        }
    }

    /// Since 0.12.179 (`contracts/performance-control.md`, "Slow judgment"): each record of the
    /// shadow measurement's slow judgment as a `runtime.failed` record at its code's category under
    /// its instance's links (fresh system links, as the start gate's records); an instance removed
    /// meanwhile keeps the system links alone, its alias in the outcome's `instance_id`. A record
    /// the contract rejects degrades the monitor as a rejected observation event does; every other
    /// failure stays fatal. Nothing else reads or acts on them here.
    fn record_slow_signals(
        &self,
        records: Vec<crate::performance::SlowRecord>,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::SamplePerformance;
        for record in records {
            let instance_id = lock(&self.registered_instances, at)?
                .values()
                .find(|instance| instance.instance_alias == record.instance_alias)
                .map(RegisteredInstance::instance_id);
            let mut links = self.events.system_links()?;
            if let Some(instance_id) = instance_id {
                links = links
                    .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
            }
            let severity = if record.outcome.category()
                == actingcommand_contract::outcome::Category::Warning
            {
                EventSeverity::Warning
            } else {
                EventSeverity::Info
            };
            let (result, observation) = self.append_event_observed(
                severity,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    record.outcome,
                    DiagnosticDetailDraft::new(
                        "performance_monitor",
                        at,
                        "runtime_host",
                        at.as_str(),
                    ),
                    AuditInput::new(),
                ),
            );
            if let Err(failure) = result {
                let error = *failure.error;
                if observation.draft.result == Some(TaskTimingResult::Err)
                    && is_sanitization_failure(&error)
                {
                    self.degrade_performance_monitor(EventType::RuntimeFailed, error)?;
                    continue;
                }
                return Err(error);
            }
        }
        Ok(())
    }

    /// The controller's step of one performance tick, from what the monitor read at it: its
    /// observation (a fresh system sample or a fresh score), else what its pipeline samples say.
    pub(super) fn reconcile_tick_control(
        &self,
        observed_at_unix_ms: u64,
        observation: Option<crate::PerformanceControlObservation>,
        pipeline: Option<PipelineActivity>,
    ) -> RuntimeHostResult<()> {
        match (observation, pipeline) {
            (Some(observation), _) => self.reconcile_performance_control(observation),
            (None, Some(pipeline)) => {
                self.reconcile_performance_tick(observed_at_unix_ms, pipeline)
            }
            // No enabled monitor: the controller has no evidence source.
            (None, None) => Ok(()),
        }
    }

    /// Called after replay resolution and immediately before authorizing new business. #411
    /// A34: a stale fact is re-sampled once through the monitor's own commit first.
    pub(super) fn admit_capacity(
        &self,
    ) -> RuntimeHostResult<actingcommand_contract::CapacityDecision> {
        lock(&self.performance, HostLocation::AdmitCapacity)?
            .admit_capacity(&self.ledger, &self.events)
    }

    /// Since 0.12.198: whether the last capacity sample closes the gate [`Self::admit_capacity`]
    /// keeps, which a policy evaluation reads as it starts and defers its candidates by. Read under
    /// the performance lock alone, as [`Self::effective_pacing_stage`] is; nothing is sampled or
    /// recorded.
    pub(super) fn capacity_gate_closed(&self) -> RuntimeHostResult<bool> {
        lock(&self.performance, HostLocation::AdmitCapacity)?.capacity_gate_closed()
    }

    /// Since 0.12.198 (`contracts/capacity-admission.md`, "While the gate is closed"): records each
    /// closing and opening of the disk capacity gate the samples found since the last call, in order:
    /// first to the daemon's log, then as one `runtime.failed` with system links whose outcome is
    /// `capacity_gate_closed` (error) or `capacity_gate_opened` (info), which gives the record its
    /// severity. Nothing while the gate stays as it is. Called without the performance lock: at the
    /// start's last sample, with changed thresholds before their request is answered, and at every
    /// performance tick, so a change an admission's own sample found is recorded within a period.
    pub(super) fn record_capacity_gate(&self) -> RuntimeHostResult<()> {
        let at = HostLocation::SamplePerformance;
        let changes = lock(&self.performance, at)?.take_capacity_gate_changes();
        for outcome in changes {
            self.fatal.report_warning(&outcome);
            self.append_event_raw(
                EventSeverity::from_category(outcome.category()),
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                self.events.system_links()?,
                RuntimePayloadDraft::failed(
                    DiagnosticCode::RuntimeDiagnostic,
                    EffectDisposition::NotPerformed,
                    outcome,
                    DiagnosticDetailDraft::new(
                        "performance_monitor",
                        at,
                        "runtime_host",
                        at.as_str(),
                    ),
                    AuditInput::new(),
                ),
            )?;
        }
        Ok(())
    }

    /// #411 A34: the Artifact admission's re-sample of a stale fact. It holds the host weakly
    /// and takes the performance lock as the monitor's tick does: an Artifact write never runs
    /// under that lock (it is only taken around monitor calls, none of which writes an
    /// Artifact), so the write's own locks come first and the monitor's order follows.
    pub(super) fn capacity_resampler(
        shared: &Arc<HostShared>,
    ) -> crate::performance::CapacityResampler {
        let owner = Arc::downgrade(shared);
        Arc::new(move || {
            let shared = owner.upgrade().ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::RuntimeHostClosed,
                    HostLocation::AdmitCapacity,
                    RuntimeErrorCode::RuntimeUnavailable,
                )
            })?;
            lock(&shared.performance, HostLocation::AdmitCapacity)?
                .resample_capacity(&shared.ledger, &shared.events)
        })
    }

    pub(super) fn require_business_capacity(
        &self,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        if let Err(error) = self.admit_capacity() {
            if error.is_fatal() {
                return Err(RequestFailure::poison_without_terminal(error));
            }
            let event = self
                .append_event_raw(
                    EventSeverity::Warning,
                    EventSource::Scheduler,
                    OriginModule::Scheduler,
                    EventActor::Scheduler,
                    links.clone(),
                    SchedulerPayloadDraft::denied(
                        EventAction::ScheduleAdmit,
                        DiagnosticCode::RuntimeDiagnostic,
                        AuditInput::new(),
                    ),
                )
                .map_err(RequestFailure::poison_without_terminal)?;
            self.record_required_failure(&error, &event, links)
                .map_err(RequestFailure::poison_without_terminal)?;
            return Err(RequestFailure::request(
                error,
                RuntimeReceiptState::Denied,
                Some(terminal(&event)),
            ));
        }
        Ok(())
    }

    /// Select a successor only on fresh capacity; refusing it does not refuse the old owner's drain.
    pub(super) fn capacity_allows_transfer(&self, token: &LeaseToken) -> RuntimeHostResult<bool> {
        let Err(error) = self.admit_capacity() else {
            return Ok(true);
        };
        if error.is_fatal() {
            return Err(error);
        }
        self.append_lifecycle_failure(
            RuntimeLifecycleFailureStage::OperationCleanup,
            RuntimeLifecycleFailure::Host(&error),
            self.events
                .synthetic_links(token, self.events.action_id()?)?,
            None,
        )?;
        Ok(false)
    }

    pub(super) fn reconcile_performance_control(
        &self,
        observation: crate::PerformanceControlObservation,
    ) -> RuntimeHostResult<()> {
        let workloads = lock(self.policy()?, HostLocation::ReadPerformanceWorkloads)?
            .active_performance_workloads()?;
        let control_events = lock(
            &self.performance_control,
            HostLocation::ReconcilePerformanceControl,
        )?
        .observe(observation, &workloads)?
        .into_iter()
        .map(PerformanceSemanticEvent::BalanceChanged)
        .collect::<Vec<_>>();
        self.record_performance_events(&control_events)
    }

    /// A tick without a fresh sample (performance-control.md "Recovery without evidence").
    fn reconcile_performance_tick(
        &self,
        observed_at_unix_ms: u64,
        pipeline: PipelineActivity,
    ) -> RuntimeHostResult<()> {
        // Only this monitor thread changes control levels (the one production `observe` and
        // `observe_without_evidence` caller), so `raised` read here still holds below. Each
        // lock below is taken in its own statement: holding scheduler while taking policy
        // would add an edge against the existing policy -> scheduler order.
        let raised = lock(
            &self.performance_control,
            HostLocation::ReadPerformanceControlRaised,
        )?
        .raised();
        let mut owned_work = !pipeline.quiet;
        // #503 PERF-GATE (since 0.12.133; the coordinator's rulings of 12-05, 10 and 11): a lease
        // and an admitted dispatch count only beside a pipeline sample within the controller's
        // `OWNED_WORK_PIPELINE_WINDOW_MS`; a key held without a word (an automatic start waiting
        // at its start gate, its key renewed) no longer bars this exit once the pipeline is still.
        if raised && !owned_work && pipeline.recent {
            owned_work = !lock(&self.scheduler, HostLocation::ReadPerformanceOwnedLeases)?
                .active_instance_ids()
                .is_empty();
        }
        if raised && !owned_work && pipeline.recent {
            owned_work = !lock(self.policy()?, HostLocation::ReadPerformanceWorkloads)?
                .active_performance_workloads()?
                .is_empty();
        }
        let control_events = lock(
            &self.performance_control,
            HostLocation::ReconcilePerformanceTick,
        )?
        .observe_without_evidence(observed_at_unix_ms, owned_work)?
        .into_iter()
        .map(PerformanceSemanticEvent::BalanceChanged)
        .collect::<Vec<_>>();
        self.record_performance_events(&control_events)
    }

    pub(super) fn record_pipeline_performance(
        &self,
        signal: PipelinePerformanceSignal,
    ) -> RuntimeHostResult<()> {
        let events = lock(&self.performance, HostLocation::RecordPipelinePerformance)?
            .record_pipeline_signal(signal)?;
        self.record_performance_events(&events)
    }

    pub(super) fn performance_context(
        &self,
        instance_id: &str,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<PerformanceContext> {
        lock(&self.performance, HostLocation::ReadPerformanceContext)?
            .context(instance_id, observed_at_unix_ms)
    }

    pub(super) fn performance_control_directive(
        &self,
        instance_id: &str,
    ) -> RuntimeHostResult<PerformanceControlDirective> {
        lock(
            &self.performance_control,
            HostLocation::ReadPerformanceControlDirective,
        )?
        .directive(instance_id)
    }

    /// An observation event the contract rejects is dropped and degrades the monitor
    /// instead of ending the runtime; every other failure stays fatal.
    pub(super) fn record_performance_events(
        &self,
        events: &[PerformanceSemanticEvent],
    ) -> RuntimeHostResult<()> {
        for event in events {
            if let ObservationAppend::Rejected(error) = self.record_performance_event(event)? {
                self.degrade_performance_monitor(event.event_type(), error)?;
            }
        }
        Ok(())
    }

    fn record_performance_event(
        &self,
        event: &PerformanceSemanticEvent,
    ) -> RuntimeHostResult<ObservationAppend> {
        let (result, observation) = self.append_event_observed(
            event.severity(),
            EventSource::Runtime,
            OriginModule::PerformanceMonitor,
            EventActor::Runtime,
            self.events.system_links()?,
            event.payload(),
        );
        let persisted = match result {
            Ok(persisted) => persisted,
            Err(failure) => {
                let error = *failure.error;
                // The append hook also sanitizes fact invalidations once this draft is
                // persisted; only the draft stage itself rejecting the event is the
                // contract's verdict on the observation.
                if observation.draft.result == Some(TaskTimingResult::Err)
                    && is_sanitization_failure(&error)
                {
                    return Ok(ObservationAppend::Rejected(error));
                }
                return Err(error);
            }
        };
        let mut performance = lock(
            &self.performance,
            HostLocation::RecordPerformanceEventReference,
        )?;
        if !matches!(event, PerformanceSemanticEvent::BalanceChanged(_))
            || performance.counters_enabled()
        {
            performance.record_event_reference(event, *persisted.event_id())?;
        }
        Ok(ObservationAppend::Recorded)
    }

    /// The dropped event is visible as `perf.monitor_degraded` whose outcome is
    /// `performance_event_rejected` with the rejected event type, caused by the contract's
    /// sanitization outcome; a degraded event that fails itself is fatal as before.
    fn degrade_performance_monitor(
        &self,
        rejected: EventType,
        rejection: RuntimeHostError,
    ) -> RuntimeHostResult<()> {
        let tick = {
            let mut performance = lock(&self.performance, HostLocation::DegradePerformanceMonitor)?;
            if !performance.counters_enabled() {
                return Err(rejection);
            }
            let failure = rejected_event_outcome(&rejection, rejected);
            performance.record_monitor_failure(unix_ms_now()?, failure, None)?
        };
        for event in &tick.events {
            if let ObservationAppend::Rejected(error) = self.record_performance_event(event)? {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn observe_pipeline_event(&self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        // Workflow #385 P-m: a backend open names the backend an instance's baselines are kept
        // for; a frame's acquisition and an input's response are the shadow's samples, taken
        // whether or not the pipeline monitor still pairs events.
        if event.event_type() == EventType::RuntimeLifecycleObserved {
            return self.observe_pacing_backend(event);
        }
        // Since 0.12.179: a confirmed emulator start (no pipeline record and no sample).
        if event.event_type() == EventType::CommandValidated {
            return self.observe_pacing_emulator_start(event);
        }
        self.record_pacing_sample_of(event)?;
        if !is_pipeline_event(event.event_type())
            || !lock(&self.performance, HostLocation::ReadPerformanceMonitorState)?
                .accepts_pipeline_events()
        {
            return Ok(());
        }
        let result: RuntimeHostResult<Vec<PerformanceSemanticEvent>> = (|| {
            let instance_id = event.links().instance_id().ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PerformancePipelineInstanceMissing,
                    HostLocation::ObservePerformancePipelineEvent,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            // #503 PERF-GATE (the coordinator's rulings of 12-05, 2): whether the instance is a
            // handset, by its registration, read with its alias.
            let (instance_alias, handset) = lock(
                &self.registered_instances,
                HostLocation::ResolvePerformancePipelineInstance,
            )?
            .get(instance_id)
            .map(|instance| {
                (
                    instance.instance_alias.clone(),
                    instance.handset_system().is_some(),
                )
            })
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::PerformancePipelineInstanceUnknown,
                    HostLocation::ObservePerformancePipelineEvent,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?;
            let (touch_response_us, capture_acquire_us) = match event.payload() {
                EventPayload::Input(InputPayload::Committed(payload)) => {
                    (payload.touch_response_us(), None)
                }
                EventPayload::Capture(CapturePayload::Completed(payload)) => {
                    (None, payload.capture_acquire_us())
                }
                _ => (None, None),
            };
            let observation = PipelineEventObservation {
                event_type: event.event_type(),
                instance_id: instance_alias,
                observed_at_unix_ms: event.timestamp_unix_ms(),
                frame_id: event.links().frame_id().copied(),
                recognition_id: event.links().recognition_id().copied(),
                action_id: event.links().action_id().copied(),
                touch_response_us,
                capture_acquire_us,
                // #503 PERF-GATE (ruling 1): a tap as the shadow measurement judges one
                // (`record_pacing_sample_of`).
                tap: event.payload().action() == EventAction::InputTap,
                handset,
            };
            lock(
                &self.performance,
                HostLocation::ObservePerformancePipelineEvent,
            )?
            .observe_pipeline_event(observation)
        })();
        let semantic_events = match result {
            Ok(mut events) => {
                let mut recovered = lock(
                    &self.performance,
                    HostLocation::RecoverPerformancePipelineMonitor,
                )?
                .record_pipeline_success(event.timestamp_unix_ms())?;
                events.append(&mut recovered);
                events
            }
            Err(error) => {
                let tick = lock(
                    &self.performance,
                    HostLocation::DegradePerformancePipelineMonitor,
                )?
                .record_monitor_failure(
                    event.timestamp_unix_ms(),
                    error.outcome(),
                    Some(*event.event_id()),
                )?;
                tick.events
            }
        };
        self.record_performance_events(&semantic_events)
    }

    /// Workflow #385 P-m: what the shadow measurement reads from the `performance` section in
    /// effect (the defaults file's for a host started without actingd's manifest). The section
    /// passed its whole-section check when it was assembled or changed, so a refusal here is an
    /// invariant breach. Workflow #429 R-2: read at every evaluation, so a changed `mode` takes
    /// effect at the next one.
    pub(super) fn performance_measurement(
        &self,
    ) -> RuntimeHostResult<actingcommand_runtime_config::performance::PerformanceMeasurement> {
        lock(
            &self.runtime_config,
            HostLocation::ReadPerformanceMeasurement,
        )?
        .performance_measurement()
        .map_err(|failure| {
            RuntimeHostError::fatal(
                failure.failure_code(),
                HostLocation::ReadPerformanceMeasurement,
                RuntimeErrorCode::RuntimeHalted,
            )
            .with_outcome_values(|outcome| failure.with_values(outcome))
        })
    }

    /// Workflow #385 P-m: the registered instances' aliases, the shadow measurement's rows.
    fn pacing_instances(&self) -> RuntimeHostResult<Vec<String>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadPerformanceMeasurement,
        )?
        .values()
        .map(|instance| instance.instance_alias.clone())
        .collect())
    }

    /// Workflow #385 P-m (PERF §3.2): a frame's acquisition (`capture.completed`) or an input's
    /// backend response (`input.committed`, a tap or a gesture) of a registered instance, as a
    /// sample of the shadow measurement. An event of no registered instance gives none.
    fn record_pacing_sample_of(&self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        let measured = match event.payload() {
            EventPayload::Input(InputPayload::Committed(payload)) => {
                payload.touch_response_us().map(|value| (value, true))
            }
            EventPayload::Capture(CapturePayload::Completed(payload)) => {
                payload.capture_acquire_us().map(|value| (value, false))
            }
            _ => None,
        };
        let Some((value_us, input)) = measured else {
            return Ok(());
        };
        let Some(instance_id) = event.links().instance_id() else {
            return Ok(());
        };
        // Since 0.12.179: whether the instance is an emulator (a physical instance that is no
        // handset), the only one whose spans the slow judgment reads.
        let Some((instance_alias, emulator)) = lock(
            &self.registered_instances,
            HostLocation::ObservePerformancePipelineEvent,
        )?
        .get(instance_id)
        .map(|instance| {
            (
                instance.instance_alias.clone(),
                instance.provenance() == ExecutionBackendProvenance::PhysicalDevice
                    && instance.handset_system().is_none(),
            )
        }) else {
            return Ok(());
        };
        let source = if input {
            PacingSampleSource::TouchResponse {
                instance_alias: instance_alias.clone(),
                tap: event.payload().action() == EventAction::InputTap,
            }
        } else {
            PacingSampleSource::CaptureAcquire {
                instance_alias: instance_alias.clone(),
            }
        };
        let mut performance = lock(
            &self.performance,
            HostLocation::ObservePerformancePipelineEvent,
        )?;
        performance.note_pacing_emulator(&instance_alias, emulator);
        performance.record_pacing_sample(PacingSample {
            observed_at_unix_ms: event.timestamp_unix_ms(),
            source,
            value_us,
        });
        Ok(())
    }

    /// Workflow #385 P-m (PERF §3.5): a passed backend open of a registered instance names the
    /// backend its capture and touch baselines are kept for (a Nemu pair both).
    fn observe_pacing_backend(&self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        let EventPayload::Runtime(RuntimePayload::LifecycleObserved(payload)) = event.payload()
        else {
            return Ok(());
        };
        let Some(report) = payload.backend_open() else {
            return Ok(());
        };
        let Some(selected) = report.selected.as_deref() else {
            return Ok(());
        };
        if report.status != actingcommand_contract::BackendObservationStatus::Passed {
            return Ok(());
        }
        let roles: &[PacingBackendRole] = match report.entry {
            actingcommand_contract::BackendOpenEntry::Capture => &[PacingBackendRole::Capture],
            actingcommand_contract::BackendOpenEntry::Input => &[PacingBackendRole::Touch],
            actingcommand_contract::BackendOpenEntry::NemuPair => {
                &[PacingBackendRole::Capture, PacingBackendRole::Touch]
            }
        };
        let Some(instance_id) = event.links().instance_id() else {
            return Ok(());
        };
        let Some(instance_alias) = lock(
            &self.registered_instances,
            HostLocation::ObservePerformanceBackend,
        )?
        .get(instance_id)
        .map(|instance| instance.instance_alias.clone()) else {
            return Ok(());
        };
        let mut performance = lock(&self.performance, HostLocation::ObservePerformanceBackend)?;
        for role in roles {
            performance.note_pacing_backend(&instance_alias, *role, selected);
        }
        Ok(())
    }

    /// Since 0.12.179 (`contracts/performance-control.md`, "Slow judgment"): the record that ends
    /// every emulator start the Runtime confirmed, whoever drove it (an operator's start or
    /// restart through the Lab or the console, an agent's, the automatic start and the idle wake,
    /// the emulator watch, the recovery ladder's emulator restart): `command.validated` of
    /// `emulator.instance_start`, performed, under a registered instance. Its time is the start the
    /// slow judgment reads. A backend open is no such start; neither is a start outside the Runtime.
    fn observe_pacing_emulator_start(&self, event: &PersistedEvent) -> RuntimeHostResult<()> {
        let EventPayload::Command(actingcommand_contract::CommandPayload::Validated(payload)) =
            event.payload()
        else {
            return Ok(());
        };
        if event.payload().action() != EventAction::EmulatorInstanceStart
            || payload.effect_disposition() != actingcommand_contract::EffectDisposition::Performed
        {
            return Ok(());
        }
        let Some(instance_id) = event.links().instance_id() else {
            return Ok(());
        };
        let Some(instance_alias) = lock(
            &self.registered_instances,
            HostLocation::ObservePerformanceBackend,
        )?
        .get(instance_id)
        .map(|instance| instance.instance_alias.clone()) else {
            return Ok(());
        };
        lock(&self.performance, HostLocation::ObservePerformanceBackend)?
            .note_pacing_emulator_started(&instance_alias, event.timestamp_unix_ms());
        Ok(())
    }

    /// `RuntimeOperation::PerformanceStatus` (Workflow #385 P-m, PERF §4.6; register §1.61
    /// W15): the shadow measurement's rows, read from memory. Nothing is read from or appended
    /// to the ledger. #407 PERF-READ (§1.280): with the memory parts by owner and the vision
    /// times, read before the performance lock, the last lock the status read takes. Since 0.12.196:
    /// with how far the ledger's background check is, for a request that asks (`with_ledger_check`).
    pub(super) fn performance_status_read(
        &self,
        with_ledger_check: bool,
    ) -> Result<OperationSuccess, RequestFailure> {
        let settings = self.performance_measurement()?;
        let instances = self.pacing_instances()?;
        let now = self.clock.sample()?.unix_ms;
        let mut memory_warnings = Vec::new();
        let memory = self.memory_status(&mut memory_warnings)?;
        let vision = self.vision_timings();
        // Workflow #407 GPU-1 C (design §2.5): the vision provider's GPU warnings, from its
        // memory, before the performance lock.
        let mut vision_warnings = self.vision_warnings();
        let mut status = lock(&self.performance, HostLocation::ReadPerformanceStatus)?
            .pacing_status(now, &settings, &instances);
        // #422 W1-8 (P29; QR-1 review L-4 follow-up): the ledger reader pool's pages and their
        // times, read from the ledger's memory without a writer command; absent without a pool.
        status.ledger_read_pages = self.ledger.reader_pool_pages().map(ledger_read_pages);
        // Since 0.12.196 (`runtime-client` 43): a reader of 41 or lower refuses the member, and
        // never asks for it.
        if with_ledger_check {
            status.ledger_check = self.ledger.check_status();
        }
        status.memory = Some(memory);
        status.vision = vision;
        // The memory's warning first, then the vision provider's, so the bound on warnings never
        // drops them.
        memory_warnings.append(&mut vision_warnings);
        memory_warnings.append(&mut status.warnings);
        memory_warnings.truncate(actingcommand_contract::MAX_PERFORMANCE_STATUS_WARNINGS);
        status.warnings = memory_warnings;
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::PerformanceStatus {
                status: Box::new(status),
            },
            failure_outcome: None,
        })
    }

    /// #385 P-k (PERF v1.4.2 §4.6, §5.4, §5.6 item 2): the pacing factor and the extra rounds in
    /// effect for `instance_alias`, which a contained run hands each of its steps
    /// (`step_pacing()`): the last evaluation's; 1 000 and none under `observe`, before the first
    /// evaluation, without counters or without a row. They are read under the performance lock
    /// alone, the last lock the status read takes; a poisoned lock is fatal.
    pub(super) fn effective_pacing(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<crate::performance::EffectivePacing> {
        #[cfg(test)]
        if let Some(pinned) = lock(
            &self.pacing_factor_pins_for_test,
            crate::codes::test_spellings::TestLocation::PinPacingFactorForTest,
        )?
        .get(instance_alias)
        .copied()
        {
            return Ok(pinned);
        }
        Ok(
            lock(&self.performance, HostLocation::ReadPerformanceStatus)?
                .effective_pacing(instance_alias),
        )
    }

    /// Workflow #386 SR-2b-2: the pacing stage in effect for `instance_alias` (the last
    /// evaluation's; S0 under `observe`, before the first evaluation, without counters or without
    /// a row), which gates its owed reruns. Read under the performance lock alone, as
    /// [`Self::effective_pacing`] is; a poisoned lock is fatal.
    pub(super) fn effective_pacing_stage(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<actingcommand_contract::PerformancePacingStage> {
        #[cfg(test)]
        if let Some(pinned) = lock(
            &self.pacing_stage_pins_for_test,
            crate::codes::test_spellings::TestLocation::PinPacingFactorForTest,
        )?
        .get(instance_alias)
        .copied()
        {
            return Ok(pinned);
        }
        Ok(
            lock(&self.performance, HostLocation::ReadPerformanceStatus)?
                .effective_stage(instance_alias),
        )
    }

    /// #385 P-k (PERF v1.4.2 §5.2, §10.3): `performance.pacing.pre_input_wait_base_ms` of the
    /// `performance` section in effect, read at start-up with the section; a step's pre-input
    /// wait is this × (f − 1000) / 1000.
    pub(super) fn pre_input_wait_base_ms(&self) -> RuntimeHostResult<u64> {
        Ok(self
            .performance_measurement()?
            .pacing
            .pre_input_wait_base_ms)
    }

    /// Workflow #385 P-m: whether the host timer probe runs, and how: only beside an enabled
    /// monitor and with `host_probe.timer.enabled`.
    pub(super) fn timer_probe_settings(
        &self,
    ) -> RuntimeHostResult<
        Option<actingcommand_runtime_config::performance::responsiveness::HostProbeSettings>,
    > {
        if !lock(&self.performance, HostLocation::RunPerformanceProbe)?.counters_enabled() {
            return Ok(None);
        }
        let timer = self.performance_measurement()?.responsiveness.timer;
        Ok(timer.signal.enabled.then_some(timer))
    }

    /// Workflow #385 P-m (PERF §3.2, §11): a host probe that could not run; its signal stays
    /// unknown and the status read carries `perf_probe_unavailable`.
    pub(super) fn performance_probe_unavailable(
        &self,
        probe: ProbeKind,
        cause: Outcome,
    ) -> RuntimeHostResult<()> {
        let outcome = Outcome::new(PacingCode::ProbeUnavailable)
            .probe_kind(probe)
            .caused_by(cause);
        lock(&self.performance, HostLocation::RunPerformanceProbe)?
            .pacing_probe_unavailable(probe, outcome);
        Ok(())
    }
}

/// Workflow #385 P-m (PERF §3.2): the host timer probe. Every `interval_ms` it sleeps `burst`
/// times for `period_ms` and hands each oversleep, in microseconds, to the shadow measurement:
/// the time this thread waited for the processor after its timer fired. It reads no device and
/// writes nothing to the ledger. A failure ends it with `perf_probe_unavailable`; the Runtime
/// goes on.
pub(super) fn performance_probe_loop(
    shared: Arc<HostShared>,
    probe: actingcommand_runtime_config::performance::responsiveness::HostProbeSettings,
) -> RuntimeHostResult<()> {
    let period = Duration::from_millis(probe.period_ms.unwrap_or(0));
    let interval = Duration::from_millis(probe.interval_ms);
    let slice = Duration::from_millis(100);
    while !shared.fatal.is_shutdown_requested() {
        let started = std::time::Instant::now();
        let mut oversleeps = Vec::new();
        for _ in 0..probe.burst {
            let before = std::time::Instant::now();
            thread::sleep(period);
            let overslept = before.elapsed().saturating_sub(period);
            oversleeps.push(u64::try_from(overslept.as_micros()).unwrap_or(u64::MAX));
        }
        let recorded = unix_ms_now().and_then(|observed_at_unix_ms| {
            let mut performance = lock(
                &shared.performance,
                HostLocation::RecordPerformanceProbeSample,
            )?;
            for value_us in oversleeps {
                performance.record_pacing_sample(PacingSample {
                    observed_at_unix_ms,
                    source: PacingSampleSource::Probe(ProbeKind::Timer),
                    value_us,
                });
            }
            Ok(())
        });
        if let Err(error) = recorded {
            shared.performance_probe_unavailable(ProbeKind::Timer, error.outcome())?;
            return Ok(());
        }
        // The rest of the interval, in slices, so that a shutdown is seen within one.
        let mut rest = interval.saturating_sub(started.elapsed());
        while !rest.is_zero() && !shared.fatal.is_shutdown_requested() {
            let nap = rest.min(slice);
            thread::sleep(nap);
            rest = rest.saturating_sub(nap);
        }
    }
    Ok(())
}

const fn is_pipeline_event(event_type: EventType) -> bool {
    matches!(
        event_type,
        EventType::InputCommitted
            | EventType::CaptureRequested
            | EventType::CaptureCompleted
            | EventType::CaptureFailed
            | EventType::RecognitionRequested
            | EventType::RecognitionCompleted
            | EventType::RecognitionFailed
            | EventType::TaskEffectIntent
            | EventType::TaskEffectCompleted
            | EventType::TaskStepFinished
            | EventType::TaskCompleted
            | EventType::TaskFailed
            | EventType::TaskCancelled
    )
}

/// Since 0.12.205: how long after the monitor's loop began the first seal of the Runtime's fact store
/// is due, and how long after one the ledger's writer did not answer in time the next try is;
/// `ledger_observer.fact_snapshot_interval_ms` in effect where that is shorter.
const RUNTIME_FACT_SEAL_SOON: Duration = Duration::from_secs(60);

/// Since 0.12.205: what the monitor's loop hands from one tick to the next for the periodic seal of
/// the Runtime's fact store ([`HostShared::seal_runtime_facts_on_tick`]).
#[derive(Clone, Copy)]
pub(crate) struct RuntimeFactSealPace {
    /// The time the loop slept since it last tried a seal, or since it began.
    since: Duration,
    /// Whether the next try is due after [`RUNTIME_FACT_SEAL_SOON`] and not after the interval: until
    /// this start sealed once, so that starts that each end before an interval does not leave the
    /// next one ever more changes to replay, and after a try the ledger's writer did not answer in
    /// time.
    soon: bool,
}

impl RuntimeFactSealPace {
    /// What the loop begins with.
    pub(crate) const fn at_start() -> Self {
        Self {
            since: Duration::ZERO,
            soon: true,
        }
    }
}

impl HostShared {
    /// The periodic seal of the Runtime's fact store at one tick of the monitor's loop: `pace` is
    /// what the tick before it answered, `slept` this tick's sleep. Once the time slept since the
    /// last try reaches `ledger_observer.fact_snapshot_interval_ms` in effect, whatever the sampling
    /// period, the store is sealed if it changed since its last seal
    /// (`append_runtime_fact_snapshot_if_dirty`); the first seal of a start is due after
    /// [`RUNTIME_FACT_SEAL_SOON`]. The interval is read at every tick (settable since 0.12.205), so a
    /// changed one is in force at the next tick, measured from the last try. Answers what the next
    /// tick counts on from. #411 A51 (R3): a ledger read the writer did not answer in time skips this
    /// seal, said in the daemon's log; the store stays dirty and is tried again after
    /// [`RUNTIME_FACT_SEAL_SOON`]. Every other failure stops the Runtime.
    fn seal_runtime_facts_on_tick(
        &self,
        pace: RuntimeFactSealPace,
        slept: Duration,
    ) -> RuntimeHostResult<RuntimeFactSealPace> {
        let since = pace.since.saturating_add(slept);
        let counted = self.fact_snapshot_interval().and_then(|interval| {
            let due = if pace.soon {
                interval.min(RUNTIME_FACT_SEAL_SOON)
            } else {
                interval
            };
            if since < due {
                return Ok(RuntimeFactSealPace { since, ..pace });
            }
            let soon = match self.append_runtime_fact_snapshot_if_dirty() {
                Ok(sealed) => pace.soon && !sealed,
                Err(error) if unanswered_ledger_read(&error) => {
                    self.fatal.report_skipped(&error.outcome());
                    true
                }
                Err(error) => return Err(error),
            };
            Ok(RuntimeFactSealPace {
                since: Duration::ZERO,
                soon,
            })
        });
        if let Err(error) = &counted {
            self.fatal.mark(error.clone())?;
        }
        counted
    }
}

/// The performance monitor's loop, the host's one periodic sample: a sleep of the sampling period,
/// then a tick. The first sleep is `sample_interval`, the start's; Workflow #513: each later one is
/// the period the tick before it took (`HostShared::sample_performance`), so a changed
/// `performance.monitor.sample_interval_ms` is in force from the next tick on.
pub(super) fn performance_monitor_loop(
    shared: Arc<HostShared>,
    mut sample_interval: Duration,
) -> RuntimeHostResult<()> {
    let mut runtime_fact_seal = RuntimeFactSealPace::at_start();
    while !shared.fatal.is_shutdown_requested() {
        thread::sleep(sample_interval);
        if shared.fatal.is_shutdown_requested() {
            break;
        }
        // Workflow #503 SD-1: no tick takes lifecycle work while a shutdown request's settling
        // window is open; the next tick after its end runs as any other.
        let Some(_work) =
            shared.begin_unsettled_work(super::installation::UnsettledWork::PerformanceTick)?
        else {
            continue;
        };
        let stop_sampling = match shared.sample_performance(unix_ms_now) {
            Ok(stop_sampling) => stop_sampling,
            Err(error) => {
                shared.fatal.mark(error.clone())?;
                return Err(error);
            }
        };
        // #503 MEM-R (register §1.561): relief below the start gate is judged at this sample, the
        // host's one periodic sample. A failure the Runtime does not survive ends the monitor as
        // the sample's own does; any other is said in the daemon's log and the next sample goes on.
        if let Err(error) = shared.relieve_commit_on_sample() {
            if error.is_fatal() {
                shared.fatal.mark(error.clone())?;
                return Err(error);
            }
            shared.fatal.report_warning(&error.outcome());
        }
        // Workflow #513 A1: `false` only in a test that holds the frame cleaner.
        let retention_enabled = shared.maintain_frame_retention()?;
        // #285 S12: how much is stored and how long the disk lasts, when a reading is due; behind the
        // cleaner's round, whose walk sums the materials. Only a failure the Runtime does not survive
        // comes back.
        if let Err(error) = shared.watch_storage() {
            shared.fatal.mark(error.clone())?;
            return Err(error);
        }
        runtime_fact_seal =
            shared.seal_runtime_facts_on_tick(runtime_fact_seal, sample_interval)?;
        if stop_sampling && !retention_enabled {
            break;
        }
        sample_interval = shared.next_sample_interval(sample_interval)?;
    }
    Ok(())
}

/// #503 PERF-GATE-T, tests: on a host whose test holds its performance loop
/// (`RuntimeHostConfig::with_performance_ticks_held_for_test`), the test appends a pipeline record
/// through the host's own append, reads the monitor as a tick reads it and takes each tick itself.
#[cfg(test)]
impl RuntimeHost {
    /// One record appended through the host's own append (`append_event_raw`), which hands the
    /// persisted record to the pipeline monitor (`observe_pipeline_event`) as every producer's
    /// append does.
    pub(crate) fn append_pipeline_event_for_test(
        &self,
        source: EventSource,
        module: OriginModule,
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
    ) -> RuntimeHostResult<PersistedEvent> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::AppendPipelineEventForTest)?
            .append_event_raw(
                EventSeverity::Info,
                source,
                module,
                EventActor::Runtime,
                links,
                payload,
            )
    }

    /// The monitor's read for the controller at `observed_at_unix_ms` (`control_observation`), as
    /// a performance tick takes it.
    pub(crate) fn performance_control_observation_for_test(
        &self,
        observed_at_unix_ms: u64,
    ) -> RuntimeHostResult<Option<crate::PerformanceControlObservation>> {
        let location =
            crate::codes::test_spellings::TestLocation::PerformanceControlObservationForTest;
        lock(&self.shared_ref(location)?.performance, location)?
            .control_observation(observed_at_unix_ms)
    }

    /// One performance tick whose clock reads `clock_unix_ms`, the one the monitor's loop takes
    /// (`sample_performance`): the monitor's reads and the controller's step from them.
    pub(crate) fn sample_performance_for_test(
        &self,
        clock_unix_ms: u64,
    ) -> RuntimeHostResult<bool> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::SamplePerformanceForTest)?
            .sample_performance(|| Ok(clock_unix_ms))
    }

    /// Since 0.12.205: the periodic seal of the Runtime's fact store at one tick, as the monitor's
    /// loop takes it (`seal_runtime_facts_on_tick`): `pace` is what the tick before it answered, the
    /// first tick's what the loop begins with (`RuntimeFactSealPace::at_start`), `slept` this tick's
    /// sleep.
    pub(crate) fn seal_runtime_facts_on_tick_for_test(
        &self,
        pace: RuntimeFactSealPace,
        slept: Duration,
    ) -> RuntimeHostResult<RuntimeFactSealPace> {
        self.shared_ref(
            crate::codes::test_spellings::TestLocation::AppendRuntimeFactSnapshotForTest,
        )?
        .seal_runtime_facts_on_tick(pace, slept)
    }

    /// Workflow #513: one business admission now, as every one is taken (`admit_capacity`).
    pub(crate) fn admit_capacity_for_test(
        &self,
    ) -> RuntimeHostResult<actingcommand_contract::CapacityDecision> {
        self.shared_ref(HostLocation::AdmitCapacity)?
            .admit_capacity()
    }

    /// Workflow #513: what the Artifact store is answered now for `bytes` at `path`.
    pub(crate) fn admit_artifact_bytes_for_test(
        &self,
        path: &Path,
        bytes: u64,
    ) -> RuntimeHostResult<actingcommand_contract::CapacityDecision> {
        let shared = self.shared_ref(HostLocation::AdmitCapacity)?;
        let admission = lock(&shared.performance, HostLocation::AdmitCapacity)?
            .artifact_admission_for_test()?;
        admission
            .decide(path, bytes)
            .map_err(RuntimeHostError::artifact)
    }

    /// Workflow #513: the performance monitor's lock, held until the returned guard drops, as a
    /// sample whose disks do not answer holds it: a request answered meanwhile took no lock of
    /// the monitor's and no sample.
    pub(crate) fn hold_performance_monitor_for_test(
        &self,
    ) -> RuntimeHostResult<MutexGuard<'_, PerformanceMonitor>> {
        let shared = self.shared_ref(HostLocation::AdmitCapacity)?;
        lock(&shared.performance, HostLocation::AdmitCapacity)
    }

    /// Workflow #513: how long the monitor's loop would sleep after the last tick
    /// (`next_sample_interval`).
    pub(crate) fn next_sample_interval_for_test(
        &self,
        slept: Duration,
    ) -> RuntimeHostResult<Duration> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::SamplePerformanceForTest)?
            .next_sample_interval(slept)
    }
}

/// #422 W1-8 (P29): the reader pool's pages as the performance status shows them, in
/// milliseconds (a time past `u64::MAX` milliseconds shows as `u64::MAX`).
fn ledger_read_pages(
    pages: actingcommand_ledger::LedgerReaderPoolPages,
) -> actingcommand_contract::LedgerReadPagesStatus {
    let ms = |duration: Duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
    actingcommand_contract::LedgerReadPagesStatus {
        pages: pages.pages,
        total_ms: ms(pages.total),
        longest_ms: ms(pages.longest),
        last_ms: ms(pages.last),
    }
}
