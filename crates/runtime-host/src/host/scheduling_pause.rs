// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #361 B1: the operator's scheduling pauses survive a restart. The held pauses are
//! the runtime fact `host.scheduling_pause` (scope Runtime, a record list of existing
//! scalars, one row per held pause). A pause or a resume records the rows it leads to before
//! it changes the gate, under one persist gate; a start that is not installer-held restores
//! the gate from the fact before any instance is prepared and records the restored rows
//! again; an installer-held start keeps its transition's pauses and records them.

use super::policy_dispatch::{KeptPause, SchedulingPauseTable};
use super::*;
use crate::codes::{HostCode, HostLocation};
use actingcommand_contract::outcome::{Code, Outcome};
use actingcommand_contract::{
    InstancePauseStage, InstancePauseState, OwnerEpoch, SchedulingPauseReason, SchedulingPauseState,
};

/// The runtime fact holding the operator's scheduling pauses.
pub(crate) const SCHEDULING_PAUSE_FACT_KEY: &str = "host.scheduling_pause";
/// The one member of a pause's row that names the start that restored it and nothing that was set.
pub(crate) const PAUSE_ROW_RESTORED_FROM: &str = "restored_from_owner_epoch";

/// Where a held pause came from: the owner epoch it was set in and, for a restored pause, the
/// owner epoch before the start that restored it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PauseOrigin {
    set_in_owner_epoch: String,
    restored_from_owner_epoch: Option<String>,
}

impl PauseOrigin {
    /// A pause the operator sets in `owner_epoch`.
    pub(super) fn set_in(owner_epoch: OwnerEpoch) -> RuntimeHostResult<Self> {
        Ok(Self {
            set_in_owner_epoch: epoch_text(owner_epoch)?,
            restored_from_owner_epoch: None,
        })
    }
}

/// One persisted row: `scope` (`global` or `instance`), `instance_alias` (instance rows),
/// `pause_reason`, `since_unix_ms`, `set_in_owner_epoch` and, on a restored row,
/// `restored_from_owner_epoch`. PAUSE-EXPIRY: and `expires_at_unix_ms` (`timestamp_ms`) on the row
/// of an instance pause that has a deadline, on no other row, so every other row is as before.
pub(super) fn pause_row(
    instance_alias: Option<&str>,
    pause_reason: &actingcommand_contract::SchedulingPauseReason,
    since_unix_ms: u64,
    expires_at_unix_ms: Option<u64>,
    origin: &PauseOrigin,
) -> BTreeMap<String, FactScalar> {
    let scope = if instance_alias.is_some() {
        "instance"
    } else {
        "global"
    };
    let mut row = BTreeMap::from([
        ("scope".to_owned(), FactScalar::String(scope.to_owned())),
        (
            "pause_reason".to_owned(),
            FactScalar::String(pause_reason.as_str().to_owned()),
        ),
        (
            "since_unix_ms".to_owned(),
            FactScalar::TimestampMs(since_unix_ms),
        ),
        (
            "set_in_owner_epoch".to_owned(),
            FactScalar::String(origin.set_in_owner_epoch.clone()),
        ),
    ]);
    if let Some(alias) = instance_alias {
        row.insert(
            "instance_alias".to_owned(),
            FactScalar::String(alias.to_owned()),
        );
    }
    if let Some(previous) = &origin.restored_from_owner_epoch {
        row.insert(
            PAUSE_ROW_RESTORED_FROM.to_owned(),
            FactScalar::String(previous.clone()),
        );
    }
    if let Some(expires_at_unix_ms) = expires_at_unix_ms {
        row.insert(
            PAUSE_ROW_EXPIRES_AT.to_owned(),
            FactScalar::TimestampMs(expires_at_unix_ms),
        );
    }
    row
}

/// PAUSE-EXPIRY: the member of a pause's row that holds its deadline.
const PAUSE_ROW_EXPIRES_AT: &str = "expires_at_unix_ms";

fn epoch_text(owner_epoch: OwnerEpoch) -> RuntimeHostResult<String> {
    match serde_json::to_value(owner_epoch) {
        Ok(serde_json::Value::String(text)) => Ok(text),
        _ => Err(RuntimeHostError::fatal(
            HostCode::SchedulingPauseEpochEncodeFailed,
            HostLocation::PersistSchedulingPause,
            RuntimeErrorCode::RuntimeHalted,
        )),
    }
}

fn restore_invalid(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::fatal(
        code,
        HostLocation::RestoreSchedulingPauses,
        RuntimeErrorCode::RuntimeHalted,
    )
}

/// A refused record of a pause or resume request: `scheduling_pause_persist_failed` (Failed); a
/// fatal one poisons. Workflow #453 S2 fix 1: the applied row a release records is mapped alike.
pub(super) fn scheduling_pause_persist_failure(error: RuntimeHostError) -> RequestFailure {
    if error.is_fatal() {
        RequestFailure::poison_without_terminal(error)
    } else {
        RequestFailure::request(
            RuntimeHostError::request(
                HostCode::SchedulingPausePersistFailed,
                HostLocation::PersistSchedulingPause,
                RuntimeErrorCode::LedgerFailure,
            )
            .with_native_detail(format!("{error:?}")),
            RuntimeReceiptState::Failed,
            None,
        )
    }
}

fn row_text<'a>(row: &'a BTreeMap<String, FactScalar>, field: &str) -> RuntimeHostResult<&'a str> {
    match row.get(field) {
        Some(FactScalar::String(value)) => Ok(value),
        _ => Err(restore_invalid(HostCode::SchedulingPauseFactInvalid)),
    }
}

impl HostShared {
    /// Records `table`'s held pauses as `host.scheduling_pause`, observed strictly after the
    /// previous record. The caller holds the persist gate.
    pub(super) fn record_scheduling_pauses(
        &self,
        table: &SchedulingPauseTable,
    ) -> RuntimeHostResult<()> {
        let rows = table.persisted_rows()?;
        let now = self.clock.sample()?.unix_ms;
        let previous = lock(
            &self.runtime_facts,
            HostLocation::ReadSchedulingPauseFactClock,
        )?
        .get(&RuntimeFactScope::Runtime, SCHEDULING_PAUSE_FACT_KEY)
        .map(|record| record.observed_at_unix_ms);
        let observed_at_unix_ms = match previous {
            Some(previous) => now.max(previous.checked_add(1).ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::SchedulingPauseFactClockOverflow,
                    HostLocation::PersistSchedulingPause,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })?),
            None => now,
        };
        self.record_runtime_fact_with_event(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: SCHEDULING_PAUSE_FACT_KEY.to_owned(),
            value: ContractFactValue::RecordList(rows),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
    }

    /// The record of a pause or resume request: a refused record fails the request with
    /// `scheduling_pause_persist_failed` (Failed) and leaves the gate unchanged; a fatal one
    /// poisons it.
    pub(super) fn persist_scheduling_pauses(
        &self,
        table: &SchedulingPauseTable,
    ) -> Result<(), RequestFailure> {
        self.record_scheduling_pauses(table)
            .map_err(scheduling_pause_persist_failure)
    }

    /// Workflow #369 E3 (#670 safety net): holds a pause of `instance_alias` with `pause_reason`
    /// at start, after the persisted pauses are restored and before any instance is prepared,
    /// unless the instance is paused already (that pause stays as it is). Records the pauses.
    pub(super) fn hold_instance_pause_at_start(
        &self,
        instance_alias: &str,
        pause_reason: Code,
    ) -> RuntimeHostResult<()> {
        let _persist = lock(
            &self.scheduling_pause_persist_gate,
            HostLocation::HoldStartInstancePause,
        )?;
        let mut prospective =
            lock(&self.scheduling_pause, HostLocation::HoldStartInstancePause)?.clone();
        let since_unix_ms = self.clock.sample()?.unix_ms;
        if !prospective.hold_instance_at_start(
            instance_alias,
            pause_reason,
            since_unix_ms,
            PauseOrigin::set_in(self.owner_epoch)?,
        )? {
            return Ok(());
        }
        self.record_scheduling_pauses(&prospective)?;
        *lock(&self.scheduling_pause, HostLocation::HoldStartInstancePause)? = prospective;
        Ok(())
    }

    /// Workflow #453 S2 (`contracts/scheduling-pause.md`, "Pauses held at a first start"):
    /// [`Self::hold_instance_pause_at_start`] with a pause reason name, `instance.added` for an
    /// entry that declares `start_paused`. Returns whether it held one; a pause the instance holds
    /// already, of any reason, stays exactly as it is and nothing is recorded for it.
    pub(super) fn hold_named_instance_pause_at_start(
        &self,
        instance_alias: &str,
        pause_reason: &SchedulingPauseReason,
    ) -> RuntimeHostResult<bool> {
        let _persist = lock(
            &self.scheduling_pause_persist_gate,
            HostLocation::HoldStartInstancePause,
        )?;
        let mut prospective =
            lock(&self.scheduling_pause, HostLocation::HoldStartInstancePause)?.clone();
        let since_unix_ms = self.clock.sample()?.unix_ms;
        if !prospective.hold_named_instance_at_start(
            instance_alias,
            pause_reason.clone(),
            since_unix_ms,
            PauseOrigin::set_in(self.owner_epoch)?,
        )? {
            return Ok(false);
        }
        self.record_scheduling_pauses(&prospective)?;
        *lock(&self.scheduling_pause, HostLocation::HoldStartInstancePause)? = prospective;
        Ok(true)
    }

    /// A failed instance pause stage: the persisted pauses without the instance, then the gate
    /// lifted; both are attempted and the first failure is returned. PAUSE-EXPIRY: only while the
    /// pause the failed request set is still held at its `revision`, read under the persist gate
    /// (`true`); one a person's pause displaced or its deadline lifted meanwhile is no longer that
    /// request's, and nothing is lifted or recorded (`false`). Fix round 1 (the review's F1): the
    /// note of how that pause ended is dropped then, its request answering its own failure. Since
    /// 0.12.197 with `gave_way`, the pause the failed one took the place of, that pause takes its
    /// place again in the lift's stead (`realtime/run_out.rs`, `put_run_out_back`), in the record and
    /// under the one lock of the change: no reader finds the instance without a pause between them.
    pub(super) fn lift_failed_instance_pause(
        &self,
        instance_alias: &str,
        revision: u64,
        gave_way: Option<&KeptPause>,
    ) -> RuntimeHostResult<bool> {
        let end = |table: &mut SchedulingPauseTable| match gave_way {
            Some(kept) => table.put_back(instance_alias, kept),
            None => table.lift_instance(instance_alias).map(|_| ()),
        };
        let _persist = lock(
            &self.scheduling_pause_persist_gate,
            HostLocation::PersistFailedInstancePause,
        )?;
        let mut prospective = {
            let mut table = lock(
                &self.scheduling_pause,
                HostLocation::LiftFailedInstancePause,
            )?;
            if !table.holds_instance_at(instance_alias, revision) {
                table.take_end(instance_alias, revision);
                return Ok(false);
            }
            table.clone()
        };
        end(&mut prospective)?;
        let recorded = self.record_scheduling_pauses(&prospective);
        lock(
            &self.scheduling_pause,
            HostLocation::LiftFailedInstancePause,
        )
        .and_then(|mut table| end(&mut table))
        .and(recorded)
        .map(|()| true)
    }

    /// Restores the persisted pauses at start, before any instance is prepared, and returns
    /// one line per restored or dropped pause for the daemon's stdout. The start reads
    /// `host.scheduling_pause`: the global pause comes back at revision 1, an instance pause at
    /// revision 1 with stage `released` (the device is left as it is), each with its reason and
    /// `since`; a pause of an alias no longer registered is dropped. The restored rows are
    /// recorded again with `restored_from_owner_epoch`, which is the ledger record of the restore
    /// and of every dropped row. A ledger without the fact restores nothing. Workflow #434
    /// LAB-6S4a (0.12.63): the installer-held start, which kept the pauses its transition
    /// restored, is gone; every start reads the fact. PAUSE-EXPIRY (`contracts/scheduling-pause.md`,
    /// "Persistence and expiry"): an instance pause whose row carries a deadline that the Runtime's
    /// clock has reached is not restored (`scheduling_pause_expired`, its line and one record under
    /// the instance's fresh system links); one whose deadline is still ahead comes back with it, and
    /// the lease sweep lifts it then. A global row that carries a deadline is a malformed fact. Since
    /// 0.12.197 the holds of a realtime takeover that nobody handed over come back past their deadline
    /// too, for the look at its battle (`battle_outlasts_deadline`).
    pub(super) fn restore_scheduling_pauses(
        &self,
        previous_owner_epoch: Option<OwnerEpoch>,
    ) -> RuntimeHostResult<Vec<Outcome>> {
        let _persist = lock(
            &self.scheduling_pause_persist_gate,
            HostLocation::RestoreSchedulingPauses,
        )?;
        let previous = previous_owner_epoch.map(epoch_text).transpose()?;
        let recorded = lock(&self.runtime_facts, HostLocation::ReadSchedulingPauseFact)?
            .get(&RuntimeFactScope::Runtime, SCHEDULING_PAUSE_FACT_KEY)
            .cloned();
        let Some(recorded) = recorded else {
            return Ok(Vec::new());
        };
        if recorded.source != OriginModule::Runtime {
            return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
        }
        let ContractFactValue::RecordList(rows) = &recorded.value else {
            return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
        };
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        // PAUSE-EXPIRY: the Runtime's clock, read only when a row carries a deadline.
        let now_unix_ms = if rows
            .iter()
            .any(|row| row.contains_key(PAUSE_ROW_EXPIRES_AT))
        {
            Some(self.clock.sample()?.unix_ms)
        } else {
            None
        };
        let registered = lock(
            &self.registered_instances,
            HostLocation::ReadSchedulingPauseScopes,
        )?
        .values()
        .map(|instance| (instance.instance_alias.clone(), instance.instance_id()))
        .collect::<BTreeMap<_, _>>();
        let mut table = lock(
            &self.scheduling_pause,
            HostLocation::ReadSchedulingPauseTable,
        )?
        .clone();
        // Workflow #378 A6a: one outcome per pause, which actingd writes as a daemon line.
        let mut lines = Vec::with_capacity(rows.len());
        // PAUSE-EXPIRY: the pauses not restored because their deadline has come, with their
        // instance, whose records follow the restore's own fact record.
        let mut expired = Vec::new();
        for row in rows {
            let pause_reason = SchedulingPauseReason::new(row_text(row, "pause_reason")?)
                .map_err(|_| restore_invalid(HostCode::SchedulingPauseFactInvalid))?;
            let since_unix_ms = match row.get("since_unix_ms") {
                Some(FactScalar::TimestampMs(value)) => *value,
                _ => {
                    return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
                }
            };
            let expires_at_unix_ms = match row.get(PAUSE_ROW_EXPIRES_AT) {
                None => None,
                Some(FactScalar::TimestampMs(value)) => Some(*value),
                Some(_) => {
                    return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
                }
            };
            let origin = PauseOrigin {
                set_in_owner_epoch: row_text(row, "set_in_owner_epoch")?.to_owned(),
                restored_from_owner_epoch: previous.clone(),
            };
            match row_text(row, "scope")? {
                "global" => {
                    if table.holds_global() || expires_at_unix_ms.is_some() {
                        return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
                    }
                    let state = SchedulingPauseState {
                        revision: 1,
                        pause_reason,
                        since_unix_ms,
                    };
                    state
                        .validate()
                        .map_err(|_| restore_invalid(HostCode::SchedulingPauseFactInvalid))?;
                    table.set_global(state, origin);
                    lines.push(
                        Outcome::new(HostCode::SchedulingPauseRestored).at_unix_ms(since_unix_ms),
                    );
                }
                "instance" => {
                    let alias = row_text(row, "instance_alias")?;
                    let Some(instance_id) = registered.get(alias).copied() else {
                        lines.push(Outcome::new(HostCode::SchedulingPauseDropped).alias(alias));
                        continue;
                    };
                    if table.holds_instance(alias) {
                        return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
                    }
                    if let Some(deadline) = expires_at_unix_ms
                        && let Some(now) = now_unix_ms.filter(|now| deadline <= *now)
                        && !self.battle_outlasts_deadline(
                            instance_id,
                            (&pause_reason, deadline),
                            now,
                        )?
                    {
                        let outcome = Outcome::new(HostCode::SchedulingPauseExpired)
                            .alias(alias)
                            .pause_reason(pause_reason.as_str())
                            .due_at_unix_ms(deadline)
                            .pause_stage(InstancePauseStage::Released);
                        lines.push(outcome.clone());
                        expired.push((instance_id, outcome));
                        continue;
                    }
                    let state = InstancePauseState {
                        revision: 1,
                        pause_reason,
                        since_unix_ms,
                        stage: InstancePauseStage::Released,
                        pause_mode: None,
                        in_the_way: Vec::new(),
                        expires_at_unix_ms: None,
                    };
                    state
                        .validate()
                        .map_err(|_| restore_invalid(HostCode::SchedulingPauseFactInvalid))?;
                    table.set_instance(alias, state, origin);
                    if let Some(deadline) = expires_at_unix_ms {
                        table.set_expiry(alias, deadline);
                    }
                    lines.push(
                        Outcome::new(HostCode::SchedulingPauseRestored)
                            .alias(alias)
                            .at_unix_ms(since_unix_ms),
                    );
                }
                _ => {
                    return Err(restore_invalid(HostCode::SchedulingPauseFactInvalid));
                }
            }
        }
        self.record_scheduling_pauses(&table)?;
        *lock(
            &self.scheduling_pause,
            HostLocation::RestoreSchedulingPauses,
        )? = table;
        // PAUSE-EXPIRY: no request's links are kept for a pause a start did not restore.
        for (instance_id, outcome) in expired {
            self.record_pause_moment(self.pause_record_links(None, instance_id), outcome);
        }
        Ok(lines)
    }
}
