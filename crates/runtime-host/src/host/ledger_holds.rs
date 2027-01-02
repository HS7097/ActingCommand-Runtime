// SPDX-License-Identifier: AGPL-3.0-only

//! Ledger holds (Workflow #285, since 0.12.206; `runtime-client` 56; `contracts/ledger-store.md`,
//! "Ledger holds"): a person marks one run, or everything of one application (or of all) from one time
//! to another, to be left where it is, and lets it go again.
//!
//! - **Where they are kept.** The holds are the rows of the runtime fact [`LEDGER_HOLDS_FACT_KEY`], the
//!   only place: each change is one record of the whole list, and a start reads it back with every other
//!   fact. Changes take one lock of their own, so that none is lost to another made at the same time.
//! - **A change.** `LedgerHold` makes one hold, lets one go, or takes in an exported list, all of it or
//!   nothing. A new range is given in time and stored with the ledger's sequences of that time, found by
//!   point reads and taken [`StorageLedgerHolds::widen_records`] wider at each end, since neighbouring
//!   records' times may step back. A hold of a run asks that the ledger has a record of it. What is
//!   refused writes nothing.
//! - **Who asks them.** The frame cleaner, before each of its removals; its round takes the list from
//!   memory when it changed ([`HostShared::take_ledger_holds`]). So a change is in effect from the
//!   cleaner's next round on, and a start's first round has the holds before it removes anything. How
//!   many files they keep is what the cleaner counted ([`LedgerHoldsAtWork::note_held_files`]).
//! - **A row that does not read whole** (another build wrote it) stops neither the cleaner nor the other
//!   holds: it holds as far as it reads, one warning says so, a change of the list leaves it as it is,
//!   and the release of its name takes it away.

use super::frame_retention::{FrameRetention, ledger_failure};
use super::planning::planning_request_failure;
use super::*;
use crate::codes::{ConfigHostLocation, HoldRangeProblem, HostCode, HostLocation, LedgerHoldCode};
use actingcommand_contract::codes::{ContractLocation, SanitizationCode};
use actingcommand_contract::{
    LEDGER_HOLDS_FACT_KEY, LedgerHeld, LedgerHold, LedgerHoldAction, LedgerHoldChange,
    LedgerHoldReason, LedgerHoldRow, LedgerHoldTarget, LedgerHoldView, LedgerHolds,
    ledger_hold_row_name,
};
use actingcommand_runtime_config::StorageLedgerHolds;

const OPERATION: ContractLocation = ContractLocation::LedgerHold;

/// One row of the fact.
type Row = BTreeMap<String, FactScalar>;

/// The lock the changes of the holds take one after another, taken before the facts' write gate and
/// never while another lock is held; and how many files the holds keep, which no restart would miss.
#[derive(Default)]
pub(super) struct LedgerHoldsAtWork {
    gate: Mutex<()>,
    held_files: AtomicU64,
}

impl LedgerHoldsAtWork {
    /// How many files past their age the holds keep, as a round of the frame cleaner left it.
    pub(super) fn note_held_files(&self, held_files: u64) {
        self.held_files.store(held_files, Ordering::Release);
    }
}

/// The holds as the fact has them: its rows, and when its record was observed.
#[derive(Default)]
struct StoredHolds {
    rows: Vec<Row>,
    observed_at_unix_ms: Option<u64>,
}

/// A refused change: `code` with the hold's `name`; nothing was written.
fn refused(code: LedgerHoldCode, name: &str) -> RuntimeHostError {
    RuntimeHostError::request(code, OPERATION, RuntimeErrorCode::InvalidRequest)
        .with_outcome_values(|outcome| outcome.name(name))
}

fn count_of(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// The row of `hold`; one whose members no row carries is the contract's `invalid_arguments`.
fn row_of(hold: &LedgerHold) -> RuntimeHostResult<Row> {
    hold.to_row().map_err(|error| {
        RuntimeHostError::request(error.code(), OPERATION, RuntimeErrorCode::InvalidRequest)
    })
}

/// What a change makes of the rows: the rows after it, the holds it made, let go or took in, and how
/// many of an import's were there already.
struct Changed {
    rows: Vec<Row>,
    holds: Vec<LedgerHold>,
    unchanged: usize,
}

impl HostShared {
    /// `LedgerHold`: Completed with the holds changed, or Denied with the refusal and nothing written;
    /// a failure that stops the Runtime poisons it.
    pub(super) fn ledger_hold(
        &self,
        validated: &ValidatedRuntimeRequest<'_>,
        action: &LedgerHoldAction,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.who_marks(validated, connection_id)
            .and_then(|marked_by| self.change_ledger_holds(action, marked_by))
            .map(|change| OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::LedgerHoldChanged { change },
                failure_outcome: None,
            })
            .map_err(planning_request_failure)
    }

    /// `LedgerHoldView`: every hold, from memory, with the alias its application has now. Records
    /// nothing.
    pub(super) fn ledger_hold_view(&self) -> Result<OperationSuccess, RequestFailure> {
        self.ledger_holds_read()
            .map(|view| OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: None,
                result: RuntimeResult::LedgerHoldsRead { view },
                failure_outcome: None,
            })
            .map_err(planning_request_failure)
    }

    fn ledger_holds_read(&self) -> RuntimeHostResult<LedgerHoldView> {
        const READ: ContractLocation = ContractLocation::LedgerHoldView;
        let limit = count_of(self.ledger_hold_settings()?.max_holds);
        let stored = self.stored_ledger_holds(READ)?;
        let aliases = lock(&self.registered_instances, READ)?
            .values()
            .map(|instance| (instance.instance_id, instance.instance_alias.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut view = LedgerHoldView {
            holds: Vec::new(),
            held_files: self.ledger_holds.held_files.load(Ordering::Acquire),
            unread_rows: 0,
            unread_names: Vec::new(),
            limit,
        };
        for row in &stored.rows {
            match LedgerHold::of_row(row) {
                Some(hold) => {
                    let instance_alias = match &hold.held {
                        LedgerHeld::Range {
                            instance_id: Some(instance_id),
                            ..
                        } => aliases.get(instance_id).cloned(),
                        _ => None,
                    };
                    view.holds.push(LedgerHoldRow {
                        hold,
                        instance_alias,
                    });
                }
                None => {
                    view.unread_rows += 1;
                    view.unread_names
                        .extend(ledger_hold_row_name(row).map(str::to_owned));
                }
            }
        }
        Ok(view)
    }

    /// `storage.ledger_holds.*` in effect. The section passed its check when it was assembled or changed,
    /// so a failure here is an invariant breach; it fails the one request.
    fn ledger_hold_settings(&self) -> RuntimeHostResult<StorageLedgerHolds> {
        lock(&self.runtime_config, ConfigHostLocation::ReadRuntimeConfig)?
            .storage_ledger_holds()
            .map_err(|failure| {
                RuntimeHostError::request(
                    failure.failure_code(),
                    ConfigHostLocation::ReadRuntimeConfig,
                    RuntimeErrorCode::InvalidRequest,
                )
                .with_outcome_values(|outcome| failure.with_values(outcome))
            })
    }

    /// Who makes the change: the word the request's Lab connection declared, else the request's
    /// channel; never anything the caller writes.
    fn who_marks(
        &self,
        validated: &ValidatedRuntimeRequest<'_>,
        connection_id: ConnectionId,
    ) -> RuntimeHostResult<String> {
        let declared = if validated.source() == EventSource::Lab {
            self.connection_channel(connection_id)?
                .and_then(|bound| bound.initiator)
        } else {
            None
        };
        declared
            .map(|initiator| initiator.as_str())
            .or_else(|| validated.channel().map(|bound| bound.channel.as_str()))
            .map(str::to_owned)
            .ok_or_else(|| {
                RuntimeHostError::request(
                    HostCode::ChannelBindingMissing,
                    OPERATION,
                    RuntimeErrorCode::InvalidRequest,
                )
            })
    }

    /// The fact as the store has it: no rows without a record. A record that is no list of rows is no
    /// build's (`invalid_runtime_state_fact`).
    fn stored_ledger_holds(&self, operation: ContractLocation) -> RuntimeHostResult<StoredHolds> {
        let record = lock(&self.runtime_facts, operation)?
            .get(&RuntimeFactScope::Runtime, LEDGER_HOLDS_FACT_KEY)
            .cloned();
        match record {
            None => Ok(StoredHolds::default()),
            Some(RuntimeFactRecord {
                value: ContractFactValue::RecordList(rows),
                observed_at_unix_ms,
                ..
            }) => Ok(StoredHolds {
                rows,
                observed_at_unix_ms: Some(observed_at_unix_ms),
            }),
            Some(_) => Err(RuntimeHostError::request(
                SanitizationCode::InvalidRuntimeStateFact,
                operation,
                RuntimeErrorCode::InvalidRequest,
            )),
        }
    }

    /// One change of the holds under their lock: what it makes of the list is settled whole before
    /// anything is written, and written as one record; a change that changes nothing (an import of holds
    /// that are all there) writes none.
    fn change_ledger_holds(
        &self,
        action: &LedgerHoldAction,
        marked_by: String,
    ) -> RuntimeHostResult<LedgerHoldChange> {
        let StorageLedgerHolds {
            widen_records,
            max_holds: limit,
        } = self.ledger_hold_settings()?;
        let _gate = lock(&self.ledger_holds.gate, OPERATION)?;
        let StoredHolds {
            rows,
            observed_at_unix_ms: previous,
        } = self.stored_ledger_holds(OPERATION)?;
        let now = self.clock.sample()?.unix_ms;
        let changed = match action {
            LedgerHoldAction::Add {
                name,
                target,
                reason,
            } => {
                let asked = (name.as_str(), target, reason);
                self.hold_added(&rows, asked, marked_by, now, widen_records)?
            }
            LedgerHoldAction::Release { name } => hold_released(&rows, name)?,
            LedgerHoldAction::Import { holds } => self.holds_imported(&rows, holds)?,
        };
        let total = changed.rows.len();
        if total > limit && total > rows.len() {
            return Err(RuntimeHostError::request(
                LedgerHoldCode::LimitReached,
                OPERATION,
                RuntimeErrorCode::InvalidRequest,
            )
            .with_outcome_values(|outcome| outcome.count(total).limit_count(limit)));
        }
        if changed.rows != rows {
            self.record_runtime_fact_with_event(RuntimeFactRecord {
                scope: RuntimeFactScope::Runtime,
                key: LEDGER_HOLDS_FACT_KEY.to_owned(),
                value: ContractFactValue::RecordList(changed.rows),
                observed_at_unix_ms: previous
                    .map_or(now, |previous| now.max(previous.saturating_add(1))),
                source: OriginModule::Runtime,
                ttl_ms: None,
            })?;
        }
        Ok(LedgerHoldChange {
            holds: changed.holds,
            unchanged: count_of(changed.unchanged),
            total: count_of(total),
            limit: count_of(limit),
        })
    }

    /// `rows` with one new hold, under a name no row has: of a run the ledger has a record of, or of a
    /// range that is all recorded, `widen_records` wider at each end.
    fn hold_added(
        &self,
        rows: &[Row],
        (name, target, reason): (&str, &LedgerHoldTarget, &LedgerHoldReason),
        marked_by: String,
        now_unix_ms: u64,
        widen_records: u64,
    ) -> RuntimeHostResult<Changed> {
        if row_named(rows, name).is_some() {
            return Err(refused(LedgerHoldCode::NameTaken, name));
        }
        let held = match target {
            LedgerHoldTarget::Run { run_id } => {
                self.require_recorded_run(name, *run_id)?;
                LedgerHeld::Run { run_id: *run_id }
            }
            LedgerHoldTarget::Range {
                instance_alias,
                from_unix_ms,
                to_unix_ms,
            } => {
                let instance_id = instance_alias
                    .as_deref()
                    .map(|alias| self.instance_of_alias(alias))
                    .transpose()?;
                let times = (*from_unix_ms, *to_unix_ms);
                let (from_sequence, to_sequence) =
                    self.recorded_sequences(name, times, now_unix_ms, widen_records)?;
                LedgerHeld::Range {
                    instance_id,
                    from_sequence,
                    to_sequence,
                    from_unix_ms: *from_unix_ms,
                    to_unix_ms: *to_unix_ms,
                }
            }
        };
        let hold = LedgerHold {
            name: name.to_owned(),
            held,
            reason: reason.clone(),
            marked_by,
            marked_at_unix_ms: now_unix_ms,
        };
        let mut rows = rows.to_vec();
        rows.push(row_of(&hold)?);
        Ok(Changed {
            rows,
            holds: vec![hold],
            unchanged: 0,
        })
    }

    /// `rows` with the holds of an import that are not among them, each checked as a new one is but for
    /// its sequences, which it keeps. A name in use by a hold of other contents, a run the ledger has no
    /// record of or a range that begins after its head refuses the whole import.
    fn holds_imported(&self, rows: &[Row], holds: &[LedgerHold]) -> RuntimeHostResult<Changed> {
        let mut changed = Changed {
            rows: rows.to_vec(),
            holds: Vec::new(),
            unchanged: 0,
        };
        let head = self
            .ledger
            .published_head()
            .map_err(|error| ledger_read_error(&error, OPERATION))?;
        for hold in holds {
            match row_named(rows, &hold.name).map(LedgerHold::of_row) {
                Some(Some(known)) if known == *hold => changed.unchanged += 1,
                Some(_) => return Err(refused(LedgerHoldCode::NameTaken, &hold.name)),
                None => {
                    match &hold.held {
                        LedgerHeld::Run { run_id } => {
                            self.require_recorded_run(&hold.name, *run_id)?;
                        }
                        LedgerHeld::Range { from_sequence, .. } if *from_sequence > head => {
                            return Err(range_unrecorded(&hold.name, HoldRangeProblem::AfterHead)
                                .with_more_outcome_values(|outcome| {
                                    outcome.ledger_sequence(*from_sequence).head_sequence(head)
                                }));
                        }
                        LedgerHeld::Range { .. } => {}
                    }
                    changed.rows.push(row_of(hold)?);
                    changed.holds.push(hold.clone());
                }
            }
        }
        Ok(changed)
    }

    fn require_recorded_run(&self, name: &str, run_id: RunId) -> RuntimeHostResult<()> {
        match self.ledger.run_span(run_id).map_err(ledger_failure)? {
            Some(_) => Ok(()),
            None => Err(refused(LedgerHoldCode::RunUnknown, name)),
        }
    }

    /// The sequences the ledger's records of `from..=to` lie in, `widen_records` wider at each end. A
    /// range that ends later than the Runtime's clock, that ends before the ledger's first record or that
    /// no record lies in is refused: what it asks for is not recorded.
    fn recorded_sequences(
        &self,
        name: &str,
        (from_unix_ms, to_unix_ms): (u64, u64),
        now_unix_ms: u64,
        widen_records: u64,
    ) -> RuntimeHostResult<(u64, u64)> {
        let unrecorded = |problem: HoldRangeProblem, at_unix_ms: u64| {
            range_unrecorded(name, problem)
                .with_more_outcome_values(|outcome| outcome.at_unix_ms(at_unix_ms))
        };
        if to_unix_ms > now_unix_ms {
            return Err(unrecorded(HoldRangeProblem::NotOver, to_unix_ms));
        }
        let last = self
            .ledger
            .sequence_at(to_unix_ms)
            .map_err(ledger_failure)?
            .sequence;
        if last == 0 {
            return Err(unrecorded(HoldRangeProblem::BeforeFirstRecord, to_unix_ms));
        }
        // The last record before the range.
        let before = match from_unix_ms.checked_sub(1) {
            None => 0,
            Some(before) => {
                self.ledger
                    .sequence_at(before)
                    .map_err(ledger_failure)?
                    .sequence
            }
        };
        // One record is the last before the range and the last before its end: the next one is later than
        // all of it. Where a clock was set back the two can lie anywhere, `last` before `before` too; then
        // there may be records of it, and the range is taken.
        if before == last {
            return Err(unrecorded(HoldRangeProblem::NoRecord, from_unix_ms));
        }
        let from_sequence = before
            .saturating_add(1)
            .saturating_sub(widen_records)
            .max(1);
        let to_sequence = last.saturating_add(widen_records).max(from_sequence);
        Ok((from_sequence, to_sequence))
    }

    /// The instance registered as `alias`; `instance_unknown` without one.
    fn instance_of_alias(&self, alias: &str) -> RuntimeHostResult<InstanceId> {
        lock(&self.registered_instances, OPERATION)?
            .values()
            .find(|instance| instance.instance_alias == alias)
            .map(|instance| instance.instance_id)
            .ok_or_else(|| {
                RuntimeHostError::request(
                    RuntimeErrorCode::InstanceUnknown,
                    OPERATION,
                    RuntimeErrorCode::InstanceUnknown,
                )
            })
    }

    /// The frame cleaner's look at the holds, at each of its rounds and before the round removes
    /// anything, the first after a start too: it takes the list when its record is another than the one
    /// it read last. Rows that do not read whole hold as far as they read, and one warning counts them,
    /// in the ledger and in the daemon's log ([`Self::say_of_storage`]: no `runtime.failed`, which would
    /// end facts of games); a record that is no list at all, which no build writes, leaves the holds the
    /// cleaner has in effect and is the same warning. Either way the cleaner goes on with everything no
    /// hold covers.
    pub(super) fn take_ledger_holds(
        &self,
        retention: &mut FrameRetention,
    ) -> RuntimeHostResult<()> {
        const CLEANER: HostLocation = HostLocation::MaintainFrameRetention;
        let (observed_at_unix_ms, value) = {
            let facts = lock(&self.runtime_facts, CLEANER)?;
            let record = facts.get(&RuntimeFactScope::Runtime, LEDGER_HOLDS_FACT_KEY);
            let observed_at_unix_ms = record.map(|record| record.observed_at_unix_ms);
            if observed_at_unix_ms == retention.holds_read_at() {
                return Ok(());
            }
            (
                observed_at_unix_ms,
                record.map(|record| record.value.clone()),
            )
        };
        let unread = match value {
            None => {
                retention.take_holds(observed_at_unix_ms, LedgerHolds::default());
                0
            }
            Some(ContractFactValue::RecordList(rows)) => {
                let holds = LedgerHolds::of_rows(&rows);
                let unread = holds.unread.len();
                retention.take_holds(observed_at_unix_ms, holds);
                unread
            }
            Some(_) => {
                retention.keep_holds(observed_at_unix_ms);
                1
            }
        };
        if unread == 0 {
            return Ok(());
        }
        self.say_of_storage(
            Outcome::new(LedgerHoldCode::RowsUnread)
                .operation(CLEANER)
                .fact_key(LEDGER_HOLDS_FACT_KEY)
                .count(unread),
        )
    }
}

#[cfg(test)]
impl RuntimeHost {
    /// The holds the frame cleaner has in effect.
    pub(crate) fn frame_cleaner_holds_for_test(&self) -> RuntimeHostResult<LedgerHolds> {
        const CLEANER: HostLocation = HostLocation::MaintainFrameRetention;
        Ok(lock(&self.shared_ref(CLEANER)?.frame_retention, CLEANER)?
            .as_ref()
            .map(|retention| retention.holds().clone())
            .unwrap_or_default())
    }
}

/// The row of `rows` named `name`, whether or not the rest of it reads.
fn row_named<'a>(rows: &'a [Row], name: &str) -> Option<&'a Row> {
    rows.iter()
        .find(|row| ledger_hold_row_name(row) == Some(name))
}

/// `rows` without the one named `name`, one that does not read whole included.
fn hold_released(rows: &[Row], name: &str) -> RuntimeHostResult<Changed> {
    let (released, rows): (Vec<Row>, Vec<Row>) = rows
        .iter()
        .cloned()
        .partition(|row| ledger_hold_row_name(row) == Some(name));
    if released.is_empty() {
        return Err(refused(LedgerHoldCode::Unknown, name));
    }
    Ok(Changed {
        rows,
        holds: released.iter().filter_map(LedgerHold::of_row).collect(),
        unchanged: 0,
    })
}

/// The time the hold `name` is to keep is not recorded; what it is about the caller adds.
fn range_unrecorded(name: &str, problem: HoldRangeProblem) -> RuntimeHostError {
    refused(LedgerHoldCode::RangeUnrecorded, name)
        .with_more_outcome_values(|outcome| outcome.hold_range_problem(problem))
}
