// SPDX-License-Identifier: AGPL-3.0-only

//! Host wiring for the Runtime's own fact store (Workflow #313).
//!
//! Every change is appended to the `GlobalLedger` before it enters the
//! memory-only store, under the same write gate as the instance fact store.
//! Nothing here reads a file: durability is the per-record event, and the
//! periodic snapshot set only shortens replay.

use super::facts::{BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX, DEVICE_LINK_UNBOUND};
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::policy_host::PolicySettlement;
use actingcommand_contract::codes::SharedCode;
use actingcommand_contract::outcome::{Code, CodeStr, Location, Outcome};
use actingcommand_contract::{
    BackendObservationStatus, BackendOpenEntry, BackendOpenReport, DeviceSelfCheck,
    DeviceSelfCheckCapture, DeviceSelfCheckEntry, DeviceSelfCheckFailure, DeviceSelfCheckStatus,
    DeviceSelfCheckTouch, FactValue, MAX_RUNTIME_FACT_KEY_BYTES, MAX_RUNTIME_FACT_SNAPSHOT_BYTES,
    newest_complete_runtime_fact_snapshot_set,
};

/// First sequence window of the backward snapshot search at startup (the tail sequence
/// itself); each further window doubles (the Workflow #317 rf1 read-face precedent).
const RUNTIME_FACT_SNAPSHOT_SEARCH_WINDOW: u64 = 1;
/// Snapshot events per page inside one window: each part may carry 512 KiB.
const RUNTIME_FACT_SNAPSHOT_PAGE_EVENTS: usize = 16;

/// Key families that stop describing the device once a new owner epoch starts.
const TAKEOVER_INVALIDATED_FAMILIES: [&str; 3] = ["device.", "backend.", "application."];

/// Self-check fact keys are `backend.selfcheck.<entry>.<suffix>` (Workflow #317 slice sc1),
/// `<entry>` being `input`, `capture` or `nemu`.
const BACKEND_SELFCHECK_PREFIX: &str = "backend.selfcheck.";
const BACKEND_SELFCHECK_STATUS_SUFFIX: &str = "status";
const BACKEND_SELFCHECK_GENERATION_SUFFIX: &str = "generation";
const BACKEND_SELFCHECK_SELECTED_SUFFIX: &str = "selected";
const BACKEND_SELFCHECK_CHECKED_AT_SUFFIX: &str = "checked_at_unix_ms";
/// `backend_selfcheck:<cause>` of an availability withdrawal no recorded open caused: startup
/// before the preparation phase, an invalidation, or a failed preparation step (Workflow #317
/// sc3).
const BACKEND_SELFCHECK_UNCHECKED_CAUSE: &str = "unchecked";

/// The admitted package's `control.json` `game` / `server` declarations, copied verbatim.
pub(super) const TASK_GAME_FACT_KEY: &str = "task.game";
pub(super) const TASK_SERVER_FACT_KEY: &str = "task.server";
/// The page label the last contained-task recognition matched.
pub(super) const TASK_PAGE_FACT_KEY: &str = "task.page";

/// Single keys outside [`TAKEOVER_INVALIDATED_FAMILIES`] that a takeover also drops.
const TAKEOVER_INVALIDATED_KEYS: [&str; 1] = [TASK_PAGE_FACT_KEY];

/// Whether the instance fact `key` describes the device: a takeover drops it, and so does (since 0.12.201)
/// a change of the instance to another kind of device.
fn describes_the_device(key: &str) -> bool {
    TAKEOVER_INVALIDATED_FAMILIES
        .iter()
        .any(|family| key.starts_with(family))
        || TAKEOVER_INVALIDATED_KEYS.contains(&key)
}

/// Settlement fact keys are `task.<catalog_task_id>.<suffix>` (Workflow #308 slice 5b).
const TASK_LAST_DURATION_SUFFIX: &str = "last_duration_ms";
const TASK_LAST_OUTCOME_SUFFIX: &str = "last_outcome";
const TASK_FAILURE_STREAK_SUFFIX: &str = "failure_streak";
const TASK_COMPLETED_AT_SUFFIX: &str = "completed_at_unix_ms";
const TASK_SETTLEMENT_SUFFIXES: [&str; 4] = [
    TASK_LAST_DURATION_SUFFIX,
    TASK_LAST_OUTCOME_SUFFIX,
    TASK_FAILURE_STREAK_SUFFIX,
    TASK_COMPLETED_AT_SUFFIX,
];

fn task_settlement_fact_key(task_id: &str, suffix: &str) -> String {
    format!("task.{task_id}.{suffix}")
}

/// ISO-START-1 (#419): a refusal of one pair's settlement facts, the key of the record it
/// concerns and the failure.
struct RefusedSettlementFact {
    key: String,
    refusal: RuntimeHostError,
}

/// The four settlement fact records of one pair (Workflow #308 slice 5b), in their write order:
/// in the instance scope of `instance_id`, source `policy`, no lifetime, observed at the
/// settlement time. A value that does not fit an integer fact refuses all four
/// (`policy_settlement_fact_overflow`, fatal), with the key it concerns.
fn settlement_fact_records(
    settlement: &PolicySettlement,
    instance_id: InstanceId,
) -> Result<Vec<RuntimeFactRecord>, RefusedSettlementFact> {
    let key_of = |suffix: &str| task_settlement_fact_key(&settlement.catalog_task_id, suffix);
    let integer = |suffix: &str, value: u64| {
        i64::try_from(value)
            .map(FactValue::Integer)
            .map_err(|_| RefusedSettlementFact {
                key: key_of(suffix),
                refusal: RuntimeHostError::fatal(
                    HostCode::PolicySettlementFactOverflow,
                    HostLocation::RecordPolicySettlementFacts,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            })
    };
    let values = [
        (
            TASK_LAST_DURATION_SUFFIX,
            integer(TASK_LAST_DURATION_SUFFIX, settlement.duration_ms)?,
        ),
        (
            TASK_LAST_OUTCOME_SUFFIX,
            FactValue::String(
                if settlement.succeeded {
                    "succeeded"
                } else {
                    "failed"
                }
                .to_owned(),
            ),
        ),
        (
            TASK_FAILURE_STREAK_SUFFIX,
            integer(TASK_FAILURE_STREAK_SUFFIX, settlement.failure_streak)?,
        ),
        (
            TASK_COMPLETED_AT_SUFFIX,
            integer(TASK_COMPLETED_AT_SUFFIX, settlement.completed_at_unix_ms)?,
        ),
    ];
    Ok(values
        .into_iter()
        .map(|(suffix, value)| RuntimeFactRecord {
            scope: RuntimeFactScope::Instance { instance_id },
            key: key_of(suffix),
            value,
            observed_at_unix_ms: settlement.completed_at_unix_ms,
            source: OriginModule::Policy,
            ttl_ms: None,
        })
        .collect())
}

/// ISO-START-1 (#419), test builds only: what the next start on this thread adds to its
/// settlement-fact step (`HostShared::record_policy_settlement_facts_on_start`).
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct StartSettlementFactsForTest {
    /// Settlements of pairs with no dispatch in the ledger, written after the recovered ones.
    pub(crate) settlements: Vec<PolicySettlement>,
    /// The step's first write fails as an append the ledger cannot make (`ledger_failure`).
    pub(crate) store_fails: bool,
}

#[cfg(test)]
pub(crate) type StartSettlementFactsHook = std::cell::RefCell<Option<StartSettlementFactsForTest>>;

#[cfg(test)]
thread_local! {
    /// ISO-START-1 (#419), test builds only: taken by the next start on this thread.
    pub(crate) static START_SETTLEMENT_FACTS_FOR_TEST: StartSettlementFactsHook =
        const { std::cell::RefCell::new(None) };
}

/// Test builds only: `settlements` followed by those of [`START_SETTLEMENT_FACTS_FOR_TEST`],
/// and whether the step's first write fails.
#[cfg(test)]
fn start_settlement_facts_for_test(
    mut settlements: Vec<PolicySettlement>,
) -> (Vec<PolicySettlement>, bool) {
    match START_SETTLEMENT_FACTS_FOR_TEST.with(|hook| hook.borrow_mut().take()) {
        Some(hook) => {
            settlements.extend(hook.settlements);
            (settlements, hook.store_fails)
        }
        None => (settlements, false),
    }
}

/// ISO-START-1 (#419), tests: the Runtime's fact store written and read as its producers and
/// its readers do.
#[cfg(test)]
impl RuntimeHost {
    /// `record` written through the host's one writer ([`HostShared::record_runtime_fact`]).
    pub(crate) fn record_runtime_fact_for_test(
        &self,
        record: RuntimeFactRecord,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::RecordRuntimeFactForTest)?
            .record_runtime_fact(record)
            .map(|_| ())
    }

    /// The record the store holds for `key` in `scope`, if any.
    pub(crate) fn runtime_fact_for_test(
        &self,
        scope: &RuntimeFactScope,
        key: &str,
    ) -> RuntimeHostResult<Option<RuntimeFactRecord>> {
        let read = crate::codes::test_spellings::TestLocation::ReadRuntimeFactForTest;
        Ok(lock(&self.shared_ref(read)?.runtime_facts, read)?
            .get(scope, key)
            .cloned())
    }

    /// Since 0.12.205: the record of `key` in `scope` dropped through the host's one writer
    /// ([`HostShared::invalidate_runtime_fact`]).
    pub(crate) fn invalidate_runtime_fact_for_test(
        &self,
        scope: &RuntimeFactScope,
        key: &str,
        reason: RuntimeFactInvalidationReason,
    ) -> RuntimeHostResult<()> {
        self.shared_ref(crate::codes::test_spellings::TestLocation::RecordRuntimeFactForTest)?
            .invalidate_runtime_fact(scope, key, reason)
            .map(|_| ())
    }

    /// Since 0.12.205: the records a start would rebuild from the ledger as it is committed now, were
    /// this Runtime's process gone ([`recover_runtime_fact_store`], without a takeover), and the
    /// records this Runtime holds, in that order. Both are read under the fact write gate, so no
    /// change lies between them.
    pub(crate) fn runtime_facts_rebuilt_and_held_for_test(
        &self,
    ) -> RuntimeHostResult<(Vec<RuntimeFactRecord>, Vec<RuntimeFactRecord>)> {
        let read = crate::codes::test_spellings::TestLocation::ReadRuntimeFactForTest;
        let shared = self.shared_ref(read)?;
        let _gate = lock(&shared.fact_write_gate, read)?;
        let (rebuilt, _) = recover_runtime_fact_store(
            &shared.ledger,
            &shared.events,
            shared.owner_epoch,
            false,
            0,
            shared.ledger.history_page_events(),
        )?;
        let held = lock(&shared.runtime_facts, read)?;
        Ok((
            rebuilt.records().cloned().collect(),
            held.records().cloned().collect(),
        ))
    }
}

/// `passed` when the open's `status`, its `connection` and the entry's own check
/// (`input_check`, `capture_check`, both for a Nemu pair) all passed; `failed` when any of them
/// failed; otherwise `unknown`.
fn backend_selfcheck_status(report: &BackendOpenReport) -> &'static str {
    let (check, paired_check) = match report.entry {
        BackendOpenEntry::Input => (report.input_check, None),
        BackendOpenEntry::Capture => (report.capture_check, None),
        BackendOpenEntry::NemuPair => (report.capture_check, Some(report.input_check)),
    };
    let mut observed = [report.status, report.connection, check]
        .into_iter()
        .chain(paired_check);
    if observed
        .clone()
        .any(|status| status == BackendObservationStatus::Failed)
    {
        "failed"
    } else if observed.all(|status| status == BackendObservationStatus::Passed) {
        "passed"
    } else {
        "unknown"
    }
}

/// The `device.self_check` status hint of one recorded open (Workflow #317 sc3): its entry,
/// the self-check `status`, the selected backend, the frame size (capture, nemu) and touch
/// bounds (input, nemu) the open reported, and why a failed one failed: the open itself
/// (`status` or `connection` failed), else the entry's own check.
fn device_self_check(
    instance_alias: String,
    report: &BackendOpenReport,
    status: &str,
) -> DeviceSelfCheck {
    let entry = match report.entry {
        BackendOpenEntry::Input => DeviceSelfCheckEntry::Input,
        BackendOpenEntry::Capture => DeviceSelfCheckEntry::Capture,
        BackendOpenEntry::NemuPair => DeviceSelfCheckEntry::Nemu,
    };
    let status = match status {
        "passed" => DeviceSelfCheckStatus::Passed,
        "failed" => DeviceSelfCheckStatus::Failed,
        _ => DeviceSelfCheckStatus::Unknown,
    };
    let failed = BackendObservationStatus::Failed;
    let failure_code = (status == DeviceSelfCheckStatus::Failed).then(|| {
        if report.status == failed || report.connection == failed {
            match entry {
                DeviceSelfCheckEntry::Input => DeviceSelfCheckFailure::InputBackendOpenFailed,
                DeviceSelfCheckEntry::Capture => DeviceSelfCheckFailure::CaptureBackendOpenFailed,
                DeviceSelfCheckEntry::Nemu => DeviceSelfCheckFailure::PairedBackendOpenFailed,
            }
        } else if entry != DeviceSelfCheckEntry::Input && report.capture_check == failed {
            DeviceSelfCheckFailure::CaptureCheckFailed
        } else {
            DeviceSelfCheckFailure::InputCheckFailed
        }
    });
    let positive =
        |x: i32, y: i32| (x > 0 && y > 0).then_some(DeviceSelfCheckTouch { max_x: x, max_y: y });
    DeviceSelfCheck {
        instance_alias,
        entry,
        status,
        selected: report.selected.clone(),
        capture: match (entry, report.frame_width, report.frame_height) {
            (DeviceSelfCheckEntry::Input, _, _) => None,
            (_, Some(width), Some(height)) if width > 0 && height > 0 => {
                Some(DeviceSelfCheckCapture { width, height })
            }
            _ => None,
        },
        touch: if entry == DeviceSelfCheckEntry::Capture {
            None
        } else {
            report
                .input_geometry
                .as_ref()
                .and_then(|geometry| positive(geometry.natural_max_x, geometry.natural_max_y))
                .or_else(|| {
                    report
                        .handshake
                        .as_ref()
                        .and_then(|handshake| positive(handshake.max_x, handshake.max_y))
                })
        },
        failure_code,
        generation: report.session_generation,
    }
}

/// Refuses a catalog with a task whose settlement fact keys would exceed the 128-byte runtime
/// fact key bound (`task_id_too_long_for_facts`): a task id may be at most 102 bytes. Refuses
/// one whose settlement outcome records would exceed the evaluator's 128-byte key bound
/// (`outcome_key_too_long_for_settlement`, Workflow #313 f5): every outcome key the catalog
/// references for a task may be at most 107 bytes. Both are checked when a catalog becomes
/// active, before any run of it.
pub(super) fn validate_settlement_fact_keys(
    catalog: &actingcommand_policy::CompiledCatalog,
) -> RuntimeHostResult<()> {
    for task in &catalog.catalog().tasks.tasks {
        if TASK_SETTLEMENT_SUFFIXES.iter().any(|suffix| {
            task_settlement_fact_key(&task.id, suffix).len() > MAX_RUNTIME_FACT_KEY_BYTES
        }) {
            return Err(RuntimeHostError::request(
                HostCode::TaskIdTooLongForFacts,
                HostLocation::ActivatePolicyCatalog,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_native_detail(format!(
                "task id '{}' is {} bytes; its settlement fact keys allow at most {} bytes",
                task.id,
                task.id.len(),
                MAX_RUNTIME_FACT_KEY_BYTES
                    - task_settlement_fact_key("", TASK_COMPLETED_AT_SUFFIX).len()
            )));
        }
        let outcome_keys = catalog.referenced_outcome_keys(&task.id);
        if let Some(outcome_key) = outcome_keys.iter().find(|outcome_key| {
            settlement_outcome_key(outcome_key).len() > actingcommand_policy::MAX_ID_BYTES
        }) {
            return Err(RuntimeHostError::request(
                HostCode::OutcomeKeyTooLongForSettlement,
                HostLocation::ActivatePolicyCatalog,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_native_detail(format!(
                "outcome key '{outcome_key}' of task '{}' is {} bytes; its settlement outcome keys allow at most {} bytes",
                task.id,
                outcome_key.len(),
                actingcommand_policy::MAX_ID_BYTES - settlement_outcome_key("").len()
            )));
        }
    }
    Ok(())
}

/// The longest settlement outcome key a run of `outcome_key` projects (Workflow #313 f5).
fn settlement_outcome_key(outcome_key: &str) -> String {
    format!("{outcome_key}.completed_at_unix_ms")
}

impl HostShared {
    /// Records the four `backend.selfcheck.<entry>.*` facts of one recorded backend open
    /// (Workflow #317 slice sc1), ledger-first like [`Self::record_runtime_fact`]: instance
    /// scope, source `device-proxy` (input, nemu) or `capture`, no lifetime. One clock sample is
    /// the `checked_at_unix_ms` value and each record's observation time, raised to one
    /// millisecond after the stored record of the same key when it is not later (an open in the
    /// same millisecond or after a wall-clock step back), read and written under one
    /// `fact_write_gate` hold. A newer open of the same entry therefore always replaces them;
    /// every refusal is returned. `checked_at_unix_ms` saturates at `i64::MAX` for a wall clock
    /// beyond it; the records' `observed_at_unix_ms` stays exact. Under the same hold, for a
    /// device self-checked instance, the open's `device.self_check` status hint follows the four
    /// facts (Workflow #317 sc3, under the open's `links`). The instance's policy availability
    /// then follows the recorded self-check (sc2, strict since sc3), all under one
    /// `backend_selfcheck_availability_gate` hold. Workflow #515 ACIPB-WIRE fix round 1: a failed
    /// input open whose ACIPB cause landed on another code (`landed`: `device_in_use`,
    /// `device_asleep`) makes the instance unavailable with that code.
    pub(super) fn record_backend_selfcheck_facts(
        &self,
        instance_id: InstanceId,
        links: &EventLinksDraft,
        report: &BackendOpenReport,
        landed: Option<Code>,
    ) -> RuntimeHostResult<()> {
        lock(
            &self.recovery_ladders,
            HostLocation::SupersedePreparationAttempt,
        )?
        .entry(instance_id)
        .or_default()
        .preparation = None;
        let _availability = lock(
            &self.backend_selfcheck_availability_gate,
            HostLocation::RecordBackendSelfcheckFacts,
        )?;
        let checked_at_unix_ms = self.clock.sample()?.unix_ms;
        let overflow = || {
            RuntimeHostError::fatal(
                HostCode::BackendSelfcheckFactOverflow,
                HostLocation::RecordBackendSelfcheckFacts,
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        let generation = i64::try_from(report.session_generation).map_err(|_| overflow())?;
        let (entry, source) = match report.entry {
            BackendOpenEntry::Input => ("input", OriginModule::DeviceProxy),
            BackendOpenEntry::Capture => ("capture", OriginModule::Capture),
            BackendOpenEntry::NemuPair => ("nemu", OriginModule::DeviceProxy),
        };
        let status = backend_selfcheck_status(report);
        let values = [
            (
                BACKEND_SELFCHECK_STATUS_SUFFIX,
                FactValue::String(status.to_owned()),
            ),
            (
                BACKEND_SELFCHECK_GENERATION_SUFFIX,
                FactValue::Integer(generation),
            ),
            (
                BACKEND_SELFCHECK_SELECTED_SUFFIX,
                FactValue::String(report.selected.clone().unwrap_or_else(|| "-".to_owned())),
            ),
            (
                BACKEND_SELFCHECK_CHECKED_AT_SUFFIX,
                FactValue::Integer(i64::try_from(checked_at_unix_ms).unwrap_or(i64::MAX)),
            ),
        ];
        let scope = RuntimeFactScope::Instance { instance_id };
        // Workflow #489 AVAIL-1: the code of this open's failed self-check, which makes the
        // instance one the probes take up when the gate holds it unavailable; fix round 2 (item
        // 3): so does an open whose self-check is `unknown` (an entry its report left `unknown`),
        // with no code: no word is added, and its `device.self_check` record says why.
        let mut failed = None;
        let mut unknown = false;
        let recorded: RuntimeHostResult<()> = (|| {
            let (instance_alias, self_checked) = self.selfcheck_instance(instance_id)?;
            let _gate = lock(
                &self.fact_write_gate,
                HostLocation::RecordBackendSelfcheckFacts,
            )?;
            for (suffix, value) in values {
                let key = format!("{BACKEND_SELFCHECK_PREFIX}{entry}.{suffix}");
                let stored_at_unix_ms =
                    lock(&self.runtime_facts, HostLocation::ReadBackendSelfcheckFact)?
                        .get(&scope, &key)
                        .map(|record| record.observed_at_unix_ms);
                let observed_at_unix_ms = match stored_at_unix_ms {
                    Some(stored) => stored
                        .checked_add(1)
                        .ok_or_else(overflow)?
                        .max(checked_at_unix_ms),
                    None => checked_at_unix_ms,
                };
                self.record_runtime_fact_under_gate(RuntimeFactRecord {
                    scope: scope.clone(),
                    key,
                    value,
                    observed_at_unix_ms,
                    source,
                    ttl_ms: None,
                })?;
            }
            // Workflow #317 sc3: the status hint of this open, right after its facts, for an
            // instance whose device connection is self-checked (a fixture or an endpoint-less
            // provider has no device connection to hint at).
            if self_checked {
                let check = device_self_check(instance_alias, report, status);
                failed = check.failure_code.map(|failure| {
                    match landed.filter(|_| report.entry == BackendOpenEntry::Input) {
                        Some(code) => CodeStr::from(code),
                        None => CodeStr::from(failure.code()),
                    }
                });
                unknown = check.status == DeviceSelfCheckStatus::Unknown;
                self.append_event_under_fact_gate(
                    if check.status == DeviceSelfCheckStatus::Failed {
                        EventSeverity::Warning
                    } else {
                        EventSeverity::Info
                    },
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                    links.clone(),
                    RuntimePayloadDraft::device_self_check(check),
                )?;
                self.synchronize_fact_store_under_gate()?;
            }
            Ok(())
        })();
        let result = recorded.and_then(|()| {
            self.gate_policy_availability_on_selfcheck(
                instance_id,
                Some((entry, report.session_generation)),
            )?;
            self.track_unavailability(instance_id, failed, unknown)
        });
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Drops every `backend.selfcheck.*` fact the store holds for one instance with
    /// `device_closed`: the session they describe is closed and the instance endpoint was
    /// rebound (or returned to pending). A gated physical instance is then unavailable until
    /// its next self-check passes (Workflow #317 sc3). Nothing for an instance the Runtime does not
    /// hold (since 0.12.197: one removed meanwhile), whose facts stay as a restart leaves them. Every
    /// refusal is returned.
    pub(super) fn invalidate_backend_selfcheck_facts(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        if self.registered_selfcheck(instance_id)?.is_none() {
            return Ok(());
        }
        lock(
            &self.recovery_ladders,
            HostLocation::InvalidatePreparationAttempt,
        )?
        .entry(instance_id)
        .or_default()
        .preparation = None;
        let _availability = lock(
            &self.backend_selfcheck_availability_gate,
            HostLocation::InvalidateBackendSelfcheckFacts,
        )?;
        let scope = RuntimeFactScope::Instance { instance_id };
        let keys = lock(&self.runtime_facts, HostLocation::ReadBackendSelfcheckFacts)?
            .records()
            .filter(|record| {
                record.scope == scope && record.key.starts_with(BACKEND_SELFCHECK_PREFIX)
            })
            .map(|record| record.key.clone())
            .collect::<Vec<_>>();
        for key in keys {
            self.invalidate_runtime_fact(
                &scope,
                &key,
                RuntimeFactInvalidationReason::DeviceClosed,
            )?;
        }
        let result = self
            .gate_policy_availability_on_selfcheck(instance_id, None)
            .and_then(|()| self.track_unavailability(instance_id, None, false));
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Since 0.12.201 (Workflow #513, an application between an emulator and a phone; `instance_swap.rs`):
    /// every fact of `instance_id` that said something of the device it was on is dropped with
    /// `device_closed`: those a takeover drops of every instance ([`TAKEOVER_INVALIDATED_FAMILIES`],
    /// [`TAKEOVER_INVALIDATED_KEYS`]), a phone's kept system and binding among them, and those of a
    /// stopped emulator (`invalidate_stopped_facts`). Its readings of the account, its counts and its
    /// calibration are of the instance and stay. An absent fact is no error.
    pub(super) fn invalidate_facts_of_device_before(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let keys = lock(&self.runtime_facts, HostLocation::InvalidateRuntimeFact)?
            .records()
            .filter(|record| record.scope == scope && describes_the_device(&record.key))
            .map(|record| record.key.clone())
            .collect::<Vec<_>>();
        for key in keys {
            self.invalidate_present_fact(instance_id, &key)?;
        }
        self.invalidate_stopped_facts(instance_id)
    }

    /// Workflow #317 sc3: withdraws the policy availability of a gated physical instance
    /// whatever its stored self-check says (`backend_selfcheck:unchecked`): at startup before
    /// its preparation phase, and when a preparation step other than an open failed. The next
    /// recorded self-check decides again. Every refusal is returned.
    pub(super) fn withhold_policy_instance_availability(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        self.withhold_policy_instance_availability_for(instance_id, None)
    }

    /// Workflow #489 AVAIL-1 fix round 1 (the coordinator's rulings R1 and R2 of 11-20): a step
    /// of a connection preparation other than its emulator status read failed with `cause` (the
    /// step's code: a close of the kept session or the close after the opens that failed with
    /// its resources confirmed released, an open that failed without a report, the preparation's
    /// lease refused, or an open whose self-check failed). The instance is withdrawn as
    /// [`Self::withhold_policy_instance_availability`] withdraws it and, while the gate holds it
    /// so (a gated instance, its seed available, no fence), enters the unavailable instances the
    /// probes take up with `cause`, as one whose self-check failed. R2: no `passed` self-check
    /// stands for such an instance: unless a stored self-check entry says `failed` (an open's own
    /// failure, kept as the overview shows it), its `backend.selfcheck.*` facts are dropped here
    /// first (`invalidate_backend_selfcheck_facts`), the one place it happens; the next recorded
    /// self-check alone makes it available again. Every refusal is returned.
    pub(super) fn withhold_after_failed_preparation(
        &self,
        instance_id: InstanceId,
        cause: &str,
    ) -> RuntimeHostResult<()> {
        let gated = self
            .gated_policy_instance(instance_id)?
            .is_some_and(|(_, seed_available)| seed_available)
            && !self.resource_fenced(instance_id)?;
        if gated && !self.backend_selfcheck_failed(instance_id)? {
            self.invalidate_backend_selfcheck_facts(instance_id)?;
        }
        self.withhold_policy_instance_availability_for(
            instance_id,
            Some(Outcome::relayed(cause).code().clone()),
        )
    }

    /// [`Self::withhold_policy_instance_availability`], the unavailable instances told of the
    /// decision with `failed` (`track_unavailability`).
    fn withhold_policy_instance_availability_for(
        &self,
        instance_id: InstanceId,
        failed: Option<CodeStr>,
    ) -> RuntimeHostResult<()> {
        let _availability = lock(
            &self.backend_selfcheck_availability_gate,
            HostLocation::WithholdPolicyInstanceAvailability,
        )?;
        let result: RuntimeHostResult<()> = (|| {
            let Some((instance_alias, _)) = self.gated_policy_instance(instance_id)? else {
                return Ok(());
            };
            let (active, active_value) =
                self.active_policy_instance_availability(&instance_alias)?;
            // Workflow #479 F-2: a handset whose device system has no backend in this build.
            if let Some(system) = self.handset_system_without_backend(instance_id)? {
                return self.withdraw_handset_without_backend(
                    &instance_alias,
                    system,
                    active.as_ref(),
                );
            }
            if self.handset_unbound(instance_id)? {
                return self.withdraw_unbound_handset(&instance_alias, active.as_ref());
            }
            // Since 0.12.200: an instance whose emulator the start did not resolve.
            if let Some(refusal) = self.emulator_unresolved(instance_id)? {
                return self.withdraw_unresolved_emulator(
                    &instance_alias,
                    &refusal,
                    active.as_ref(),
                );
            }
            // Workflow #479 IOS-RUN: a device system's withdrawal an earlier build wrote gives way
            // to the withholding of an instance not checked yet; since 0.12.198 so does a hold of
            // the handset's link or state that does not stand (at a start, the last Runtime's), and
            // since 0.12.200 the withdrawal of an emulator a start before this one did not resolve.
            if active_value != Some(false)
                || Self::withdrawn_by_emulator_discovery(active.as_ref())
                || Self::withdrawn_by_device_system(active.as_ref())
                || self.withdrawn_by_past_hold(instance_id, active.as_ref())?
            {
                self.publish_backend_selfcheck_unavailable(
                    &instance_alias,
                    BACKEND_SELFCHECK_UNCHECKED_CAUSE,
                )?;
            }
            Ok(())
        })()
        .and_then(|()| self.track_unavailability(instance_id, failed, false));
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Workflow #403: decides a gated instance's policy availability again from its stored
    /// self-check once its resource fence was lifted. Every refusal is returned.
    pub(super) fn regate_policy_instance_availability(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let _availability = lock(
            &self.backend_selfcheck_availability_gate,
            HostLocation::LiftInstanceResourceFence,
        )?;
        let result = self
            .gate_policy_availability_on_selfcheck(instance_id, None)
            .and_then(|()| self.track_unavailability(instance_id, None, false));
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Since 0.12.198 (`contracts/runtime-config.md`, "The `device_link` section"): the policy
    /// availability of the handset `instance_id` follows its device link into the state it is in now:
    /// withdrawn under that state, or, at `device`, no longer under a state it left. Back at
    /// `device`, or not yet listed, a handset still withdrawn drops a stored self-check that passes:
    /// it was made before the link was lost, or by the Runtime before this one, and only the
    /// preparation of the link's restore (or a person's self-check) gives the availability back. One
    /// a person's self-check made available meanwhile stays so.
    pub(super) fn follow_device_link(&self, instance_id: InstanceId) -> RuntimeHostResult<()> {
        if self.device_link_hold(instance_id)?.is_none()
            && self.backend_selfcheck_passed(instance_id)?
            && let Some((instance_alias, _)) = self.gated_policy_instance(instance_id)?
            && self.active_policy_instance_availability(&instance_alias)?.1 == Some(false)
        {
            return self.invalidate_backend_selfcheck_facts(instance_id);
        }
        self.regate_policy_instance_availability(instance_id)
    }

    /// Since 0.12.198: whether `active` withdraws the handset `instance_id` under a state of its
    /// device link or a device-state hold while neither holds it: the record outlives its hold at a
    /// start, which finds the last Runtime's, and at a link back at `device` before its restore's
    /// preparation ended.
    fn withdrawn_by_past_hold(
        &self,
        instance_id: InstanceId,
        active: Option<&FactRecord>,
    ) -> RuntimeHostResult<bool> {
        Ok(
            (Self::withdrawn_by_device_link(active) || Self::withdrawn_by_device_state(active))
                && self.device_link_hold(instance_id)?.is_none()
                && self.device_state_hold(instance_id)?.is_none(),
        )
    }

    /// Workflow #317 sc3 (the strict reading of #316 goal 5, replacing sc2's bounded one):
    /// keeps the policy availability `session.instance.available` of a configured policy
    /// instance on a physical device equal to its configured seed **and** its self-check. The
    /// caller holds `backend_selfcheck_availability_gate`, so the decision and its publication
    /// through [`Self::publish_fact`] (which takes `fact_write_gate` itself) are one step
    /// against every other self-check write. `recorded` is the entry and generation just
    /// recorded, `None` after the facts were invalidated.
    ///
    /// - The self-check passes when no `backend.selfcheck.<entry>.status` of the instance holds
    ///   `failed` and either `nemu` holds `passed` or both `input` and `capture` do; `unknown`,
    ///   missing and `failed` all fail it.
    /// - A failing self-check publishes `false` (`backend_selfcheck:<entry>:<generation>`, or
    ///   `backend_selfcheck:unchecked` after an invalidation) unless the active record already
    ///   holds `false`.
    /// - A passing one republishes the configured seed when the active record is a withdrawal
    ///   this gate published.
    ///
    /// A fixture or other non-physical instance, and an instance without a configured policy
    /// seed, has no availability to gate. Every refusal is returned.
    fn gate_policy_availability_on_selfcheck(
        &self,
        instance_id: InstanceId,
        recorded: Option<(&str, u64)>,
    ) -> RuntimeHostResult<()> {
        let Some((instance_alias, seed_available)) = self.gated_policy_instance(instance_id)?
        else {
            return Ok(());
        };
        let (active, active_value) = self.active_policy_instance_availability(&instance_alias)?;
        // Workflow #479 F-2 (`contracts/device-binding.md`, "An iOS handset"): a handset whose
        // device system has no backend in this build (an iOS handset, bound or not) is never
        // available to policy, under `device_system:<system>`, whatever its self-check says.
        if let Some(system) = self.handset_system_without_backend(instance_id)? {
            return self.withdraw_handset_without_backend(&instance_alias, system, active.as_ref());
        }
        // Workflow #398 RD-1b: a handset without a bound device stays unavailable, under its
        // device link's state, whatever its self-check says.
        if self.handset_unbound(instance_id)? {
            return self.withdraw_unbound_handset(&instance_alias, active.as_ref());
        }
        // Since 0.12.200 (`contracts/provider-startup.md`, "An entry the discovery does not
        // resolve"): an instance whose emulator the start did not resolve stays unavailable, under
        // that refusal, whatever its self-check says.
        if let Some(refusal) = self.emulator_unresolved(instance_id)? {
            return self.withdraw_unresolved_emulator(&instance_alias, &refusal, active.as_ref());
        }
        // Workflow #398 RD-2 (model-398 v1.1 §4.2): a handset whose device link is not
        // `device` stays unavailable, under its link's state, whatever its self-check says.
        if let Some(state) = self.device_link_hold(instance_id)? {
            if Self::withdrawn_for_device_link(active.as_ref(), state.as_str()) {
                return Ok(());
            }
            return self.publish_device_link_unavailable(&instance_alias, state.as_str());
        }
        // Workflow #398 RD-5b (model-398 v1.1 §7.6): a handset under a device-state hold stays
        // unavailable, under its first hold, whatever its self-check says.
        if let Some(hold) = self.device_state_hold(instance_id)? {
            if Self::withdrawn_for_device_state(active.as_ref(), hold.as_str()) {
                return Ok(());
            }
            return self.publish_device_state_unavailable(&instance_alias, hold.as_str());
        }
        // Workflow #403: a fenced instance stays unavailable whatever its self-check says,
        // until a passing preparation lifts the fence.
        if seed_available
            && self.backend_selfcheck_passed(instance_id)?
            && !self.resource_fenced(instance_id)?
        {
            // Workflow #398 RD-2: a device-link withdrawal ends the same way, once the link is
            // `device` again and a preparation passed (model-398 §4.2, §4.3); Workflow #398
            // RD-5b: so does a device-state withdrawal once no hold is left (§7.4). Workflow #479
            // IOS-RUN: and a device system's withdrawal an earlier build wrote (`device_system:ios`),
            // once this build has every backend scheduling needs for it and a preparation passed.
            let withdrawn_by_selfcheck = active.as_ref().is_some_and(|record| {
                record
                    .source_snapshot_id
                    .starts_with(BACKEND_SELFCHECK_AVAILABILITY_SNAPSHOT_PREFIX)
                    || Self::withdrawn_by_device_link(Some(record))
                    || Self::withdrawn_by_device_state(Some(record))
                    || Self::withdrawn_by_device_system(Some(record))
                    || Self::withdrawn_by_emulator_discovery(Some(record))
            });
            if withdrawn_by_selfcheck && active_value != Some(true) {
                self.restore_policy_instance_availability(&instance_alias, seed_available)?;
            }
        } else if active_value != Some(false)
            || Self::withdrawn_by_emulator_discovery(active.as_ref())
            || Self::withdrawn_by_device_system(active.as_ref())
            || self.withdrawn_by_past_hold(instance_id, active.as_ref())?
        {
            // Workflow #479 IOS-RUN: a device system's withdrawal an earlier build wrote no longer
            // says why: the failing self-check's does. Since 0.12.198 nor does a hold of the
            // handset's link or state that does not stand.
            let cause = recorded.map_or_else(
                || BACKEND_SELFCHECK_UNCHECKED_CAUSE.to_owned(),
                |(entry, generation)| format!("{entry}:{generation}"),
            );
            self.publish_backend_selfcheck_unavailable(&instance_alias, &cause)?;
        }
        Ok(())
    }

    /// The alias and configured `available` seed of a registered physical policy instance, or
    /// `None` when the instance is not gated (not device self-checked, see
    /// `RegisteredInstance::device_self_checked`; no policy inputs; or not a configured policy
    /// instance). Since 0.12.197 `None` too for an instance the Runtime does not hold: one removed
    /// while a step that had it in hand still ran has no availability to decide, and nothing stops.
    fn gated_policy_instance(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<(String, bool)>> {
        let Some((instance_alias, true)) = self.registered_selfcheck(instance_id)? else {
            return Ok(None);
        };
        let seed_available = lock(&self.policy_inputs, HostLocation::ReadGatedPolicyInstance)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .instance_seeds()
                    .find(|seed| seed.instance_id == instance_alias)
                    .map(|seed| seed.available)
            });
        Ok(seed_available.map(|available| (instance_alias, available)))
    }

    /// Workflow #489 AVAIL-1: when the backend self-check gate holds `instance_id` unavailable
    /// (its availability in effect is the gate's own withdrawal) while its configured seed is
    /// available and no fence holds it, that withdrawal's observation time; otherwise `None`: a
    /// fixture, an instance without a configured seed or with an unavailable one, a fenced
    /// instance, and one a device link, a device state or a device system holds.
    pub(super) fn selfcheck_withdrawal(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<u64>> {
        let Some((instance_alias, seed_available)) = self.gated_policy_instance(instance_id)?
        else {
            return Ok(None);
        };
        if !seed_available || self.resource_fenced(instance_id)? {
            return Ok(None);
        }
        let (active, _) = self.active_policy_instance_availability(&instance_alias)?;
        Ok(active
            .filter(Self::withdrawn_by_selfcheck_gate)
            .map(|record| record.observed_at_unix_ms))
    }

    /// The instance's own active `session.instance.available` record and its boolean value.
    fn active_policy_instance_availability(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<(Option<FactRecord>, Option<bool>)> {
        let _gate = lock(
            &self.fact_write_gate,
            HostLocation::ReadPolicyInstanceAvailability,
        )?;
        self.synchronize_fact_store_under_gate()?;
        let active = lock(&self.facts, HostLocation::ReadPolicyInstanceAvailability)?
            .active_record(
                &FactScope::Instance {
                    instance_id: instance_alias.to_owned(),
                },
                POLICY_INSTANCE_AVAILABLE_KEY,
            )
            .cloned();
        let value = active.as_ref().and_then(|record| match &record.content {
            FactContent::Inline {
                value: ContractFactValue::Boolean(value),
            } => Some(*value),
            _ => None,
        });
        Ok((active, value))
    }

    /// Whether the instance's stored self-check passes (Workflow #317 sc3): no entry holds
    /// `failed`, and `nemu`, or both `input` and `capture`, hold `passed`.
    pub(super) fn backend_selfcheck_passed(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let store = lock(
            &self.runtime_facts,
            HostLocation::ReadBackendSelfcheckStatus,
        )?;
        let status = |entry: &str| {
            store
                .get(
                    &scope,
                    &format!("{BACKEND_SELFCHECK_PREFIX}{entry}.{BACKEND_SELFCHECK_STATUS_SUFFIX}"),
                )
                .map(|record| record.value.clone())
        };
        let passed = Some(FactValue::String("passed".to_owned()));
        let failed = Some(FactValue::String("failed".to_owned()));
        let (input, capture, nemu) = (status("input"), status("capture"), status("nemu"));
        Ok(![&input, &capture, &nemu].contains(&&failed)
            && (nemu == passed || (input == passed && capture == passed)))
    }

    /// Workflow #489 AVAIL-1 fix round 1 (R2): whether a stored `backend.selfcheck.<entry>.status`
    /// of the instance says `failed` (an open's own failed self-check).
    fn backend_selfcheck_failed(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let store = lock(
            &self.runtime_facts,
            HostLocation::ReadBackendSelfcheckStatus,
        )?;
        let failed = FactValue::String("failed".to_owned());
        Ok(["input", "capture", "nemu"].into_iter().any(|entry| {
            store
                .get(
                    &scope,
                    &format!("{BACKEND_SELFCHECK_PREFIX}{entry}.{BACKEND_SELFCHECK_STATUS_SUFFIX}"),
                )
                .is_some_and(|record| record.value == failed)
        }))
    }

    /// EMU-BIND fix 1 (0.12.28, review M1): whether the store holds any `backend.selfcheck.*`
    /// fact of the instance. `false` once a start, a failed control's observation or a
    /// preparation dropped them (`invalidate_backend_selfcheck_facts`) and no open recorded them
    /// again. A self-check whose opens failed keeps its `failed` facts (and admitted its ladder
    /// when the failure is recoverable); one that ended at #411 A48's status read (before any
    /// open: `instance_not_running`, `emulator_device_unrecognized`) records none and admits no
    /// ladder (`recoverable` false), so the watch recognizes that instance again, within its
    /// bound.
    pub(super) fn backend_selfcheck_recorded(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<bool> {
        let scope = RuntimeFactScope::Instance { instance_id };
        Ok(
            lock(&self.runtime_facts, HostLocation::ReadBackendSelfcheckFacts)?
                .records()
                .any(|record| {
                    record.scope == scope && record.key.starts_with(BACKEND_SELFCHECK_PREFIX)
                }),
        )
    }

    /// Only an explicit current failure skips an entry. Unknown/missing channel facts leave
    /// the decision to the ordinary execution path; an input failure says nothing about ADB.
    pub(super) fn recovery_entry_unavailable(
        &self,
        instance_id: InstanceId,
        capture: bool,
        input: bool,
    ) -> RuntimeHostResult<Option<HostCode>> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let store = lock(&self.runtime_facts, HostLocation::ReadRecoveryEntryChannels)?;
        let failed = |entry| {
            store
                .get(
                    &scope,
                    &format!("{BACKEND_SELFCHECK_PREFIX}{entry}.{BACKEND_SELFCHECK_STATUS_SUFFIX}"),
                )
                .is_some_and(|record| record.value == FactValue::String("failed".to_owned()))
        };
        Ok(if capture && (failed("capture") || failed("nemu")) {
            Some(HostCode::RecoveryCaptureUnavailable)
        } else if input && (failed("input") || failed("nemu")) {
            Some(HostCode::RecoveryInputUnavailable)
        } else {
            None
        })
    }

    /// Workflow #398 RD-1b (model-398 v1.1 §3.6): whether the registered instance is a handset
    /// the private binding file binds no device to. Workflow #479 IOS-RUN: by its serial or by its
    /// key (`HandsetEndpoint::is_bound`), so a bound iOS handset, no longer held back by its
    /// device system, is not taken for an unbound one.
    fn handset_unbound(&self, instance_id: InstanceId) -> RuntimeHostResult<bool> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadBackendSelfcheckInstance,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::bound_adb_endpoint)
        .and_then(ResolvedAdbEndpoint::handset)
        .is_some_and(|handset| !handset.is_bound()))
    }

    /// Since 0.12.200: why the start's discovery resolved no emulator for the registered
    /// instance's entry; `None` for every other instance.
    fn emulator_unresolved(&self, instance_id: InstanceId) -> RuntimeHostResult<Option<Outcome>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadBackendSelfcheckInstance,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::unresolved_emulator)
        .cloned())
    }

    /// Since 0.12.200: such an instance is unavailable with the source
    /// `emulator_discovery:<the refusal's code>`; published once, unless that withdrawal is in
    /// effect.
    fn withdraw_unresolved_emulator(
        &self,
        instance_alias: &str,
        refusal: &Outcome,
        active: Option<&FactRecord>,
    ) -> RuntimeHostResult<()> {
        if Self::withdrawn_for_emulator_discovery(active, refusal) {
            return Ok(());
        }
        self.publish_emulator_unresolved_unavailable(instance_alias, refusal)
    }

    /// Workflow #479 F-2: the device system of the registered instance when it is a handset of a
    /// system this build has no backend for (an iOS handset, bound or not); `None` otherwise.
    fn handset_system_without_backend(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<actingcommand_contract::DeviceSystem>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadBackendSelfcheckInstance,
        )?
        .get(&instance_id)
        .and_then(RegisteredInstance::device_system_not_schedulable))
    }

    /// Workflow #479 F-2: such a handset is unavailable with the source `device_system:<system>`;
    /// published once, unless that withdrawal is in effect.
    fn withdraw_handset_without_backend(
        &self,
        instance_alias: &str,
        system: actingcommand_contract::DeviceSystem,
        active: Option<&FactRecord>,
    ) -> RuntimeHostResult<()> {
        if Self::withdrawn_for_device_system(active, system) {
            return Ok(());
        }
        self.publish_device_system_unavailable(instance_alias, system)
    }

    /// Workflow #398 RD-1b (model-398 v1.1 §3.6, §4.2): an unbound handset is unavailable with
    /// the source `device_link:unbound`; published once, unless that withdrawal is in effect.
    fn withdraw_unbound_handset(
        &self,
        instance_alias: &str,
        active: Option<&FactRecord>,
    ) -> RuntimeHostResult<()> {
        if Self::withdrawn_for_device_link(active, DEVICE_LINK_UNBOUND) {
            return Ok(());
        }
        self.publish_device_link_unavailable(instance_alias, DEVICE_LINK_UNBOUND)
    }

    /// [`Self::registered_selfcheck`] of an instance whose open is recorded; one the Runtime does
    /// not hold is its own failure (nothing opens a session of it).
    fn selfcheck_instance(&self, instance_id: InstanceId) -> RuntimeHostResult<(String, bool)> {
        self.registered_selfcheck(instance_id)?.ok_or_else(|| {
            RuntimeHostError::fatal(
                HostCode::BackendSelfcheckInstanceUnregistered,
                HostLocation::RecordBackendSelfcheckFacts,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
    }

    /// The alias of a registered instance and whether its device connection is self-checked
    /// (`RegisteredInstance::device_self_checked`); `None` for an instance the Runtime does not hold.
    fn registered_selfcheck(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<(String, bool)>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ReadBackendSelfcheckInstance,
        )?
        .get(&instance_id)
        .map(|instance| {
            (
                instance.instance_alias.clone(),
                instance.device_self_checked(),
            )
        }))
    }

    /// Appends `runtime.fact_recorded` first, then accepts the record into
    /// memory. A record the store would reject is refused before the append;
    /// an identical record appends nothing. The host is the only writer; the
    /// producers are emulator instance control (`device.connected`) and the
    /// configuration facts (`config.subsystems`, `config.selection`,
    /// `config.parameters.<fact section>`, `host.config_overrides`; Workflow #387 D1b).
    pub(super) fn record_runtime_fact(
        &self,
        record: RuntimeFactRecord,
    ) -> RuntimeHostResult<RuntimeFactChange> {
        self.record_runtime_fact_with_event(record)
            .map(|(change, _)| change)
    }

    pub(super) fn record_runtime_fact_with_event(
        &self,
        record: RuntimeFactRecord,
    ) -> RuntimeHostResult<(RuntimeFactChange, Option<EventId>)> {
        let result = (|| {
            let _gate = lock(&self.fact_write_gate, HostLocation::RecordRuntimeFact)?;
            self.record_runtime_fact_and_event_under_gate(record)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// [`Self::record_runtime_fact`] for a caller that already holds `fact_write_gate`; the
    /// caller marks a fatal error.
    fn record_runtime_fact_under_gate(
        &self,
        record: RuntimeFactRecord,
    ) -> RuntimeHostResult<RuntimeFactChange> {
        self.record_runtime_fact_and_event_under_gate(record)
            .map(|(change, _)| change)
    }

    fn record_runtime_fact_and_event_under_gate(
        &self,
        record: RuntimeFactRecord,
    ) -> RuntimeHostResult<(RuntimeFactChange, Option<EventId>)> {
        let precheck = {
            let store = lock(&self.runtime_facts, HostLocation::RecordRuntimeFact)?;
            precheck_runtime_fact(&store, &record)?
        };
        if let Some(unchanged) = precheck {
            return Ok((unchanged, None));
        }
        let links = self.runtime_fact_links(&record.scope)?;
        let event = self.append_event_under_fact_gate(
            EventSeverity::Info,
            EventSource::Runtime,
            OriginModule::RuntimeFacts,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::fact_recorded(record.clone(), AuditInput::new()),
        )?;
        let change = lock(&self.runtime_facts, HostLocation::RecordRuntimeFact)?
            .record(record)
            .map_err(|error| runtime_fact_desync(&error, HostLocation::RecordRuntimeFact))?;
        self.runtime_facts_dirty.store(true, Ordering::Release);
        self.synchronize_fact_store_under_gate()?;
        Ok((change, Some(*event.event_id())))
    }

    /// Records an instance-scope string fact only when it differs from the stored value;
    /// an unchanged value appends nothing and a same-millisecond observation keeps the
    /// first (`runtime_fact_stale` is not an error). No lifetime.
    pub(super) fn record_changed_instance_string_fact(
        &self,
        instance_id: InstanceId,
        key: &str,
        value: &str,
    ) -> RuntimeHostResult<()> {
        let scope = RuntimeFactScope::Instance { instance_id };
        let value = FactValue::String(value.to_owned());
        let unchanged = lock(&self.runtime_facts, HostLocation::ReadInstanceStringFact)?
            .get(&scope, key)
            .is_some_and(|record| record.value == value);
        if unchanged {
            return Ok(());
        }
        let observed_at_unix_ms = self.clock.sample()?.unix_ms;
        match self.record_runtime_fact(RuntimeFactRecord {
            scope,
            key: key.to_owned(),
            value,
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        }) {
            Ok(_) => Ok(()),
            Err(error) if error.code() == HostCode::RuntimeFactStale.as_str() => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Records the four settlement facts of one (task, instance) pair's latest executed policy
    /// run (Workflow #308 slice 5b), ledger-first through [`Self::record_runtime_fact`], in the
    /// instance scope of the run's registered instance with source `policy` and no lifetime.
    /// Identical stored records append nothing, so a replayed or reconciled settlement never
    /// appends a record twice. Any refusal is fatal: the settlement itself is already durable.
    /// The start's own derivation of every pair's facts is
    /// [`Self::record_policy_settlement_facts_on_start`], where a refusal of one pair's facts
    /// is that pair's alone (ISO-START-1).
    pub(super) fn record_policy_settlement_facts(
        &self,
        settlement: &PolicySettlement,
    ) -> RuntimeHostResult<()> {
        let result: RuntimeHostResult<()> = (|| {
            let instance_id = self
                .settlement_instance_id(&settlement.instance_alias)?
                .ok_or_else(|| {
                    RuntimeHostError::fatal(
                        HostCode::PolicySettlementInstanceUnknown,
                        HostLocation::RecordPolicySettlementFacts,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            self.record_settlement_fact_records(settlement, instance_id)
        })();
        let result = result.map_err(|error| {
            if error.is_fatal() {
                error
            } else {
                error.into_fatal()
            }
        });
        if let Err(error) = &result {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Re-derives the settlement facts of every registered instance's pairs from the recovered
    /// dispatches once per startup, so a settlement recorded or reconciled without its facts
    /// (a stop between the two appends, or startup reconciliation, which runs before this
    /// store exists) reaches the same store state as the live path. Identical records append
    /// nothing; a pair of an instance no longer registered has no instance scope and is left
    /// as the ledger holds it.
    ///
    /// ISO-START-1 (#419; register §1.301): one pair's refusal never stops the start. Each pair
    /// is written with the records and in the order of the live path
    /// ([`Self::record_start_settlement_facts`]). A refusal of that pair alone (a value that does
    /// not fit, or the store's refusal of one of its records before anything of that record is
    /// appended: stale, invalid, over capacity) is recorded once
    /// ([`Self::record_skipped_settlement_facts`]) and the start goes on with the next pair. A
    /// fatal failure (the ledger's append, a lock, the store and the ledger disagreeing, a
    /// failure after a record's commit) fails the start, as before. Returns the aliases of the
    /// instances to hold ([`Self::hold_skipped_settlement_fact_instances`]): each instance with
    /// a pair refused for another reason than `runtime_fact_stale`, once, in the order met. A
    /// stale pair holds nothing: the store already holds a record at least as new.
    pub(super) fn record_policy_settlement_facts_on_start(&self) -> RuntimeHostResult<Vec<String>> {
        let settlements =
            lock(self.policy()?, HostLocation::ReadPolicySettlements)?.latest_settlements()?;
        #[cfg(test)]
        let (settlements, store_fails) = start_settlement_facts_for_test(settlements);
        let mut held = Vec::new();
        for settlement in &settlements {
            let Some(instance_id) = self.settlement_instance_id(&settlement.instance_alias)? else {
                continue;
            };
            #[cfg(test)]
            if store_fails {
                let error = ledger_error(HostLocation::AppendRuntimeEvent);
                self.fatal.mark(error.clone())?;
                return Err(error);
            }
            let refused = match self.record_start_settlement_facts(settlement, instance_id) {
                Ok(refused) => refused,
                Err(error) => {
                    let error = error.into_fatal();
                    self.fatal.mark(error.clone())?;
                    return Err(error);
                }
            };
            let Some(refused) = refused else {
                continue;
            };
            let stale = refused.refusal.code() == HostCode::RuntimeFactStale.as_str();
            self.record_skipped_settlement_facts(settlement, instance_id, &refused, stale)?;
            if !stale && !held.contains(&settlement.instance_alias) {
                held.push(settlement.instance_alias.clone());
            }
        }
        Ok(held)
    }

    /// ISO-START-1 (#419): writes one pair's settlement facts at start, the records and the
    /// order of the live path ([`settlement_fact_records`]). `Ok(None)` when every record was
    /// written or was stored already. `Ok(Some(refused))` for a refusal of the pair alone, with
    /// the key it concerns; nothing more of the pair is written after it. A value that does
    /// not fit refuses the pair before its first record, as on the live path; a request-class
    /// failure of one record is the store's refusal of it, made before anything of it is
    /// appended, unless the store holds the record after all. `Err` for a fatal failure, and for
    /// a request-class failure after a record's commit (the store holds it): neither concerns
    /// one pair, and either would refuse every other pair too.
    fn record_start_settlement_facts(
        &self,
        settlement: &PolicySettlement,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<Option<RefusedSettlementFact>> {
        let records = match settlement_fact_records(settlement, instance_id) {
            Ok(records) => records,
            Err(overflow) => return Ok(Some(overflow)),
        };
        for record in records {
            let written = record.clone();
            let refusal = match self.record_runtime_fact(record) {
                Ok(_) => continue,
                Err(error) if error.is_fatal() => return Err(error),
                Err(error) => error,
            };
            if self.runtime_fact_held(&written)? {
                return Err(refusal);
            }
            return Ok(Some(RefusedSettlementFact {
                key: written.key,
                refusal,
            }));
        }
        Ok(None)
    }

    /// Whether the store holds exactly `record`.
    fn runtime_fact_held(&self, record: &RuntimeFactRecord) -> RuntimeHostResult<bool> {
        Ok(lock(
            &self.runtime_facts,
            HostLocation::RecordPolicySettlementFacts,
        )?
        .get(&record.scope, &record.key)
        .is_some_and(|stored| stored == record))
    }

    /// ISO-START-1 (#419; register §1.301): one Warning `runtime.failed`
    /// `policy_settlement_facts_skipped` under the instance's links for a pair whose settlement
    /// facts the start did not write: the pair (`task_id`, its catalog task; `instance_id`, the
    /// instance alias), the refused record's `fact_key` and its observation
    /// (`observed_at_unix_ms`, the settlement time), the refusal's code (`failure_code`) and the
    /// refusal itself as the `caused_by` link, which for a stale record carries the observation
    /// of the record the store holds for the key (`observed_at_unix_ms`). Handed to the daemon's
    /// log too.
    fn record_skipped_settlement_facts(
        &self,
        settlement: &PolicySettlement,
        instance_id: InstanceId,
        refused: &RefusedSettlementFact,
        stale: bool,
    ) -> RuntimeHostResult<()> {
        let RefusedSettlementFact { key, refusal } = refused;
        let stored = lock(
            &self.runtime_facts,
            HostLocation::RecordPolicySettlementFacts,
        )?
        .get(&RuntimeFactScope::Instance { instance_id }, key)
        .map(|record| record.observed_at_unix_ms);
        let cause = match stored {
            Some(stored) if stale => refusal.record_outcome().observed_at_unix_ms(stored),
            _ => refusal.record_outcome(),
        };
        let outcome = Outcome::new(HostCode::PolicySettlementFactsSkipped)
            .operation(HostLocation::RecordPolicySettlementFacts)
            .task_id(settlement.catalog_task_id.as_str())
            .instance_id(settlement.instance_alias.as_str())
            .fact_key(key.as_str())
            .observed_at_unix_ms(settlement.completed_at_unix_ms);
        let outcome = match Code::relayed(refusal.code()) {
            Some(code) => outcome.failure_code(code),
            None => outcome,
        }
        .caused_by(cause);
        let links = self
            .events
            .system_links()?
            .with_instance_id(self.events.issuer().issue_registered_instance(instance_id));
        self.append_event_raw(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "policy_settlement",
                    RuntimeLifecycleFailureStage::PolicyInitialization.location(),
                    "runtime_host",
                    HostLocation::RecordPolicySettlementFacts.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }

    /// ISO-START-1 (#419; register §1.301): holds each instance whose pair's settlement facts
    /// the start refused for another reason than a stale record
    /// ([`Self::record_policy_settlement_facts_on_start`]), as the start holds the instance of
    /// a dispatch it could not settle (Workflow #369 E3, `hold_unsettled_dispatches`): a
    /// scheduling pause of the instance with `policy_settlement_facts_skipped` as its reason,
    /// after the persisted pauses are restored and before any instance is prepared, unless the
    /// instance is paused already (that pause stays as it is). A person lifts it after looking.
    pub(super) fn hold_skipped_settlement_fact_instances(
        &self,
        instance_aliases: &[String],
    ) -> RuntimeHostResult<()> {
        let reason = HostCode::PolicySettlementFactsSkipped.code();
        for instance_alias in instance_aliases {
            self.hold_instance_pause_at_start(instance_alias, reason)?;
        }
        Ok(())
    }

    fn settlement_instance_id(
        &self,
        instance_alias: &str,
    ) -> RuntimeHostResult<Option<InstanceId>> {
        Ok(lock(
            &self.registered_instances,
            HostLocation::ResolvePolicySettlementInstance,
        )?
        .values()
        .find(|instance| instance.instance_alias == instance_alias)
        .map(|instance| instance.instance_id))
    }

    fn record_settlement_fact_records(
        &self,
        settlement: &PolicySettlement,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        let records =
            settlement_fact_records(settlement, instance_id).map_err(|refused| refused.refusal)?;
        for record in records {
            self.record_runtime_fact(record)?;
        }
        Ok(())
    }

    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run", step 2):
    /// the member `instance_id` of a device group of several whose application the switch
    /// stopped shows no application and no page any more: its `application.foreground` and
    /// `task.page` are invalidated with `device_closed`, as an emulator stop drops them, so no
    /// chain handover of the member fires on a page it no longer shows. An absent key is not an
    /// error. Its other facts stay. An instance alone on its device is refused
    /// (`instance_mismatch`) and nothing is dropped: only the switch, which a lone instance never
    /// reaches, drops them so.
    pub(super) fn forget_stopped_application_facts(
        &self,
        instance_id: InstanceId,
    ) -> RuntimeHostResult<()> {
        if !self.in_group_of_several(instance_id) {
            return Err(RuntimeHostError::request(
                RuntimeErrorCode::InstanceMismatch,
                HostLocation::SwitchApplication,
                RuntimeErrorCode::InstanceMismatch,
            ));
        }
        let scope = RuntimeFactScope::Instance { instance_id };
        for key in [
            actingcommand_contract::APPLICATION_FOREGROUND_FACT_KEY,
            TASK_PAGE_FACT_KEY,
        ] {
            match self.invalidate_runtime_fact(
                &scope,
                key,
                RuntimeFactInvalidationReason::DeviceClosed,
            ) {
                Ok(_) => {}
                Err(error) if error.code() == HostCode::RuntimeFactMissing.as_str() => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Appends `runtime.fact_invalidated` first, then drops the record from
    /// memory. A key the store does not hold is refused before the append
    /// (`runtime_fact_missing`).
    pub(super) fn invalidate_runtime_fact(
        &self,
        scope: &RuntimeFactScope,
        key: &str,
        reason: RuntimeFactInvalidationReason,
    ) -> RuntimeHostResult<RuntimeFactInvalidation> {
        let result: RuntimeHostResult<RuntimeFactInvalidation> = (|| {
            let _gate = lock(&self.fact_write_gate, HostLocation::InvalidateRuntimeFact)?;
            if lock(&self.runtime_facts, HostLocation::InvalidateRuntimeFact)?
                .get(scope, key)
                .is_none()
            {
                return Err(runtime_fact_rejection(
                    &RuntimeFactError::Missing,
                    HostLocation::InvalidateRuntimeFact,
                ));
            }
            let at_unix_ms = self.clock.sample()?.unix_ms;
            let invalidation = RuntimeFactInvalidation {
                scope: scope.clone(),
                key: key.to_owned(),
                reason,
                at_unix_ms,
            };
            invalidation.validate().map_err(|error| {
                RuntimeHostError::request(
                    error.code(),
                    HostLocation::InvalidateRuntimeFact,
                    RuntimeErrorCode::InvalidRequest,
                )
            })?;
            let links = self.runtime_fact_links(scope)?;
            self.append_event_under_fact_gate(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::RuntimeFacts,
                EventActor::Runtime,
                links,
                RuntimePayloadDraft::fact_invalidated(invalidation, AuditInput::new()),
            )?;
            let invalidation = lock(&self.runtime_facts, HostLocation::InvalidateRuntimeFact)?
                .invalidate(scope, key, reason, at_unix_ms)
                .map_err(|error| {
                    runtime_fact_desync(&error, HostLocation::InvalidateRuntimeFact)
                })?;
            self.runtime_facts_dirty.store(true, Ordering::Release);
            self.synchronize_fact_store_under_gate()?;
            Ok(invalidation)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// Seals the live store at the ledger's committed head. Writes nothing.
    pub(super) fn runtime_fact_snapshot(&self) -> RuntimeHostResult<RuntimeFactSnapshot> {
        self.runtime_fact_snapshot_kept(None)
            .map(|(snapshot, _)| snapshot)
    }

    /// FACT-PREFIX (`runtime-client` 27; `contracts/runtime-fact-store.md`, "Read operation"): the
    /// live store sealed at the ledger's committed head as [`Self::runtime_fact_snapshot`] seals
    /// it, of the records whose key starts with one of `key_prefixes` (every record without them),
    /// kept under the fact write gate in the store's order, so that only the records answered are
    /// cloned; and how many records the store held. Writes nothing.
    pub(super) fn runtime_fact_snapshot_kept(
        &self,
        key_prefixes: Option<&[String]>,
    ) -> RuntimeHostResult<(RuntimeFactSnapshot, usize)> {
        let _gate = lock(&self.fact_write_gate, HostLocation::ReadRuntimeFactSnapshot)?;
        // #422 W1-8 (P30; #422 6463703245): the head the writer last published, read without a
        // writer command. Every record of the store was appended and answered under this gate,
        // and the writer publishes before it answers, so the head is at or past each of them.
        // #411 A51 (R3): a ledger without a published point reads the writer's head; a position
        // the writer did not answer in time fails only this read.
        let ledger_position = self
            .ledger
            .published_head()
            .map_err(|error| ledger_read_error(&error, HostLocation::ReadRuntimeFactPosition))?;
        let taken_at_unix_ms = self.clock.sample()?.unix_ms;
        let store = lock(&self.runtime_facts, HostLocation::ReadRuntimeFactSnapshot)?;
        let total = store.len();
        let Some(prefixes) = key_prefixes else {
            return Ok((store.snapshot(ledger_position, taken_at_unix_ms), total));
        };
        let records = store
            .records()
            .filter(|record| {
                prefixes
                    .iter()
                    .any(|prefix| record.key.starts_with(prefix.as_str()))
            })
            .cloned()
            .collect();
        // The image of an empty store, the same header as the whole read's.
        let sealed = RuntimeFactStore::new().snapshot(ledger_position, taken_at_unix_ms);
        Ok((RuntimeFactSnapshot { records, ..sealed }, total))
    }

    /// Seals the store when it changed since the last seal (Workflow #308 5d-1): the records
    /// are split into parts of at most `MAX_RUNTIME_FACT_SNAPSHOT_BYTES` and one
    /// `runtime.fact_snapshot` is appended per part, in part order, under one
    /// `fact_write_gate` hold. The store stays dirty until every part is appended; every
    /// failure is fatal. A never-changed store appends nothing.
    pub(super) fn append_runtime_fact_snapshot_if_dirty(&self) -> RuntimeHostResult<bool> {
        let result: RuntimeHostResult<bool> = (|| {
            let _gate = lock(
                &self.fact_write_gate,
                HostLocation::AppendRuntimeFactSnapshot,
            )?;
            if !self.runtime_facts_dirty.load(Ordering::Acquire) {
                return Ok(false);
            }
            // #411 A51 (R3): a position the writer did not answer in time is no ledger failure:
            // the store stays dirty and the next periodic seal writes it.
            let ledger_position = self.ledger.latest_sequence().map_err(|error| {
                ledger_read_error(&error, HostLocation::ReadRuntimeFactPosition)
            })?;
            let taken_at_unix_ms = self.clock.sample()?.unix_ms;
            let sealed = lock(&self.runtime_facts, HostLocation::AppendRuntimeFactSnapshot)?
                .snapshot(ledger_position, taken_at_unix_ms);
            let parts = split_runtime_fact_snapshot(sealed)?;
            // The typed size and position codes surface here as fatal host errors; sanitization
            // would report them as a `LedgerFailure` under `sanitize_runtime_event`.
            for part in &parts {
                part.validate_for_append().map_err(|error| {
                    RuntimeHostError::fatal(
                        error.code(),
                        HostLocation::AppendRuntimeFactSnapshot,
                        RuntimeErrorCode::RuntimeHalted,
                    )
                })?;
            }
            for part in parts {
                let links = self.events.system_links()?;
                self.append_event_under_fact_gate(
                    EventSeverity::Info,
                    EventSource::Runtime,
                    OriginModule::RuntimeFacts,
                    EventActor::Runtime,
                    links,
                    RuntimePayloadDraft::fact_snapshot(part, AuditInput::new()),
                )?;
            }
            self.runtime_facts_dirty.store(false, Ordering::Release);
            self.synchronize_fact_store_under_gate()?;
            Ok(true)
        })();
        if let Err(error) = &result
            && error.is_fatal()
        {
            self.fatal.mark(error.clone())?;
        }
        result
    }

    /// System links, plus the registered instance link for an instance scope.
    fn runtime_fact_links(&self, scope: &RuntimeFactScope) -> RuntimeHostResult<EventLinksDraft> {
        let links = self.events.system_links()?;
        match scope {
            RuntimeFactScope::Runtime => Ok(links),
            RuntimeFactScope::Instance { instance_id } => {
                if !lock(
                    &self.registered_instances,
                    HostLocation::BindRuntimeFactScope,
                )?
                .contains_key(instance_id)
                {
                    return Err(RuntimeHostError::request(
                        HostCode::RuntimeFactInstanceUnknown,
                        HostLocation::BindRuntimeFactScope,
                        RuntimeErrorCode::InstanceUnknown,
                    ));
                }
                Ok(links
                    .with_instance_id(self.events.issuer().issue_registered_instance(*instance_id)))
            }
        }
    }
}

/// Splits the sealed store into snapshot parts of at most `MAX_RUNTIME_FACT_SNAPSHOT_BYTES`
/// serialized bytes (Workflow #308 5d-1): records in store order, greedily, a new part
/// starting when the next record would not fit; every part carries the sealed identity with
/// its own `part` and the shared `parts`. An empty store is one empty part; a record too
/// large for any part forms a part of its own, which `validate_for_append` then refuses.
fn split_runtime_fact_snapshot(
    sealed: RuntimeFactSnapshot,
) -> RuntimeHostResult<Vec<RuntimeFactSnapshot>> {
    let fatal = |code: Code| {
        RuntimeHostError::fatal(
            code,
            HostLocation::AppendRuntimeFactSnapshot,
            RuntimeErrorCode::RuntimeHalted,
        )
    };
    let mut envelope = RuntimeFactSnapshot {
        part: u16::MAX,
        parts: u16::MAX,
        records: Vec::new(),
        ..sealed
    };
    // The widest part numbers, so the real envelope is never larger than the one measured.
    let envelope_bytes = serde_json::to_vec(&envelope)
        .map_err(|_| fatal(SharedCode::InvalidRuntimeFactSnapshot.code()))?
        .len();
    let mut groups = Vec::new();
    let mut current = Vec::new();
    let mut current_bytes = envelope_bytes;
    for record in sealed.records {
        let record_bytes = serde_json::to_vec(&record)
            .map_err(|_| fatal(SharedCode::InvalidRuntimeFactSnapshot.code()))?
            .len();
        // Every record after the first in a part adds one separating comma.
        if !current.is_empty() && current_bytes + 1 + record_bytes > MAX_RUNTIME_FACT_SNAPSHOT_BYTES
        {
            groups.push(std::mem::take(&mut current));
            current_bytes = envelope_bytes;
        }
        current_bytes += usize::from(!current.is_empty()) + record_bytes;
        current.push(record);
    }
    if !current.is_empty() || groups.is_empty() {
        groups.push(current);
    }
    let parts = u16::try_from(groups.len())
        .map_err(|_| fatal(SharedCode::RuntimeFactSnapshotPayloadTooLarge.code()))?;
    envelope.parts = parts;
    Ok(groups
        .into_iter()
        .zip(1..=parts)
        .map(|(records, part)| RuntimeFactSnapshot {
            schema_version: envelope.schema_version.clone(),
            part,
            records,
            ..envelope
        })
        .collect())
}

/// `runtime.fact_snapshot` events at or below `upper`, newest first (Workflow #308 5d-1):
/// read backwards from the ledger tail in sequence windows that double in size, each through
/// type-indexed pages, so a search stops without reading older snapshot events. After a part
/// other than part 1, the next window stops at that part's `snapshot_id`: the set's earlier
/// parts were appended after it, so older sets are read only when the search needs them.
struct SnapshotEventsNewestFirst<'a> {
    ledger: &'a GlobalLedger,
    upper: u64,
    window: u64,
    floor: u64,
    buffered: Vec<PersistedEvent>,
}

impl SnapshotEventsNewestFirst<'_> {
    /// The next older snapshot part with its sequence, validated; an invalid one is fatal.
    fn next(&mut self) -> RuntimeHostResult<Option<(u64, RuntimeFactSnapshot)>> {
        let query = EventQuery {
            event_type: Some(EventType::RuntimeFactSnapshot),
            ..EventQuery::default()
        };
        while self.buffered.is_empty() && self.upper > 0 {
            let floor = if self.floor < self.upper {
                self.floor
            } else {
                0
            };
            let lower = self.upper.saturating_sub(self.window).max(floor);
            let mut after = lower;
            loop {
                let page = self
                    .ledger
                    .query_page(
                        query.clone(),
                        after,
                        self.upper,
                        RUNTIME_FACT_SNAPSHOT_PAGE_EVENTS,
                    )
                    .map_err(|_| ledger_error(HostLocation::RecoverRuntimeFacts))?;
                let exhausted = page.len() < RUNTIME_FACT_SNAPSHOT_PAGE_EVENTS;
                if let Some(last) = page.last() {
                    after = last.sequence();
                }
                self.buffered.extend(page);
                if exhausted {
                    break;
                }
            }
            self.upper = lower;
            self.window = self.window.saturating_mul(2);
        }
        let Some(event) = self.buffered.pop() else {
            return Ok(None);
        };
        let sequence = event.sequence();
        let EventPayload::Runtime(RuntimePayload::FactSnapshot(payload)) = event.payload() else {
            return Err(runtime_fact_replay_failed(
                sequence,
                "payload is not runtime.fact_snapshot",
            ));
        };
        let snapshot = payload.snapshot().clone();
        snapshot.validate().map_err(|error| {
            runtime_fact_replay_failed(
                sequence,
                &RuntimeFactError::Invalid { code: error.code() }.to_string(),
            )
        })?;
        self.floor = if snapshot.part > 1 {
            snapshot.snapshot_id
        } else {
            0
        };
        Ok(Some((sequence, snapshot)))
    }
}

#[cfg(test)]
thread_local! {
    /// Workflow #382 H-5 G15 (test plan v2.2 §3.6, seam I5), test builds only: what the last
    /// runtime-fact recovery on this thread read after the snapshot set it replayed: the first
    /// sequence it read from and the number of runtime-fact events it read there.
    static LAST_RUNTIME_FACT_REPLAY: std::cell::Cell<Option<(u64, usize)>> =
        const { std::cell::Cell::new(None) };
}

/// Test builds only: takes what the last runtime-fact recovery on this thread read after its
/// snapshot set (`LAST_RUNTIME_FACT_REPLAY`).
#[cfg(test)]
pub(super) fn take_last_runtime_fact_replay() -> Option<(u64, usize)> {
    LAST_RUNTIME_FACT_REPLAY.with(std::cell::Cell::take)
}

/// Rebuilds the store from the newest complete `runtime.fact_snapshot` set plus every
/// `runtime.fact_recorded` / `runtime.fact_invalidated` appended after its last part, in
/// ledger order (Workflow #308 5d-1). The set is searched backwards from the ledger tail;
/// every incomplete set passed over is recorded as one `runtime.lifecycle_observed`
/// `fact_snapshot_set_skipped`. Without a complete set every record event is replayed. The
/// record events are read through the ledger's head in pages of at most `page_events` events
/// (#422 LN-8c; the start passes `GlobalLedger::history_page_events`). On owner takeover,
/// device-bound instance facts are then invalidated, ledger first. Returns the store and
/// whether it is dirty.
pub(super) fn recover_runtime_fact_store(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    owner_epoch: actingcommand_contract::OwnerEpoch,
    takeover: bool,
    now_unix_ms: u64,
    page_events: usize,
) -> RuntimeHostResult<(RuntimeFactStore, bool)> {
    let mut store = RuntimeFactStore::new();
    let mut newest_first = SnapshotEventsNewestFirst {
        ledger,
        upper: ledger
            .latest_sequence()
            .map_err(|_| ledger_error(HostLocation::RecoverRuntimeFacts))?,
        window: RUNTIME_FACT_SNAPSHOT_SEARCH_WINDOW,
        floor: 0,
        buffered: Vec::new(),
    };
    let search = newest_complete_runtime_fact_snapshot_set(|| newest_first.next())?;
    for skipped in &search.skipped {
        let draft = events.draft(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            events.system_links()?,
            RuntimePayloadDraft::lifecycle_observed(
                owner_epoch,
                RuntimeLifecyclePhase::FactSnapshotSetSkipped {
                    snapshot_id: skipped.snapshot_id,
                    parts_found: skipped.parts_found,
                    parts: skipped.parts,
                },
                AuditInput::new(),
            ),
        )?;
        let draft = events.sanitize(draft)?;
        ledger
            .append(draft)
            .map_err(|_| ledger_error(HostLocation::AppendRuntimeLifecycleObserved))?;
    }
    let mut from_sequence: u64 = 1;
    if let Some(set) = &search.set {
        // Part 1 replaces the empty store; the later parts' records join it in part order.
        for (index, (sequence, part)) in set.iter().enumerate() {
            let replayed = if index == 0 {
                store.replay(part).map(|_| ())
            } else {
                part.records
                    .iter()
                    .try_for_each(|record| store.record(record.clone()).map(|_| ()))
            };
            replayed.map_err(|error| runtime_fact_replay_failed(*sequence, &error.to_string()))?;
        }
        if let Some((last, _)) = set.last() {
            from_sequence = last
                .checked_add(1)
                .ok_or_else(|| runtime_fact_replay_failed(*last, "ledger sequence overflow"))?;
        }
    }
    // #422 LN-8c (LEAN-L model §7.1 A3): without a set every record event of the history is
    // read, so one query grew with the history (8 424 events on the 1M-record synthetic
    // ledger). The events after the set are read through the head in pages pinned to it: no
    // writer command returns more than one page, and the events are those one query at that
    // head returns, in ledger order.
    let through = ledger
        .latest_sequence()
        .map_err(|_| ledger_error(HostLocation::RecoverRuntimeFacts))?;
    let appended = crate::recovery_read::read_pages_after(
        ledger,
        &EventQuery {
            from_sequence: Some(from_sequence),
            origin_module: Some(OriginModule::RuntimeFacts),
            ..EventQuery::default()
        },
        from_sequence.saturating_sub(1),
        through,
        page_events,
    )
    .map_err(|_| ledger_error(HostLocation::RecoverRuntimeFacts))?;
    #[cfg(test)]
    LAST_RUNTIME_FACT_REPLAY.with(|last| last.set(Some((from_sequence, appended.len()))));
    for event in &appended {
        let sequence = event.sequence();
        match event.payload() {
            EventPayload::Runtime(RuntimePayload::FactRecorded(payload)) => {
                store
                    .record(payload.record().clone())
                    .map_err(|error| runtime_fact_replay_failed(sequence, &error.to_string()))?;
            }
            EventPayload::Runtime(RuntimePayload::FactInvalidated(payload)) => {
                let invalidation = payload.invalidation();
                store
                    .invalidate(
                        &invalidation.scope,
                        &invalidation.key,
                        invalidation.reason,
                        invalidation.at_unix_ms,
                    )
                    .map_err(|error| runtime_fact_replay_failed(sequence, &error.to_string()))?;
            }
            // A part of an incomplete set passed over above: the record events around it
            // already carry its content.
            EventPayload::Runtime(RuntimePayload::FactSnapshot(_)) => {}
            _ => {
                return Err(runtime_fact_replay_failed(
                    sequence,
                    "unexpected event under origin module runtime-facts",
                ));
            }
        }
    }
    let dirty = if takeover {
        append_takeover_invalidations(ledger, events, &mut store, now_unix_ms)?
    } else {
        false
    };
    Ok((store, dirty))
}

/// Appends `runtime.fact_invalidated` (reason `runtime_takeover`) for every
/// `device.` / `backend.` / `application.` instance fact and `task.page`, then
/// drops them per instance. Zero matching records append nothing.
fn append_takeover_invalidations(
    ledger: &GlobalLedger,
    events: &RuntimeEvents,
    store: &mut RuntimeFactStore,
    at_unix_ms: u64,
) -> RuntimeHostResult<bool> {
    let mut targets: BTreeMap<InstanceId, Vec<String>> = BTreeMap::new();
    for record in store.records() {
        if let RuntimeFactScope::Instance { instance_id } = &record.scope
            && describes_the_device(&record.key)
        {
            targets
                .entry(*instance_id)
                .or_default()
                .push(record.key.clone());
        }
    }
    if targets.is_empty() {
        return Ok(false);
    }
    for (instance_id, keys) in &targets {
        let links = events
            .system_links()?
            .with_instance_id(events.issuer().issue_registered_instance(*instance_id));
        for key in keys {
            let invalidation = RuntimeFactInvalidation {
                scope: RuntimeFactScope::Instance {
                    instance_id: *instance_id,
                },
                key: key.clone(),
                reason: RuntimeFactInvalidationReason::RuntimeTakeover,
                at_unix_ms,
            };
            let draft = events.draft(
                EventSeverity::Info,
                EventSource::Runtime,
                OriginModule::RuntimeFacts,
                EventActor::Runtime,
                links.clone(),
                RuntimePayloadDraft::fact_invalidated(invalidation, AuditInput::new()),
            )?;
            let draft = events.sanitize(draft)?;
            ledger
                .append(draft)
                .map_err(|_| ledger_error(HostLocation::AppendRuntimeFactInvalidated))?;
        }
        let mut dropped = store.invalidate_instance(
            *instance_id,
            &TAKEOVER_INVALIDATED_FAMILIES,
            RuntimeFactInvalidationReason::RuntimeTakeover,
            at_unix_ms,
        );
        let scope = RuntimeFactScope::Instance {
            instance_id: *instance_id,
        };
        for key in TAKEOVER_INVALIDATED_KEYS {
            // An absent key (`Missing`) is simply not dropped; the comparison below catches desync.
            if let Ok(entry) = store.invalidate(
                &scope,
                key,
                RuntimeFactInvalidationReason::RuntimeTakeover,
                at_unix_ms,
            ) {
                dropped.push(entry);
            }
        }
        // `keys` is in store (key) order; the family and single-key drops are merged into it.
        dropped.sort_by(|left, right| left.key.cmp(&right.key));
        if dropped.iter().map(|entry| &entry.key).ne(keys.iter()) {
            return Err(RuntimeHostError::fatal(
                HostCode::RuntimeFactStoreDesync,
                HostLocation::InvalidateRuntimeFactsOnTakeover,
                RuntimeErrorCode::RuntimeHalted,
            ));
        }
    }
    Ok(true)
}

/// Applies the store's acceptance rules without mutating it. `Some` carries
/// the idempotent outcome for an identical record; `None` means the record
/// would be inserted or would replace an older observation. Workflow #515
/// INSTANCE-FACTS (Fail Loud): a record list over its bound is refused naming
/// the record's key and the bound it passes (`RuntimeFactRecord::with_refusal_values`).
/// A record no snapshot part could carry is refused the same way, naming its key
/// and its bytes against the bound, so the store never holds one a seal would
/// stop the Runtime over.
fn precheck_runtime_fact(
    store: &RuntimeFactStore,
    record: &RuntimeFactRecord,
) -> RuntimeHostResult<Option<RuntimeFactChange>> {
    record.validate_for_append().map_err(|error| {
        let rejection = runtime_fact_rejection(
            &RuntimeFactError::Invalid { code: error.code() },
            HostLocation::RecordRuntimeFact,
        );
        if error.code() == SharedCode::RuntimeFactSnapshotPayloadTooLarge.code()
            || (error.code()
                == actingcommand_contract::codes::SanitizationCode::RuntimeFactRecordListTooLarge
                    .code()
                && record.record_list_excess().is_some())
        {
            rejection.with_outcome_values(|outcome| record.with_refusal_values(outcome))
        } else {
            rejection
        }
    })?;
    match store.get(&record.scope, &record.key) {
        Some(existing) if existing == record => Ok(Some(RuntimeFactChange::Unchanged)),
        Some(existing) if existing.observed_at_unix_ms >= record.observed_at_unix_ms => {
            Err(runtime_fact_rejection(
                &RuntimeFactError::Stale {
                    existing_observed_at_unix_ms: existing.observed_at_unix_ms,
                },
                HostLocation::RecordRuntimeFact,
            ))
        }
        Some(_) => Ok(None),
        None if store.len() >= MAX_RUNTIME_FACTS => Err(runtime_fact_rejection(
            &RuntimeFactError::CapacityExceeded {
                limit: MAX_RUNTIME_FACTS,
            },
            HostLocation::RecordRuntimeFact,
        )),
        None => Ok(None),
    }
}

const fn runtime_fact_code(error: &RuntimeFactError) -> Code {
    match error {
        RuntimeFactError::Invalid { code } => *code,
        RuntimeFactError::Stale { .. } => HostCode::RuntimeFactStale.code(),
        RuntimeFactError::CapacityExceeded { .. } => HostCode::RuntimeFactCapacityExceeded.code(),
        RuntimeFactError::Missing => HostCode::RuntimeFactMissing.code(),
    }
}

/// A store rule refused the change before anything was appended.
fn runtime_fact_rejection(
    error: &RuntimeFactError,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    RuntimeHostError::request(
        runtime_fact_code(error),
        operation,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_native_detail(error.to_string())
}

/// The store refused a change that was already appended: memory and ledger disagree.
fn runtime_fact_desync(
    error: &RuntimeFactError,
    operation: impl Into<Location>,
) -> RuntimeHostError {
    RuntimeHostError::fatal(
        HostCode::RuntimeFactStoreDesync,
        operation,
        RuntimeErrorCode::RuntimeHalted,
    )
    .with_native_detail(format!("{}: {error}", runtime_fact_code(error)))
}

/// Our own ledger holds a runtime-facts event the store refuses to replay.
fn runtime_fact_replay_failed(sequence: u64, detail: &str) -> RuntimeHostError {
    RuntimeHostError::fatal(
        SharedCode::RuntimeFactReplayFailed,
        HostLocation::RecoverRuntimeFacts,
        RuntimeErrorCode::RuntimeHalted,
    )
    .with_native_detail(format!("sequence {sequence}: {detail}"))
}
