// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5 steps 1 to 3, §11.6 X1 and X2): the
//! start's read of the index table. It reads the rows of one role whose key starts with one of the
//! prefixes, point-reads the record each row names by its sequence, and checks that the row names
//! that record: the same event id, a key the record carries in that role, and the record's hash as
//! the row's `value_sha256`. A row that disagrees is `ledger_tag_index_mismatch` (fatal): an
//! invariant of persisted state is broken and would recur at every start. The read volume is the
//! rows plus as many point reads, whatever the ledger's length.
//!
//! Since 0.12.206 it is several writer commands, so that no number of rows makes one that the read
//! budget (`ledger_observer.read_budget_ms`) stops, and the writer's other work goes on between two
//! of them: the first lists the rows, from the index table alone; each further one reads the records
//! of [`INDEX_BATCH_ROWS`] of them at most, fewer than a read visits before it looks at its clock.
//! The answer is the one of the first command's position, whatever is written meanwhile: no later
//! command looks at the index, and a row names its record by sequence, event id and hash, which no
//! later record has. (An artifact's availability alone is told as of the record's own command; no
//! record this is asked for names an artifact.)
//!
//! That takes it that nobody deletes or rewrites a record while the ledger is open. Nobody does: a
//! reclaim writes a new database beside a stopped ledger's (`sqlite/reclaim/mod.rs`). Should one ever
//! work on an open ledger, this read has to change with it: a key that gets a new record after the
//! rows were listed leaves the listed one named by no row, and if that one is then deleted before its
//! batch is read, the read stops with `ledger_tag_index_mismatch` although nothing is damaged.

use super::read_work::{READ_BUDGET_CHECK_ROWS, ReadWork};
use super::storage::{DurableStorage, EventStore};
use super::{GlobalLedger, GlobalLedgerError, GlobalLedgerResult, WriterCommand};
use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use actingcommand_contract::EventQuery;

/// The rows whose records one writer command reads at most: one fewer than a read visits between two
/// looks at its clock, so that the command ends before the budget is looked at.
pub(super) const INDEX_BATCH_ROWS: usize = READ_BUDGET_CHECK_ROWS - 1;

/// A role of `ledger_index` the start reads (§11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LedgerIndexRole {
    /// The tagged keys; each row's record is the key's current value.
    State,
    /// The committed intents without a result (X1); the key is the intent's event id.
    Open,
    /// `last_start`, `last_close`, `last_fatal` and `tagged_state_enabled` (X2, LN-4).
    Lifecycle,
}

impl LedgerIndexRole {
    /// The value of the table's `role` column.
    pub(super) const fn column(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Open => "open",
            Self::Lifecycle => "lifecycle",
        }
    }
}

/// One index row and the record it names, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerIndexRecord {
    pub key: String,
    pub event: PersistedEvent,
}

/// The checked rows of one read in (sequence, key) order, and the ledger's latest sequence when the
/// rows were listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerIndexRecords {
    pub through_sequence: u64,
    pub records: Vec<LedgerIndexRecord>,
}

/// One row as the store holds it, with the hash of the ledger row its sequence names once that row
/// was looked up (none when no ledger row has that sequence).
pub(super) struct StoredIndexRow {
    pub(super) sequence: u64,
    pub(super) key: String,
    pub(super) event_id: String,
    pub(super) value_sha256: String,
    pub(super) record_sha256: Option<String>,
}

/// The rows of `role` one writer command listed, and the ledger's latest sequence in that command.
pub(super) struct LedgerIndexList {
    role: LedgerIndexRole,
    through_sequence: u64,
    rows: Vec<StoredIndexRow>,
}

impl<B: DurableStorage> EventStore<B> {
    /// The rows of `role` whose key starts with one of `prefixes`, from the index table alone: no
    /// record is read. A store that keeps no index answers `ledger_selection_query_unsupported`.
    pub(super) fn index_list(
        &self,
        role: LedgerIndexRole,
        prefixes: &[String],
    ) -> GlobalLedgerResult<LedgerIndexList> {
        let rows = self.backend.index_rows(role, prefixes).unwrap_or_else(|| {
            Err(GlobalLedgerError::request(
                LedgerCode::SelectionQueryUnsupported.code(),
                LedgerLocation::LedgerIndexRows.location(),
            ))
        })?;
        Ok(LedgerIndexList {
            role,
            through_sequence: self.latest_sequence(),
            rows,
        })
    }

    /// The checked records `rows` of `role` name, in the rows' order. Each row counts on `work` and is
    /// a step of its own for the probe that looks for a stuck writer (§9.1).
    pub(super) fn index_records(
        &self,
        role: LedgerIndexRole,
        rows: Vec<StoredIndexRow>,
        work: &ReadWork,
    ) -> GlobalLedgerResult<Vec<LedgerIndexRecord>> {
        let operation = LedgerLocation::LedgerIndexRows.location();
        let mut records = Vec::with_capacity(rows.len());
        for mut row in rows {
            self.read_went_on(work);
            row.record_sha256 = self.backend.record_hash(row.sequence)?;
            let event = self
                .query_within(
                    &EventQuery {
                        from_sequence: Some(row.sequence),
                        to_sequence: Some(row.sequence),
                        ..EventQuery::default()
                    },
                    work,
                    operation,
                )?
                .into_iter()
                .next();
            match event {
                Some(event)
                    if super::index::id_text(event.event_id()).as_deref()
                        == Some(row.event_id.as_str())
                        && row.record_sha256.as_deref() == Some(row.value_sha256.as_str())
                        && super::index::row_names_record(role, &row.key, &event) =>
                {
                    records.push(LedgerIndexRecord {
                        key: row.key,
                        event,
                    });
                }
                _ => return Err(index_mismatch(role, &row)),
            }
        }
        Ok(records)
    }
}

/// `ledger_tag_index_mismatch`: `row` of `role` does not name the record at its sequence.
pub(super) fn index_mismatch(role: LedgerIndexRole, row: &StoredIndexRow) -> GlobalLedgerError {
    GlobalLedgerError::fatal(
        LedgerCode::LedgerTagIndexMismatch.code(),
        LedgerLocation::LedgerIndexRows.location(),
    )
    .with_detail(format!(
        "role={} key={} sequence={} event_id={} value_sha256={} record_sha256={}",
        role.column(),
        row.key,
        row.sequence,
        row.event_id,
        row.value_sha256,
        row.record_sha256.as_deref().unwrap_or("-"),
    ))
}

impl GlobalLedger {
    /// Workflow #422 LN-4 (`contracts/ledger-observer.md` §11.5 steps 1 to 3): the records the
    /// index rows of `role` name whose key starts with one of `prefixes`, each checked against
    /// its row, in (sequence, key) order, with the latest sequence when the rows were listed.
    /// The writer commits everything captured before the listing first, as for every read.
    ///
    /// Since 0.12.206 the rows are listed by one writer command and their records read by further
    /// ones, a few at a time: however many rows there are and however slowly they are read, no read
    /// budget stops it, and the writer does its other work in between. What is written meanwhile is
    /// not in the answer.
    pub fn index_records(
        &self,
        role: LedgerIndexRole,
        prefixes: &[&str],
    ) -> GlobalLedgerResult<LedgerIndexRecords> {
        let list = self.index_list(role, prefixes)?;
        self.listed_records(list)
    }

    /// The first command of [`Self::index_records`]: the rows.
    pub(super) fn index_list(
        &self,
        role: LedgerIndexRole,
        prefixes: &[&str],
    ) -> GlobalLedgerResult<LedgerIndexList> {
        self.index_command(|response| WriterCommand::IndexList {
            role,
            prefixes: prefixes.iter().map(|prefix| (*prefix).to_owned()).collect(),
            response,
        })
    }

    /// The further commands of [`Self::index_records`]: the records `list` names.
    pub(super) fn listed_records(
        &self,
        list: LedgerIndexList,
    ) -> GlobalLedgerResult<LedgerIndexRecords> {
        let LedgerIndexList {
            role,
            through_sequence,
            rows,
        } = list;
        let mut records = Vec::with_capacity(rows.len());
        let mut rows = rows.into_iter().peekable();
        while rows.peek().is_some() {
            let batch = rows.by_ref().take(INDEX_BATCH_ROWS).collect::<Vec<_>>();
            records.extend(self.index_command(|response| WriterCommand::IndexRecords {
                role,
                rows: batch,
                response,
            })?);
        }
        records.sort_by(|left, right| {
            (left.event.sequence(), left.key.as_str())
                .cmp(&(right.event.sequence(), right.key.as_str()))
        });
        Ok(LedgerIndexRecords {
            through_sequence,
            records,
        })
    }

    /// Sends one command of an index read and waits for its answer.
    fn index_command<T>(
        &self,
        command: impl FnOnce(std::sync::mpsc::SyncSender<GlobalLedgerResult<T>>) -> WriterCommand,
    ) -> GlobalLedgerResult<T> {
        let operation = LedgerLocation::LedgerIndexRows.location();
        let (response, receiver) = std::sync::mpsc::sync_channel(1);
        let sender = self.sender.as_ref().ok_or_else(|| {
            GlobalLedgerError::fatal(LedgerCode::WriterUnavailable.code(), operation)
        })?;
        super::send_command(sender, command(response), operation)?;
        self.receive_reply(receiver, operation)?
    }
}
