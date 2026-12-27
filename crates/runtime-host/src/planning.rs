// SPDX-License-Identifier: AGPL-3.0-only

//! Ledger evidence adapter for predictive maintenance assessments.

use crate::codes::HostCode;
use crate::{RuntimeHostError, RuntimeHostResult};
use actingcommand_contract::codes::ContractLocation;
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    EventPayload, EventQuery, FactPayload, FactScope, PolicyPayload, RuntimeErrorCode,
};
use actingcommand_ledger::{GlobalLedger, GlobalLedgerError};
use actingcommand_policy::{
    ConfidenceEvidence, DurationEvidence, MAX_MAINTENANCE_SAMPLES, MaintenanceEvidence,
    MaintenanceTrendPolicy,
};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaintenanceLedgerQuery {
    instance_id: String,
    task_id: String,
    fact_scope: FactScope,
    fact_key: String,
    as_of_ledger_position: u64,
    as_of_unix_ms: u64,
    trend_policy: MaintenanceTrendPolicy,
}

impl MaintenanceLedgerQuery {
    pub fn new(
        instance_id: impl Into<String>,
        task_id: impl Into<String>,
        fact_scope: FactScope,
        fact_key: impl Into<String>,
        as_of_ledger_position: u64,
        as_of_unix_ms: u64,
        trend_policy: MaintenanceTrendPolicy,
    ) -> RuntimeHostResult<Self> {
        let query = Self {
            instance_id: instance_id.into(),
            task_id: task_id.into(),
            fact_scope,
            fact_key: fact_key.into(),
            as_of_ledger_position,
            as_of_unix_ms,
            trend_policy,
        };
        query.validate()?;
        Ok(query)
    }

    pub(crate) fn validate(&self) -> RuntimeHostResult<()> {
        if self.instance_id.is_empty()
            || self.task_id.is_empty()
            || self.fact_key.is_empty()
            || self.instance_id.len() > 512
            || self.task_id.len() > 512
            || self.fact_key.len() > 512
            || self
                .instance_id
                .chars()
                .chain(self.task_id.chars())
                .chain(self.fact_key.chars())
                .any(char::is_control)
            || self.as_of_ledger_position == 0
            || self.as_of_unix_ms == 0
            || self.fact_scope.validate().is_err()
            || matches!(
                &self.fact_scope,
                FactScope::Instance { instance_id } if instance_id != &self.instance_id
            )
            || self.trend_policy.validate().is_err()
        {
            return Err(request(HostCode::MaintenanceLedgerQueryInvalid));
        }
        Ok(())
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn task_id(&self) -> &str {
        &self.task_id
    }

    pub fn fact_scope(&self) -> &FactScope {
        &self.fact_scope
    }

    pub fn fact_key(&self) -> &str {
        &self.fact_key
    }

    pub const fn as_of_ledger_position(&self) -> u64 {
        self.as_of_ledger_position
    }

    pub const fn as_of_unix_ms(&self) -> u64 {
        self.as_of_unix_ms
    }

    pub const fn trend_policy(&self) -> MaintenanceTrendPolicy {
        self.trend_policy
    }

    pub fn subject_id(&self) -> String {
        let (scope_kind, scope_id) = match &self.fact_scope {
            FactScope::Instance { instance_id } => ("instance", instance_id.as_str()),
            FactScope::Server { server_id } => ("server", server_id.as_str()),
            FactScope::Game { game_id } => ("game", game_id.as_str()),
        };
        let mut hasher = Sha256::new();
        hasher.update(b"actingcommand-maintenance-subject-v1");
        for part in [
            self.instance_id.as_str(),
            self.task_id.as_str(),
            scope_kind,
            scope_id,
            self.fact_key.as_str(),
        ] {
            hasher.update((part.len() as u64).to_be_bytes());
            hasher.update(part.as_bytes());
        }
        format!("maintenance:{:x}", hasher.finalize())
    }
}

pub(crate) fn collect_maintenance_evidence(
    ledger: &GlobalLedger,
    query: &MaintenanceLedgerQuery,
) -> RuntimeHostResult<MaintenanceEvidence> {
    query.validate()?;
    let latest_ledger_position = ledger
        .latest_sequence()
        .map_err(|error| read_error(&error, HostCode::MaintenanceLedgerPositionQueryFailed))?;
    if query.as_of_ledger_position() > latest_ledger_position {
        return Err(request(HostCode::MaintenanceLedgerPositionInvalid));
    }
    let window_start = query
        .as_of_unix_ms
        .saturating_sub(query.trend_policy.lookback_ms);
    // LN-5 (#422, LEAN-L §3.3): the history is read from the store page by page.
    let events = crate::recovery_read::read_pages(
        ledger,
        &EventQuery {
            to_sequence: Some(query.as_of_ledger_position()),
            ..EventQuery::default()
        },
        query.as_of_ledger_position(),
        ledger.history_page_events(),
    )
    .map_err(|error| read_error(&error, HostCode::MaintenanceLedgerQueryFailed))?;
    let mut durations = Vec::new();
    // Each confidence sample keeps the source snapshot it was published under, so that a
    // persisted invalidation of that snapshot removes it (Workflow #317 item G).
    let mut confidences = Vec::<(String, ConfidenceEvidence)>::new();
    for event in events {
        match event.payload() {
            EventPayload::Policy(PolicyPayload::ExecutionRecorded(payload))
                if payload.instance_id() == query.instance_id()
                    && payload.task_id() == query.task_id()
                    && payload.observed_at_unix_ms() >= window_start
                    && payload.observed_at_unix_ms() <= query.as_of_unix_ms() =>
            {
                let duration_ms = match payload.policy_result() {
                    actingcommand_contract::PolicyExecutionOutcome::Succeeded { runtime_ms } => {
                        *runtime_ms
                    }
                    actingcommand_contract::PolicyExecutionOutcome::Failed { failure } => {
                        failure.runtime_ms
                    }
                    // Workflow #429 R-6b (register §1.314): a stopped run's time is cut short by
                    // a person, no duration of its task: it adds no sample, as it adds no
                    // run-duration sample.
                    actingcommand_contract::PolicyExecutionOutcome::Stopped { .. } => continue,
                };
                durations.push(DurationEvidence {
                    ledger_sequence: event.sequence(),
                    observed_at_unix_ms: payload.observed_at_unix_ms(),
                    duration_ms,
                });
                if durations.len() > MAX_MAINTENANCE_SAMPLES {
                    return Err(request(HostCode::MaintenanceEvidenceCapacityExceeded));
                }
            }
            EventPayload::Fact(FactPayload::Published(payload)) => {
                for record in payload.records().filter(|record| {
                    &record.scope == query.fact_scope()
                        && record.key == query.fact_key()
                        && record.observed_at_unix_ms >= window_start
                        && record.observed_at_unix_ms <= query.as_of_unix_ms
                }) {
                    confidences.push((
                        record.source_snapshot_id.clone(),
                        ConfidenceEvidence {
                            ledger_sequence: event.sequence(),
                            observed_at_unix_ms: record.observed_at_unix_ms,
                            confidence_milli: record.confidence_milli,
                        },
                    ));
                    if confidences.len() > MAX_MAINTENANCE_SAMPLES {
                        return Err(request(HostCode::MaintenanceEvidenceCapacityExceeded));
                    }
                }
            }
            // The fact store's rule: an invalidated (scope, key, source snapshot) is no
            // longer active, so its samples leave the trend.
            EventPayload::Fact(FactPayload::Invalidated(payload)) => {
                let invalidation = payload.invalidation();
                if &invalidation.scope == query.fact_scope() && invalidation.key == query.fact_key()
                {
                    confidences.retain(|(source_snapshot_id, _)| {
                        *source_snapshot_id != invalidation.source_snapshot_id
                    });
                }
            }
            _ => {}
        }
    }
    Ok(MaintenanceEvidence {
        subject_id: query.subject_id(),
        as_of_ledger_position: query.as_of_ledger_position,
        as_of_unix_ms: query.as_of_unix_ms,
        durations,
        confidences: confidences
            .into_iter()
            .map(|(_, confidence)| confidence)
            .collect(),
    })
}

/// Incident 12-27: a failed read of the evidence. A read the writer did not answer in time, or
/// stopped at its budget, fails only the assessment that asked, with the ledger's code; any other
/// failure stays the fatal `code`, with the ledger's own failure as its cause.
fn read_error(error: &GlobalLedgerError, code: HostCode) -> RuntimeHostError {
    crate::host::tolerant_ledger_read_error(
        error,
        ContractLocation::AssessPredictiveMaintenance,
        || fatal(code),
    )
}

fn request(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::request(
        code,
        ContractLocation::AssessPredictiveMaintenance,
        RuntimeErrorCode::InvalidRequest,
    )
}

fn fatal(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        code,
        ContractLocation::AssessPredictiveMaintenance,
        RuntimeErrorCode::RuntimeHalted,
    )
}
