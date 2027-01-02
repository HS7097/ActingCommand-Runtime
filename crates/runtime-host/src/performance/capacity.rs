// SPDX-License-Identifier: AGPL-3.0-only

use super::{
    PerformanceMonitor, PerformanceMonitorConfig, PerformanceSemanticEvent, PerformanceTick,
    rejected_event_outcome, system_performance_sampler,
};
use crate::codes::{HostCode, HostLocation};
use crate::events::{RuntimeEvents, is_sanitization_failure};
use crate::host::PolicyWakeSignal;
use crate::{PolicyTrigger, RuntimeClock, RuntimeClockSample, RuntimeHostError, RuntimeHostResult};
use actingcommand_artifact_store::{
    ArtifactCapacityAdmission, ArtifactStore, ArtifactStoreError, ArtifactStoreResult,
};
use actingcommand_contract::codes::{ContractCode, ContractLocation, SharedCode};
use actingcommand_contract::outcome::{Code, Outcome, RawSource};
use actingcommand_contract::{
    AuditInput, CapacityAdmissionOutcome, CapacityAdmissionReason, CapacityDecision,
    CapacityFactReference, CapacityPurpose, CapacityState, CapacityThresholds,
    CapacityVolumeSample, EventActor, EventSeverity, EventSource, EventType, LifecycleNativeDetail,
    OriginModule, OwnerEpoch, PerformanceCapacitySample, PerformanceMetric,
    PerformanceMonitorHealth, PerformanceMonitorStateEventData, PerformancePayloadDraft,
    PerformancePressureEventData, PerformancePressureKind, PerformancePressureRecord,
    PerformancePressureSeverity, PerformancePressureValue, RuntimeErrorCode,
};
use actingcommand_host_metrics::{CapacityTarget, OwnedImages, capacity_volume, sample_capacity};
use actingcommand_ledger::{GlobalLedger, PersistedEvent};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// #411 A34: takes one fresh capacity sample and records it through the monitor's own commit
/// (`PerformanceMonitor::resample_capacity`). The host installs it once its shared state exists.
pub(crate) type CapacityResampler = Arc<dyn Fn() -> RuntimeHostResult<()> + Send + Sync>;

pub(crate) struct CapacityPreflightConfig {
    pub(crate) performance: Option<PerformanceMonitorConfig>,
    /// The configuration file's: no instruction value is restored yet (Workflow #513).
    pub(crate) thresholds: CapacityThresholds,
    /// Workflow #383 AO-7: where the capacity monitor's records raise the policy driver's wakes.
    pub(crate) policy_wakes: Arc<PolicyWakeSignal>,
}

pub(crate) struct CapacityRoots {
    owner_epoch: OwnerEpoch,
    targets: Vec<(CapacityPurpose, CapacityTarget)>,
}

impl CapacityRoots {
    pub(crate) fn new(
        owner_epoch: OwnerEpoch,
        state: &Path,
        artifacts: &Path,
    ) -> RuntimeHostResult<Self> {
        let exe = std::env::current_exe()
            .map_err(|error| native_failure(HostCode::CapacityInstallationPathFailed, error))?;
        let installation = exe
            .parent()
            .ok_or_else(|| failure(HostCode::CapacityInstallationPathFailed))?;
        Ok(Self {
            owner_epoch,
            targets: vec![
                (
                    CapacityPurpose::Installation,
                    CapacityTarget {
                        path: installation.to_path_buf(),
                    },
                ),
                (
                    CapacityPurpose::State,
                    CapacityTarget {
                        path: state.to_path_buf(),
                    },
                ),
                (
                    CapacityPurpose::Artifact,
                    CapacityTarget {
                        path: artifacts.join("artifacts"),
                    },
                ),
                (
                    CapacityPurpose::ArtifactStaging,
                    CapacityTarget {
                        path: artifacts.to_path_buf(),
                    },
                ),
            ],
        })
    }
}

/// Since 0.12.205: the volume the state root lies on ([`PerformanceMonitor::state_volume`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StateVolume {
    /// Its free bytes; `None` when the sample could not read them.
    pub(crate) free_bytes: Option<u64>,
    /// Whether the materials lie on it too.
    pub(crate) holds_artifacts: bool,
}

#[derive(Clone)]
struct CommittedCapacity {
    sample: PerformanceCapacitySample,
    reference: CapacityFactReference,
}

/// A projection of one B3 commit, never an independent sampler or source of facts: a stale
/// fact is re-sampled only through the monitor's own commit (#411 A34).
struct CapacityProjection {
    owner_epoch: OwnerEpoch,
    targets: Vec<(CapacityPurpose, CapacityTarget)>,
    clock: Arc<dyn RuntimeClock>,
    committed: Mutex<Option<CommittedCapacity>>,
    /// #411 A34: the Artifact admission's re-sample, absent until the host installs it.
    resample: Mutex<Option<CapacityResampler>>,
}

/// #411 A34: an admission whose committed sample is outside freshness (and only that one) takes
/// one fresh sample through `resample`, the periodic sampler's own commit, and decides on it. A
/// re-sample that cannot be taken leaves its own refusal (an Unknown volume and its cause, or
/// no recorded fact); one that cannot be committed returns its error. Never more than one.
fn decide_resampled(
    decide: impl Fn() -> RuntimeHostResult<CapacityDecision>,
    resample: impl FnOnce() -> RuntimeHostResult<()>,
) -> RuntimeHostResult<CapacityDecision> {
    let decision = decide()?;
    if decision.reason != CapacityAdmissionReason::OutsideFreshness {
        return Ok(decision);
    }
    resample()?;
    decide()
}

impl CapacityProjection {
    fn decide(&self, target: Option<&Path>, bytes: u64) -> RuntimeHostResult<CapacityDecision> {
        let committed = self
            .committed
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))?
            .clone();
        let bindings = self
            .targets
            .iter()
            .map(|(purpose, target)| (*purpose, capacity_volume(&target.path)))
            .collect::<Vec<_>>();
        let target_volume = target.map(capacity_volume);
        // Time spent resolving a binding cannot extend the sample's freshness.
        let now = self.clock.sample()?;
        let mut decision = CapacityDecision {
            owner_epoch: self.owner_epoch,
            decided_at_unix_ms: now.unix_ms,
            decided_at_monotonic_ms: now.monotonic_ms,
            requested_bytes: bytes,
            target_volume: target_volume
                .as_ref()
                .and_then(|binding| binding.as_ref().ok())
                .cloned(),
            admission_result: CapacityAdmissionOutcome::Unknown,
            reason: CapacityAdmissionReason::NoCommittedFact,
            fact: committed.as_ref().map(|value| value.reference.clone()),
        };
        let Some(committed) = committed else {
            return Ok(decision);
        };
        let sample = &committed.sample;
        if sample.owner_epoch != self.owner_epoch {
            decision.reason = CapacityAdmissionReason::OwnerChanged;
            return Ok(decision);
        }
        if sample
            .volumes
            .iter()
            .any(|volume| volume.available_bytes.is_none())
        {
            decision.reason = CapacityAdmissionReason::SampleUnavailable;
            return Ok(decision);
        }
        if !now
            .unix_ms
            .checked_sub(sample.observed_at_unix_ms)
            .is_some_and(|age| age <= sample.freshness_ms)
            || !now
                .monotonic_ms
                .checked_sub(sample.observed_at_monotonic_ms)
                .is_some_and(|age| age <= sample.freshness_ms)
        {
            decision.reason = CapacityAdmissionReason::OutsideFreshness;
            return Ok(decision);
        }
        if bindings.iter().any(|(purpose, binding)| {
            !sample.volumes.iter().any(|volume| {
                volume.purposes.contains(purpose)
                    && binding.as_ref().ok() == volume.volume_id.as_ref()
                    && binding.is_ok()
            })
        }) || target_volume.as_ref().is_some_and(|binding| {
            binding.as_ref().ok().is_none_or(|id| {
                !sample
                    .volumes
                    .iter()
                    .any(|volume| volume.volume_id.as_ref() == Some(id))
            })
        }) {
            decision.reason = CapacityAdmissionReason::BindingChanged;
            return Ok(decision);
        }
        let mut outcome = CapacityAdmissionOutcome::Allowed;
        for volume in &sample.volumes {
            let Some(free) = volume.available_bytes else {
                decision.reason = CapacityAdmissionReason::SampleUnavailable;
                return Ok(decision);
            };
            let bytes = if target_volume
                .as_ref()
                .and_then(|binding| binding.as_ref().ok())
                == volume.volume_id.as_ref()
            {
                bytes
            } else {
                0
            };
            let Some(required) = sample.thresholds.hard_bytes.checked_add(bytes) else {
                decision.admission_result = CapacityAdmissionOutcome::RequiredBytesOverflow;
                decision.reason = CapacityAdmissionReason::KnownBytesOverflow;
                return Ok(decision);
            };
            if free < required {
                decision.admission_result = CapacityAdmissionOutcome::HardPressure;
                decision.reason = CapacityAdmissionReason::HardThreshold;
                return Ok(decision);
            }
            if free < sample.thresholds.soft_bytes {
                outcome = CapacityAdmissionOutcome::SoftPressure;
            }
        }
        decision.admission_result = outcome;
        decision.reason = CapacityAdmissionReason::FreshSample;
        Ok(decision)
    }

    /// Whether the last committed sample closes the gate ([`gate_closed`]); with none committed it
    /// is closed. Read alone: no volume is resolved, nothing is sampled, and the sample's age is
    /// not judged, which an admission does itself ([`Self::decide`]).
    fn closed(&self) -> RuntimeHostResult<bool> {
        Ok(self
            .committed
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))?
            .as_ref()
            .is_none_or(|committed| gate_closed(&committed.sample)))
    }

    fn commit(
        &self,
        sample: PerformanceCapacitySample,
        event: &PersistedEvent,
    ) -> RuntimeHostResult<()> {
        let reference = CapacityFactReference {
            event_id: *event.event_id(),
            sequence: event.sequence(),
            owner_epoch: sample.owner_epoch,
            observed_at_unix_ms: sample.observed_at_unix_ms,
            observed_at_monotonic_ms: sample.observed_at_monotonic_ms,
        };
        *self
            .committed
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))? =
            Some(CommittedCapacity { sample, reference });
        Ok(())
    }

    /// A live sample that records no summary keeps the last recorded fact's reference.
    fn refresh(&self, sample: PerformanceCapacitySample) -> RuntimeHostResult<()> {
        let mut committed = self
            .committed
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))?;
        let reference = committed
            .take()
            .map(|committed| committed.reference)
            .ok_or_else(|| failure(HostCode::CapacityRecordedFactMissing))?;
        *committed = Some(CommittedCapacity { sample, reference });
        Ok(())
    }
}

impl ArtifactCapacityAdmission for CapacityProjection {
    fn decide(&self, path: &Path, bytes: u64) -> ArtifactStoreResult<CapacityDecision> {
        decide_resampled(
            || self.decide(Some(path), bytes),
            || {
                let resample = self
                    .resample
                    .lock()
                    .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))?
                    .clone();
                resample.map_or(Ok(()), |resample| resample())
            },
        )
        .map_err(|error| {
            ArtifactStoreError::fatal(error.code(), error.operation(), error.to_string())
        })
    }
}

pub(super) struct CapacityMonitor {
    pub(super) interval: Duration,
    thresholds: CapacityThresholds,
    projection: Arc<CapacityProjection>,
    consecutive_failures: u16,
    pressure: Option<PerformancePressureRecord>,
    /// The capacity sample of the last recorded summary; material change is measured against it.
    pub(super) recorded: Option<PerformanceCapacitySample>,
    /// Workflow #383 AO-7: each record this monitor commits raises its policy driver wake here.
    policy_wakes: Arc<PolicyWakeSignal>,
    /// Since 0.12.198 (`contracts/capacity-admission.md`, "While the gate is closed"): when, on the
    /// Runtime's monotonic clock, the gate closed; `None` while it is open. A start begins with an
    /// open gate, so one that finds it closed says so again.
    closed_since_monotonic_ms: Option<u64>,
    /// Since 0.12.198: the closings and openings of the gate the host has not recorded yet, in
    /// order ([`PerformanceMonitor::take_capacity_gate_changes`]).
    gate_changes: Vec<Outcome>,
}

impl PerformanceMonitor {
    /// S3 calls this after Ledger opens and before Provider/business construction.
    pub(crate) fn preflight_capacity(
        config: CapacityPreflightConfig,
        roots: CapacityRoots,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
        artifacts: &ArtifactStore,
        clock: Arc<dyn RuntimeClock>,
    ) -> RuntimeHostResult<Self> {
        config
            .thresholds
            .validate()
            .map_err(|_| failure(SharedCode::InvalidCapacityThresholds))?;
        let interval = config
            .performance
            .as_ref()
            .map_or(Duration::from_secs(2), |config| config.sample_interval);
        // #503 NOISE-A: the system sampler and the monitor share one handle of owned images,
        // which the host fills once its provider is installed.
        let owned_images = OwnedImages::default();
        let mut monitor = match config.performance {
            Some(config) => {
                let gpu = config.gpu_aggregate();
                Self::enabled(
                    config,
                    system_performance_sampler(gpu, owned_images.clone()),
                )?
            }
            None => Self::disabled(),
        };
        monitor.owned_images = owned_images;
        let projection = Arc::new(CapacityProjection {
            owner_epoch: roots.owner_epoch,
            targets: roots.targets,
            clock,
            committed: Mutex::new(None),
            resample: Mutex::new(None),
        });
        monitor.capacity = Some(CapacityMonitor {
            interval,
            thresholds: config.thresholds,
            projection: Arc::clone(&projection),
            consecutive_failures: 0,
            pressure: None,
            recorded: None,
            policy_wakes: config.policy_wakes,
            closed_since_monotonic_ms: None,
            gate_changes: Vec::new(),
        });
        monitor.sample_and_record_capacity(ledger, events)?;
        artifacts
            .install_capacity_admission(projection)
            .map_err(RuntimeHostError::artifact)?;
        monitor.admit_capacity(ledger, events)?;
        Ok(monitor)
    }

    /// #411 A34: installs the Artifact admission's re-sample (host start).
    pub(crate) fn install_capacity_resampler(
        &self,
        resample: CapacityResampler,
    ) -> RuntimeHostResult<()> {
        *self
            .capacity
            .as_ref()
            .ok_or_else(|| failure(SharedCode::CapacityOwnerMissing))?
            .projection
            .resample
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))? = Some(resample);
        Ok(())
    }

    /// Workflow #513, tests: the admission the Artifact store asks before it writes bytes. Asked
    /// without this monitor's lock, as the store asks it.
    #[cfg(test)]
    pub(crate) fn artifact_admission_for_test(
        &self,
    ) -> RuntimeHostResult<Arc<dyn ArtifactCapacityAdmission>> {
        let capacity = self
            .capacity
            .as_ref()
            .ok_or_else(|| failure(SharedCode::CapacityOwnerMissing))?;
        Ok(Arc::clone(&capacity.projection) as Arc<dyn ArtifactCapacityAdmission>)
    }

    /// Workflow #513 (`contracts/capacity-admission.md`, "Changing the thresholds"): takes the
    /// thresholds in effect. A pair other than the monitor's is in force at once: one fresh sample
    /// is judged by it and recorded through the monitor's own commit
    /// ([`Self::resample_capacity`]), whose committed fact every admission after it decides by, so
    /// no admission falls between two pairs. The same pair samples and records nothing.
    pub(crate) fn take_capacity_thresholds(
        &mut self,
        thresholds: CapacityThresholds,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
    ) -> RuntimeHostResult<()> {
        thresholds
            .validate()
            .map_err(|_| failure(SharedCode::InvalidCapacityThresholds))?;
        match self.capacity.as_mut() {
            Some(capacity) if capacity.thresholds != thresholds => {
                capacity.thresholds = thresholds;
            }
            _ => return Ok(()),
        }
        self.resample_capacity(ledger, events)
    }

    pub(crate) fn capacity_enabled(&self) -> bool {
        self.capacity.is_some()
    }

    pub(crate) fn counters_enabled(&self) -> bool {
        self.config.is_some()
    }

    /// Since 0.12.198 (`contracts/capacity-admission.md`, "While the gate is closed"): whether the
    /// last capacity sample closes the gate new business is admitted by, as a policy evaluation
    /// reads it. It samples and records nothing. A sample that closes or opens the gate is recorded
    /// at once and wakes the policy driver ([`Self::record_capacity_sample`]), so no evaluation
    /// stands on an answer that has changed. A monitor without a capacity owner closes nothing
    /// here: the admission says that it has none.
    pub(crate) fn capacity_gate_closed(&self) -> RuntimeHostResult<bool> {
        self.capacity
            .as_ref()
            .map_or(Ok(false), |capacity| capacity.projection.closed())
    }

    /// Since 0.12.205 (`contracts/capacity-admission.md`, "How much is stored and how long the disk
    /// lasts"): the volume the state root lies on, as the last capacity sample read it; `None`
    /// without a sample, and for one that did not say which volume that is. It samples and records
    /// nothing.
    pub(crate) fn state_volume(&self) -> RuntimeHostResult<Option<StateVolume>> {
        let Some(capacity) = self.capacity.as_ref() else {
            return Ok(None);
        };
        let committed = capacity
            .projection
            .committed
            .lock()
            .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))?;
        Ok(committed.as_ref().and_then(|committed| {
            committed
                .sample
                .volumes
                .iter()
                .find(|volume| volume.purposes.contains(&CapacityPurpose::State))
                .map(|volume| StateVolume {
                    free_bytes: volume.available_bytes,
                    holds_artifacts: volume.purposes.contains(&CapacityPurpose::Artifact),
                })
        }))
    }

    /// Since 0.12.198: the closings (`capacity_gate_closed`) and openings (`capacity_gate_opened`)
    /// of the gate the samples found since the last call, in order, for the host to record
    /// (`HostShared::record_capacity_gate`): one for each change, none while the gate stays as it
    /// is.
    pub(crate) fn take_capacity_gate_changes(&mut self) -> Vec<Outcome> {
        self.capacity
            .as_mut()
            .map(|capacity| std::mem::take(&mut capacity.gate_changes))
            .unwrap_or_default()
    }

    pub(crate) fn admit_capacity(
        &mut self,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
    ) -> RuntimeHostResult<CapacityDecision> {
        let capacity = self
            .capacity
            .as_ref()
            .ok_or_else(|| failure(SharedCode::CapacityOwnerMissing))?;
        let projection = Arc::clone(&capacity.projection);
        // #411 A34: a stale fact is re-sampled once, under this monitor's lock.
        let decision = decide_resampled(
            || projection.decide(None, 0),
            || self.resample_capacity(ledger, events),
        )?;
        if !decision.admission_result.allows() {
            let mut error = RuntimeHostError::request(
                SharedCode::CapacityAdmissionRefused,
                HostLocation::AdmitNewBusiness,
                RuntimeErrorCode::InvalidRequest,
            );
            error.lifecycle.capacity = Some(decision);
            return Err(error);
        }
        Ok(decision)
    }

    pub(crate) fn sample_and_record_capacity(
        &mut self,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
    ) -> RuntimeHostResult<()> {
        self.record_capacity_sample(ledger, events, false)
    }

    /// #411 A34: an admission's re-sample of a stale fact: the periodic sampler's own commit
    /// (same sample, validation, `perf.summary` and transitions), its summary recorded at once,
    /// so the admission's fact reference names the sample it decides on.
    pub(crate) fn resample_capacity(
        &mut self,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
    ) -> RuntimeHostResult<()> {
        self.record_capacity_sample(ledger, events, true)
    }

    fn record_capacity_sample(
        &mut self,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
        record_now: bool,
    ) -> RuntimeHostResult<()> {
        let Some(capacity) = self.capacity.as_mut() else {
            return Ok(());
        };
        let wakes = Arc::clone(&capacity.policy_wakes);
        let now = capacity.projection.clock.sample()?;
        let targets = capacity
            .projection
            .targets
            .iter()
            .map(|(_, target)| target.clone())
            .collect::<Vec<_>>();
        let samples = match self.sampler.as_mut() {
            Some(sampler) => sampler.sample_capacity(&targets),
            None => sample_capacity(&targets),
        };
        let volumes = samples
            .into_iter()
            .map(|sample| {
                let (available_bytes, state, cause) = match sample.available_bytes {
                    Ok(bytes) => (
                        Some(bytes),
                        if bytes < capacity.thresholds.hard_bytes {
                            CapacityState::HardPressure
                        } else if bytes < capacity.thresholds.soft_bytes {
                            CapacityState::SoftPressure
                        } else {
                            CapacityState::Sufficient
                        },
                        None,
                    ),
                    Err(error) => (None, CapacityState::Unknown, Some(capacity_cause(&error))),
                };
                let purposes = sample
                    .targets
                    .into_iter()
                    .map(|index| {
                        capacity
                            .projection
                            .targets
                            .get(index)
                            .map(|(purpose, _)| *purpose)
                            .ok_or_else(|| failure(HostCode::InvalidCapacitySampleTarget))
                    })
                    .collect::<RuntimeHostResult<Vec<_>>>()?;
                Ok(CapacityVolumeSample {
                    volume_id: sample.volume_id,
                    purposes,
                    available_bytes,
                    state,
                    cause,
                })
            })
            .collect::<RuntimeHostResult<Vec<_>>>()?;
        let sample = PerformanceCapacitySample {
            owner_epoch: capacity.projection.owner_epoch,
            observed_at_unix_ms: now.unix_ms,
            observed_at_monotonic_ms: now.monotonic_ms,
            freshness_ms: capacity.interval.as_millis() as u64 * 2,
            thresholds: capacity.thresholds,
            volumes,
        };
        sample
            .validate()
            .map_err(|_| failure(SharedCode::InvalidCapacitySample))?;
        let unknown = sample
            .volumes
            .iter()
            .any(|volume| volume.state == CapacityState::Unknown);
        let pressure = sample.volumes.iter().any(|volume| {
            matches!(
                volume.state,
                CapacityState::SoftPressure | CapacityState::HardPressure
            )
        });
        let severity = if sample
            .volumes
            .iter()
            .any(|volume| volume.state == CapacityState::HardPressure)
        {
            EventSeverity::Error
        } else if unknown || pressure {
            EventSeverity::Warning
        } else {
            EventSeverity::Info
        };
        if !record_now && !self.summary_due(now.unix_ms, Some(&sample))? {
            // Freshness follows the live sample; the reference stays on the last recorded fact.
            let capacity = self
                .capacity
                .as_mut()
                .ok_or_else(|| failure(SharedCode::CapacityOwnerMissing))?;
            capacity.projection.refresh(sample.clone())?;
            return capacity.record_transitions(&sample, now, ledger, events);
        }
        // #503 CYC-2 (register §1.528, ruling 3): whether this summary changes what the disk gate
        // decides on, against the last summary recorded; only then does it wake the policy driver.
        let gate_changed = self
            .capacity
            .as_ref()
            .and_then(|owner| owner.recorded.as_ref())
            .is_none_or(|recorded| disk_gate_changed(recorded, &sample));
        let mut tick = PerformanceTick {
            events: Vec::new(),
            stop_sampling: false,
        };
        let event = self
            .summary(now.unix_ms, Some(sample.clone()))
            .and_then(|summary| {
                tick.events
                    .push(PerformanceSemanticEvent::Summary(Box::new(summary)));
                self.attach_ledger_sample(&mut tick, ledger)
            })
            .and_then(|()| match tick.events.as_slice() {
                [PerformanceSemanticEvent::Summary(summary)] => append(
                    ledger,
                    events,
                    &wakes,
                    severity,
                    PerformancePayloadDraft::summary(summary.as_ref().clone(), AuditInput::new()),
                ),
                _ => Err(failure(HostCode::CapacitySummaryMissing)),
            });
        let capacity = self
            .capacity
            .as_mut()
            .ok_or_else(|| failure(SharedCode::CapacityOwnerMissing))?;
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                capacity.recorded = None;
                *capacity
                    .projection
                    .committed
                    .lock()
                    .map_err(|_| failure(HostCode::CapacityProjectionPoisoned))? = None;
                // A summary the contract rejects degrades the monitor instead of ending the
                // runtime; the cleared fact above is the existing failed-append disposition.
                if !is_sanitization_failure(&error) || self.config.is_none() {
                    return Err(error);
                }
                let rejected = rejected_event_outcome(&error, EventType::PerformanceSummary);
                capacity.note_gate(Err(&rejected), now);
                return self.degrade_for_rejected_summary(
                    now.unix_ms,
                    rejected,
                    ledger,
                    events,
                    &wakes,
                );
            }
        };
        capacity.projection.commit(sample.clone(), &event)?;
        if gate_changed {
            wakes.raise_change(event.event_type(), PolicyTrigger::ResourcesChanged);
        }
        capacity.recorded = Some(sample.clone());
        self.last_summary_unix_ms = Some(now.unix_ms);
        capacity.record_transitions(&sample, now, ledger, events)?;
        capacity.note_gate(Ok(&sample), now);
        if self.config.is_some() {
            for summary in &tick.events {
                self.record_event_reference(summary, *event.event_id())?;
            }
        }
        Ok(())
    }

    /// The dropped summary is visible as `perf.monitor_degraded` whose outcome is
    /// `performance_event_rejected` with `perf.summary`, caused by the contract's sanitization
    /// outcome; a degraded event that fails itself is fatal as before.
    fn degrade_for_rejected_summary(
        &mut self,
        observed_at_unix_ms: u64,
        rejected: Outcome,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
        wakes: &PolicyWakeSignal,
    ) -> RuntimeHostResult<()> {
        let tick = self.record_monitor_failure(observed_at_unix_ms, rejected, None)?;
        for event in &tick.events {
            let persisted = append(ledger, events, wakes, event.severity(), event.payload())?;
            self.record_event_reference(event, *persisted.event_id())?;
        }
        Ok(())
    }
}

const MATERIAL_CAPACITY_BYTES: u64 = 1024 * 1024 * 1024;

/// Material-change summaries are recorded at most this often (measured from the last recorded
/// summary); a capacity state change bypasses the floor. Not configurable.
pub(super) const MATERIAL_SUMMARY_MIN_INTERVAL: Duration = Duration::from_secs(10);

/// #503 CYC-2 (register §1.528, ruling 3): whether what the disk gate decides on
/// (`CapacityProjection::decide`) differs between the last recorded fact and `live`: a volume
/// (identity plus purposes) came or went, or its state (sufficient, soft or hard pressure,
/// unknown) changed. Free bytes that move within a state change nothing the gate decides.
pub(super) fn disk_gate_changed(
    recorded: &PerformanceCapacitySample,
    live: &PerformanceCapacitySample,
) -> bool {
    recorded.volumes.len() != live.volumes.len()
        || recorded
            .volumes
            .iter()
            .zip(&live.volumes)
            .any(|(before, after)| {
                before.volume_id != after.volume_id
                    || before.purposes != after.purposes
                    || before.state != after.state
            })
}

/// Whether `sample` closes the gate new business is admitted by: a volume under hard pressure, or
/// one whose free space is unknown. It is what `CapacityProjection::decide` refuses new business
/// for by the sample itself, its age and its volumes' bindings aside. Two samples that differ in it
/// differ in a volume or its state, so [`disk_gate_changed`] tells them apart too.
pub(super) fn gate_closed(sample: &PerformanceCapacitySample) -> bool {
    sample.volumes.iter().any(closes_gate)
}

/// Whether `volume` alone closes the gate.
fn closes_gate(volume: &CapacityVolumeSample) -> bool {
    matches!(
        volume.state,
        CapacityState::HardPressure | CapacityState::Unknown
    )
}

/// Since 0.12.198: `capacity_gate_closed` for the sample `seen` that closes the gate: the hard line
/// `hard_bytes` (`limit_bytes`), what the volume that closes it is used for (`capacity_purposes`: of
/// several, the one with the least free space, before one whose free space is unknown), its free
/// bytes and how many volumes close it. One whose free space is unknown is caused by
/// `capacity_sample_unavailable`, and a sample the ledger's contract refused, which leaves no volume
/// to name, by that refusal.
fn gate_closed_outcome(
    hard_bytes: u64,
    seen: Result<&PerformanceCapacitySample, &Outcome>,
) -> Outcome {
    let outcome = Outcome::new(HostCode::CapacityGateClosed)
        .operation(HostLocation::SamplePerformance)
        .limit_bytes(hard_bytes);
    let sample = match seen {
        Ok(sample) => sample,
        Err(refused) => return outcome.caused_by(refused.clone()),
    };
    let closing = sample
        .volumes
        .iter()
        .filter(|volume| closes_gate(volume))
        .collect::<Vec<_>>();
    let Some(volume) = closing
        .iter()
        .min_by_key(|volume| (volume.available_bytes.is_none(), volume.available_bytes))
    else {
        return outcome;
    };
    let outcome = outcome
        .capacity_purposes(volume.purposes.iter().copied())
        .count(closing.len());
    match volume.available_bytes {
        Some(free) => outcome.free_bytes(free),
        None => outcome.caused_by(Outcome::new(HostCode::CapacitySampleUnavailable)),
    }
}

/// A volume (identity plus purposes) whose state (sufficient, soft or hard pressure, unknown)
/// differs from the last recorded fact.
pub(super) fn state_change(
    recorded: &PerformanceCapacitySample,
    live: &PerformanceCapacitySample,
) -> bool {
    live.volumes.iter().any(|volume| {
        recorded.volumes.iter().any(|previous| {
            previous.volume_id == volume.volume_id
                && previous.purposes == volume.purposes
                && previous.state != volume.state
        })
    })
}

/// Against the last recorded fact: a volume (identity plus purposes) appears or disappears,
/// its state changes, its bytes go to/from unknown, or move by at least 5 % or 1 GiB.
pub(super) fn material_change(
    recorded: &PerformanceCapacitySample,
    live: &PerformanceCapacitySample,
) -> bool {
    recorded.volumes.len() != live.volumes.len()
        || live.volumes.iter().any(|volume| {
            recorded
                .volumes
                .iter()
                .find(|previous| {
                    previous.volume_id == volume.volume_id && previous.purposes == volume.purposes
                })
                .is_none_or(|previous| {
                    previous.state != volume.state
                        || match (previous.available_bytes, volume.available_bytes) {
                            (Some(before), Some(after)) => {
                                let moved = before.abs_diff(after);
                                moved > 0
                                    && (moved >= MATERIAL_CAPACITY_BYTES
                                        || moved.saturating_mul(20) >= before)
                            }
                            (None, None) => false,
                            _ => true,
                        }
                })
        })
}

impl CapacityMonitor {
    /// Since 0.12.198: keeps the change of the gate that the sample `seen` at `now` makes, if it
    /// makes one, for the host to record: its closing, or its opening with how long it was closed
    /// (`elapsed_ms`). `Err` is a sample the ledger's contract refused, which leaves no committed
    /// sample and so a closed gate.
    fn note_gate(
        &mut self,
        seen: Result<&PerformanceCapacitySample, &Outcome>,
        now: RuntimeClockSample,
    ) {
        let closed = match seen {
            Ok(sample) => gate_closed(sample),
            Err(_) => true,
        };
        match (self.closed_since_monotonic_ms, closed) {
            (None, true) => {
                self.closed_since_monotonic_ms = Some(now.monotonic_ms);
                self.gate_changes
                    .push(gate_closed_outcome(self.thresholds.hard_bytes, seen));
            }
            (Some(since), false) => {
                self.closed_since_monotonic_ms = None;
                self.gate_changes.push(
                    Outcome::new(HostCode::CapacityGateOpened)
                        .operation(HostLocation::SamplePerformance)
                        .elapsed_ms(now.monotonic_ms.saturating_sub(since))
                        .limit_bytes(self.thresholds.hard_bytes),
                );
            }
            (None, false) | (Some(_), true) => {}
        }
    }

    fn record_transitions(
        &mut self,
        sample: &PerformanceCapacitySample,
        now: RuntimeClockSample,
        ledger: &GlobalLedger,
        events: &RuntimeEvents,
    ) -> RuntimeHostResult<()> {
        let unknown = sample
            .volumes
            .iter()
            .any(|volume| volume.state == CapacityState::Unknown);
        if unknown {
            self.consecutive_failures = self.consecutive_failures.saturating_add(1);
            if matches!(self.consecutive_failures, 1 | 3) {
                append(
                    ledger,
                    events,
                    &self.policy_wakes,
                    if self.consecutive_failures == 3 {
                        EventSeverity::Error
                    } else {
                        EventSeverity::Warning
                    },
                    PerformancePayloadDraft::monitor_degraded(
                        PerformanceMonitorStateEventData {
                            observed_at_unix_ms: now.unix_ms,
                            health: PerformanceMonitorHealth::Degraded,
                            outcome: Some(Outcome::new(HostCode::CapacitySampleUnavailable)),
                            consecutive_failures: self.consecutive_failures,
                            terminal: false,
                            unavailable_metrics: vec![PerformanceMetric::DiskCapacity],
                        },
                        AuditInput::new(),
                    ),
                )?;
            }
            return Ok(());
        }
        if self.consecutive_failures > 0 {
            append(
                ledger,
                events,
                &self.policy_wakes,
                EventSeverity::Info,
                PerformancePayloadDraft::monitor_recovered(
                    PerformanceMonitorStateEventData {
                        observed_at_unix_ms: now.unix_ms,
                        health: PerformanceMonitorHealth::Healthy,
                        outcome: None,
                        consecutive_failures: 0,
                        terminal: false,
                        unavailable_metrics: Vec::new(),
                    },
                    AuditInput::new(),
                ),
            )?;
            self.consecutive_failures = 0;
        }
        let free = sample
            .volumes
            .iter()
            .filter_map(|volume| volume.available_bytes)
            .min()
            .ok_or_else(|| failure(SharedCode::InvalidCapacitySample))?;
        if free < self.thresholds.soft_bytes {
            let peak_free = self
                .pressure
                .as_ref()
                .map_or(free, |pressure| match &pressure.peak {
                    PerformancePressureValue::DiskCapacity {
                        available_bytes, ..
                    } => free.min(*available_bytes),
                    _ => free,
                });
            let severity = if peak_free < self.thresholds.hard_bytes {
                PerformancePressureSeverity::High
            } else {
                PerformancePressureSeverity::Elevated
            };
            let started = self.pressure.is_none();
            let record = PerformancePressureRecord {
                kind: PerformancePressureKind::DiskCapacity,
                severity,
                started_at_unix_ms: self.pressure.as_ref().map_or(now.unix_ms, |pressure| {
                    pressure.started_at_unix_ms.min(now.unix_ms)
                }),
                last_observed_at_unix_ms: now.unix_ms,
                peak: PerformancePressureValue::DiskCapacity {
                    available_bytes: peak_free,
                    thresholds: self.thresholds,
                },
            };
            if started {
                append(
                    ledger,
                    events,
                    &self.policy_wakes,
                    if free < self.thresholds.hard_bytes {
                        EventSeverity::Error
                    } else {
                        EventSeverity::Warning
                    },
                    PerformancePayloadDraft::pressure_started(
                        PerformancePressureEventData {
                            observed_at_unix_ms: now.unix_ms,
                            pressure: record.clone(),
                        },
                        AuditInput::new(),
                    ),
                )?;
            }
            self.pressure = Some(record);
        } else if let Some(mut record) = self.pressure.take() {
            record.started_at_unix_ms = record.started_at_unix_ms.min(now.unix_ms);
            record.last_observed_at_unix_ms = now.unix_ms;
            append(
                ledger,
                events,
                &self.policy_wakes,
                EventSeverity::Info,
                PerformancePayloadDraft::pressure_ended(
                    PerformancePressureEventData {
                        observed_at_unix_ms: now.unix_ms,
                        pressure: record,
                    },
                    AuditInput::new(),
                ),
            )?;
        }
        Ok(())
    }
}

fn append(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    wakes: &PolicyWakeSignal,
    severity: EventSeverity,
    payload: PerformancePayloadDraft,
) -> RuntimeHostResult<PersistedEvent> {
    let draft = events.draft(
        severity,
        EventSource::Runtime,
        OriginModule::PerformanceMonitor,
        EventActor::Runtime,
        events.system_links()?,
        payload,
    )?;
    let event = ledger.append(events.sanitize(draft)?).map_err(|error| {
        let mut result = RuntimeHostError::relayed_fatal(
            error.code(),
            error.operation(),
            RuntimeErrorCode::LedgerFailure,
        );
        if let Some(detail) = error.detail() {
            result = result.with_native_failure_detail(bounded_native(detail));
        }
        result
    })?;
    // Workflow #383 AO-7: a committed performance or capacity record wakes the policy driver.
    wakes.raise(event.event_type());
    Ok(event)
}

fn failure(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        code,
        ContractLocation::SampleCapacity,
        RuntimeErrorCode::RuntimeHalted,
    )
}

fn native_failure(code: impl Into<Code>, error: std::io::Error) -> RuntimeHostError {
    let mut result = failure(code);
    result.lifecycle.raw_os_error = error.raw_os_error();
    result.with_native_failure_detail(bounded_native(&error.to_string()))
}

/// Why a volume's free space is unknown (ledger revision 3): the failed OS query as a
/// `foreign_os_error` with its native text (and the OS error number, when it gave one) and the
/// probe's operation.
fn capacity_cause(error: &actingcommand_host_metrics::CapacityUnavailable) -> Outcome {
    let native = bounded_native(&error.detail);
    let outcome = match error.raw_os_error {
        Some(os_error) => native.os_outcome(os_error),
        None => {
            let outcome = Outcome::new(ContractCode::ForeignOsError)
                .raw_source(RawSource::Os)
                .raw_text(native.text())
                .raw_text_sensitivity(actingcommand_contract::Sensitivity::Sensitive);
            if native.truncated() {
                outcome.raw_text_truncated(true)
            } else {
                outcome
            }
        }
    };
    outcome.operation(error.operation)
}

fn bounded_native(detail: &str) -> LifecycleNativeDetail {
    let mut end = detail.len().min(1024);
    while !detail.is_char_boundary(end) {
        end -= 1;
    }
    LifecycleNativeDetail::new(&detail[..end], end < detail.len())
}
