// SPDX-License-Identifier: AGPL-3.0-only

//! Since 0.12.205 (`contracts/ledger-store.md`, "A report's reads"): the reads of a report that
//! runs beside the Runtime and answers by its deadline with what it read (`actingd suspended`).
//! Its selected opening read one statement per selection over the whole history and looked at its
//! deadline only between two rows, so on a long ledger it ran past the deadline inside a
//! statement's first step and then answered nothing. Now:
//!
//! - **The opening** ([`LedgerReportReader::open`]) pins one head: the format and the views, the
//!   keyed meta row (head, head hash, `ready` marker), the stored rows ending at the head, the head
//!   row and the row of the latest time, each authenticated, and the rows of the index table
//!   (`ledger_index`) the report names. The contiguity of the history is not read (`COUNT` walks
//!   every row; the background re-check and `ledger-maintenance verify --full` prove it), nor any
//!   other row.
//! - **Each further read** is one short read transaction, at the pinned head whatever the writer
//!   committed since (the history's tables are only ever appended to): a page of one record type in
//!   one order, the records at given sequences, a run's own records, or a policy task's dispatches
//!   by the run index. Every record is authenticated on its own with its link and artifact rows.
//!   Every statement is driven by an index with a sequence bound or a key, so what a read costs
//!   follows the records it returns and not the history's length.
//! - **The deadline** is looked at between two rows and, inside a statement, every
//!   `check_vm_steps` SQLite steps (`StatementBound`), so a statement ends within one check of it.
//!   A read the deadline stops keeps the pages read before it and says so
//!   ([`LedgerReportEnd::DeadlinePassed`]); it is never an error.

use super::offline::{deadline_work, in_read};
use super::{
    EVENT_COLUMNS, HistorySelection, RANGE_CHUNK_ROWS, ReadBudget, SqlRow, authenticated_head,
    decode, encode, failure, history_statement, read_latest_time, read_rows_bound,
    read_statement_records_within, refuse_unsupported_format, rows_end_at, run_facts,
    stored_record_hash, views,
};
use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use crate::global::index::{id_text, row_names_record};
use crate::global::index_read::{
    LedgerIndexRecord, LedgerIndexRole, StoredIndexRow, index_mismatch,
};
use crate::global::read_work::DEFAULT_READ_CHECK_VM_STEPS;
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::{EventQuery, EventType, FrameId, RunId};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::Connection;
use rusqlite::types::Value as SqlValue;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

/// The SQLite steps between two looks at the deadline inside a statement, unless a caller names
/// another number: the factory value of `ledger_observer.read_check_vm_steps`.
pub const DEFAULT_REPORT_CHECK_VM_STEPS: u32 = DEFAULT_READ_CHECK_VM_STEPS;

/// The rows of `ledger_index` of a role whose key is in a range, by the table's own key, each with
/// the record hash of the ledger row it names.
const INDEX_ROWS: &str = "SELECT i.sequence,i.key,i.event_id,i.value_sha256,e.record_sha256 FROM ledger_index i LEFT JOIN ledger_events e ON e.sequence=i.sequence WHERE i.role=?1 AND i.key>=?2 AND i.key<?3 ORDER BY i.key";

/// The dispatch intents of a policy task in a range of sequences, newest first, by the run index's
/// key index (Workflow #468 S1, `contracts/ledger-observer.md` §11.9).
const TASK_DISPATCHES: &str = "SELECT sequence FROM ledger_run_facts INDEXED BY ledger_run_facts_key WHERE kind='dispatch' AND key=?1 AND sequence>=?2 AND sequence<?3 ORDER BY sequence DESC LIMIT ?4";

/// How a report's read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerReportEnd {
    /// It read everything it was asked for, or its caller asked for no more.
    Whole,
    /// The deadline passed first; what was read before it is kept.
    DeadlinePassed,
}

/// The records one read of a report returns, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReportRows<T> {
    pub rows: Vec<T>,
    pub end: LedgerReportEnd,
}

/// The order of a walk ([`LedgerReportReader::walk`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerReportOrder {
    NewestFirst,
    OldestFirst,
}

/// The records a walk reads: those of `event_type` with `after < sequence <= through`, in pages of
/// at most `page_rows`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerReportWalk {
    pub event_type: EventType,
    pub after: u64,
    pub through: u64,
    pub order: LedgerReportOrder,
    pub page_rows: usize,
}

/// The link the records of [`LedgerReportReader::linked_records`] have in common.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedgerReportLink {
    Run(RunId),
    Frame(FrameId),
}

/// The newest dispatch intents of a policy task below a bound, as a run index that reaches the bound
/// names them ([`LedgerReportReader::task_dispatches`]): no other dispatch of the task lies between
/// the bound and the last of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerTaskDispatches {
    /// Their sequences, newest first.
    pub sequences: Vec<u64>,
    /// Whether the task has no dispatch before them when fewer were read than asked for: false when
    /// the run index does not hold the ledger's rows from its first record on, so that an earlier
    /// one may be missing.
    pub whole: bool,
}

/// What the opening read.
struct Opened {
    head: u64,
    head_time_unix_ms: Option<u64>,
    latest_time_unix_ms: Option<u64>,
    index: Vec<(LedgerIndexRole, StoredIndexRow)>,
}

/// A report's reader of one SQLite root at one head (see the module's documentation). It writes
/// nothing, takes no lock and holds no read transaction between two reads.
pub struct LedgerReportReader {
    database: Arc<RuntimeDatabase>,
    deadline: Instant,
    check_vm_steps: u32,
    opened: Opened,
}

impl LedgerReportReader {
    /// Pins the ledger of `database` (opened read-only, without the whole-file check) at its head,
    /// with the rows of `index`: for each role and key prefix, every row of the index table of that
    /// role whose key starts with the prefix, as of that head. `None`: `deadline` passed first.
    /// `check_vm_steps` is how often a statement looks at the deadline
    /// ([`DEFAULT_REPORT_CHECK_VM_STEPS`]).
    pub fn open(
        database: Arc<RuntimeDatabase>,
        index: &[(LedgerIndexRole, &str)],
        deadline: Instant,
        check_vm_steps: u32,
    ) -> GlobalLedgerResult<Option<Self>> {
        let opened = bounded(
            &database,
            (deadline, check_vm_steps),
            |connection, budget| open_at_head(&database, connection, index, budget),
        )?;
        Ok(opened.map(|opened| Self {
            database,
            deadline,
            check_vm_steps,
            opened,
        }))
    }

    /// The pinned head.
    pub fn head_sequence(&self) -> u64 {
        self.opened.head
    }

    /// The time of the head row, the last record; `None` for an empty ledger.
    pub fn head_time_unix_ms(&self) -> Option<u64> {
        self.opened.head_time_unix_ms
    }

    /// The ledger's latest time (#411 A24): the maximum `timestamp_unix_ms`, not the last
    /// record's; `None` for an empty ledger.
    pub fn latest_time_unix_ms(&self) -> Option<u64> {
        self.opened.latest_time_unix_ms
    }

    /// Whether the deadline has passed.
    pub fn deadline_passed(&self) -> bool {
        crate::read_deadline_passed(self.deadline)
    }

    /// The records the index rows of `role` whose key starts with `prefix` name, newest first, each
    /// checked against its row as the start checks it (`GlobalLedger::index_records`): a row that
    /// does not name its record is `ledger_tag_index_mismatch`. The rows are those the opening
    /// read.
    pub fn index_records(
        &self,
        role: LedgerIndexRole,
        prefix: &str,
    ) -> GlobalLedgerResult<LedgerReportRows<LedgerIndexRecord>> {
        let mut named = self
            .opened
            .index
            .iter()
            .filter(|(of, row)| *of == role && row.key.starts_with(prefix))
            .map(|(_, row)| row)
            .collect::<Vec<_>>();
        named.sort_by_key(|row| std::cmp::Reverse(row.sequence));
        let mut records = Vec::with_capacity(named.len());
        for chunk in named.chunks(RANGE_CHUNK_ROWS) {
            let sequences = chunk.iter().map(|row| row.sequence).collect::<Vec<_>>();
            let read = self.at(&sequences)?;
            if read.end == LedgerReportEnd::DeadlinePassed {
                return Ok(LedgerReportRows {
                    rows: records,
                    end: read.end,
                });
            }
            let mut events = read
                .rows
                .into_iter()
                .map(|event| (event.sequence(), event))
                .collect::<BTreeMap<_, _>>();
            for row in chunk {
                let event = events
                    .remove(&row.sequence)
                    .filter(|event| {
                        id_text(event.event_id()).as_deref() == Some(row.event_id.as_str())
                            && row.record_sha256.as_deref() == Some(row.value_sha256.as_str())
                            && row_names_record(role, &row.key, event)
                    })
                    .ok_or_else(|| index_mismatch(role, row))?;
                records.push(LedgerIndexRecord {
                    key: row.key.clone(),
                    event,
                });
            }
        }
        Ok(LedgerReportRows {
            rows: records,
            end: LedgerReportEnd::Whole,
        })
    }

    /// The records at `sequences` (each at or below the head, each once), in ledger order within
    /// each statement's chunk of them. A sequence without a record is `ledger_record_missing`.
    pub fn at(&self, sequences: &[u64]) -> GlobalLedgerResult<LedgerReportRows<PersistedEvent>> {
        let mut rows = Vec::with_capacity(sequences.len());
        for chunk in sequences.chunks(RANGE_CHUNK_ROWS) {
            let values = chunk
                .iter()
                .map(|sequence| SqlValue::Integer(encode(*sequence)))
                .collect::<Vec<_>>();
            let Some(read) = self.records(&at_statement(chunk.len()), &values)? else {
                return Ok(LedgerReportRows {
                    rows,
                    end: LedgerReportEnd::DeadlinePassed,
                });
            };
            if read.len() != chunk.len() {
                return Err(failure(
                    LedgerCode::LedgerRecordMissing.code(),
                    LedgerLocation::ReadSqliteRow.location(),
                ));
            }
            rows.extend(read);
        }
        Ok(LedgerReportRows {
            rows,
            end: LedgerReportEnd::Whole,
        })
    }

    /// Reads the records of `walk` page by page, in its order, and hands each page that has a
    /// record to `page`, its records in the walk's order, until `page` answers false or none is
    /// left. Each page is one statement through the event type index, bounded on both sides.
    pub fn walk(
        &self,
        walk: &LedgerReportWalk,
        page: &mut dyn FnMut(Vec<PersistedEvent>) -> bool,
    ) -> GlobalLedgerResult<LedgerReportEnd> {
        let sql = walk_statement(walk.order, walk.page_rows);
        let event_type = SqlValue::Text(views::key(walk.event_type)?);
        let mut after = walk.after;
        let mut through = walk.through.min(self.opened.head);
        while after < through {
            let values = [
                event_type.clone(),
                SqlValue::Integer(encode(after)),
                SqlValue::Integer(encode(through)),
            ];
            let Some(mut read) = self.records(&sql, &values)? else {
                return Ok(LedgerReportEnd::DeadlinePassed);
            };
            let (Some(first), Some(last)) = (
                read.first().map(PersistedEvent::sequence),
                read.last().map(PersistedEvent::sequence),
            ) else {
                break;
            };
            let full = read.len() >= walk.page_rows;
            match walk.order {
                LedgerReportOrder::NewestFirst => {
                    through = first.saturating_sub(1);
                    read.reverse();
                }
                LedgerReportOrder::OldestFirst => after = last,
            }
            if !page(read) || !full {
                break;
            }
        }
        Ok(LedgerReportEnd::Whole)
    }

    /// The records `link` names of one of `event_types` with `after < sequence <= through`, in
    /// ledger order, by the link's index: no record of another run or frame is read. `None`: the
    /// deadline passed first, and nothing of them is kept.
    pub fn linked_records(
        &self,
        link: LedgerReportLink,
        event_types: &[EventType],
        (after, through): (u64, u64),
    ) -> GlobalLedgerResult<Option<Vec<PersistedEvent>>> {
        let (run_id, frame_id) = match link {
            LedgerReportLink::Run(run_id) => (Some(run_id), None),
            LedgerReportLink::Frame(frame_id) => (None, Some(frame_id)),
        };
        let query = EventQuery {
            run_id,
            frame_id,
            event_types: event_types.to_vec(),
            ..EventQuery::default()
        };
        let through = through.min(self.opened.head);
        let mut records = Vec::new();
        let mut cursor = after;
        while cursor < through {
            let (sql, values) = history_statement(
                &HistorySelection::of(&query),
                None,
                (cursor, through),
                RANGE_CHUNK_ROWS,
            )?;
            let Some(read) = self.records(&sql, &values)? else {
                return Ok(None);
            };
            let full = read.len() >= RANGE_CHUNK_ROWS;
            if let Some(last) = read.last() {
                cursor = last.sequence();
            }
            records.extend(read);
            if !full {
                break;
            }
        }
        Ok(Some(records))
    }

    /// The newest record of `event_type` of the run `run_id` with `after < sequence <= through`, if
    /// it has one: the run's link index walked from its newest record back to it. `None`: the
    /// deadline passed first.
    pub fn newest_run_record(
        &self,
        run_id: RunId,
        event_type: EventType,
        (after, through): (u64, u64),
    ) -> GlobalLedgerResult<Option<Option<PersistedEvent>>> {
        let values = [
            SqlValue::Text(views::key(run_id)?),
            SqlValue::Integer(encode(after)),
            SqlValue::Integer(encode(through.min(self.opened.head))),
            SqlValue::Text(views::key(event_type)?),
        ];
        Ok(self
            .records(&newest_run_statement(), &values)?
            .map(|read| read.into_iter().next()))
    }

    /// The newest `limit` dispatch intents of the policy task `task_id` (on any instance) with a
    /// sequence below `before`, by the run index, inside its extent alone. A row of the index only
    /// names a record: the caller reads the record ([`Self::at`]).
    ///
    /// `None`: they were not read. The deadline passed first, or the index ends before `before`: it
    /// may lag the ledger (a batch that could not write its rows, a gap the background fill has not
    /// closed, `run_facts`), and a dispatch it lacks there would be newer than every one it holds,
    /// so none of those is the newest. The extent is read in the transaction of the rows, so an
    /// index the fill has reset since the opening is not taken for a whole one.
    pub fn task_dispatches(
        &self,
        task_id: &str,
        before: u64,
        limit: usize,
    ) -> GlobalLedgerResult<Option<LedgerTaskDispatches>> {
        let read = self.bounded(|connection, budget| {
            let Some((from, _)) = run_facts::read_coverage(connection)?
                .filter(|(_, through)| through.saturating_add(1) >= before)
            else {
                return Ok(None);
            };
            let values = [
                SqlValue::Text(task_id.to_owned()),
                SqlValue::Integer(encode(from)),
                SqlValue::Integer(encode(before)),
                SqlValue::Integer(i64::try_from(limit).unwrap_or(i64::MAX)),
            ];
            read_rows_bound(connection, TASK_DISPATCHES, &values, budget, &mut 0, false)
                .map(|rows| Some((from, rows)))
        })?;
        let Some((from, rows)) = read.flatten() else {
            return Ok(None);
        };
        let sequences = rows
            .into_iter()
            .map(|row| match row.as_slice() {
                [SqlValue::Integer(sequence)] => Ok(decode(*sequence)),
                _ => Err(failure(
                    LedgerCode::InvalidEventInteger.code(),
                    LedgerLocation::ReadSqliteRow.location(),
                )),
            })
            .collect::<GlobalLedgerResult<Vec<_>>>()?;
        let whole = from <= 1 || sequences.len() >= limit;
        Ok(Some(LedgerTaskDispatches { sequences, whole }))
    }

    /// The records a statement selects, in ledger order; `None`: the deadline passed first.
    fn records(
        &self,
        sql: &str,
        values: &[SqlValue],
    ) -> GlobalLedgerResult<Option<Vec<PersistedEvent>>> {
        self.bounded(|connection, budget| {
            read_statement_records_within(&self.database, connection, sql, values, budget)?
                .into_iter()
                .map(restored)
                .collect()
        })
    }

    fn bounded<T>(
        &self,
        read: impl FnOnce(&Connection, ReadBudget) -> GlobalLedgerResult<T>,
    ) -> GlobalLedgerResult<Option<T>> {
        bounded(&self.database, (self.deadline, self.check_vm_steps), read)
    }
}

/// One short read transaction under `deadline`: `read` is given the budget its rows are checked
/// against, and its statements look at the same deadline every `check_vm_steps` steps. `None`: the
/// deadline passed before it or in it.
fn bounded<T>(
    database: &RuntimeDatabase,
    (deadline, check_vm_steps): (Instant, u32),
    read: impl FnOnce(&Connection, ReadBudget) -> GlobalLedgerResult<T>,
) -> GlobalLedgerResult<Option<T>> {
    if crate::read_deadline_passed(deadline) {
        return Ok(None);
    }
    let operation = LedgerLocation::ReadSqliteSnapshot.location();
    let budget: ReadBudget = Some((u64::MAX, usize::MAX, deadline));
    let work = deadline_work(deadline, check_vm_steps);
    let mut connection = database.connection(operation)?;
    match in_read(
        &mut connection,
        &work,
        (operation, "report"),
        |connection| read(connection, budget),
    ) {
        Ok(value) => Ok(Some(value)),
        Err(error) if stopped(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `error` is a read its deadline stopped: a report's budget has no other bound.
fn stopped(error: &GlobalLedgerError) -> bool {
    !error.is_fatal() && error.code() == LedgerCode::LedgerReadBudgetExceeded.as_str()
}

/// The opening's reads, in one transaction.
fn open_at_head(
    database: &RuntimeDatabase,
    connection: &Connection,
    index: &[(LedgerIndexRole, &str)],
    budget: ReadBudget,
) -> GlobalLedgerResult<Opened> {
    refuse_unsupported_format(connection)?;
    // Every statement of a report is driven by the derived indexes; a root no writer of them
    // opened is refused instead of scanned.
    if !views::installed(connection)? {
        return Err(failure(
            LedgerCode::LedgerSchemaIncomplete.code(),
            LedgerLocation::VerifyLedgerViews.location(),
        ));
    }
    let (head, head_hash) = authenticated_head(database, connection)?;
    let head_mismatch = || {
        failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        )
    };
    if !rows_end_at(connection, head, budget)? {
        return Err(head_mismatch());
    }
    let head_time_unix_ms = if head == 0 {
        None
    } else {
        if Some(stored_record_hash(connection, head, budget, &mut 0)?) != head_hash {
            return Err(head_mismatch());
        }
        let row = read_statement_records_within(
            database,
            connection,
            &at_statement(1),
            &[SqlValue::Integer(encode(head))],
            budget,
        )?;
        row.first().map(LedgerEventMetadata::timestamp_unix_ms)
    };
    let latest_time_unix_ms = read_latest_time(database, connection, budget)?;
    let mut rows = Vec::new();
    for (role, prefix) in index {
        rows.extend(
            index_rows(connection, *role, prefix, budget)?
                .into_iter()
                .map(|row| (*role, row)),
        );
    }
    Ok(Opened {
        head,
        head_time_unix_ms,
        latest_time_unix_ms,
        index: rows,
    })
}

/// The rows of `ledger_index` of `role` whose key starts with `prefix`.
fn index_rows(
    connection: &Connection,
    role: LedgerIndexRole,
    prefix: &str,
    budget: ReadBudget,
) -> GlobalLedgerResult<Vec<StoredIndexRow>> {
    let invalid = || {
        failure(
            LedgerCode::InvalidEventColumn.code(),
            LedgerLocation::LedgerIndexRows.location(),
        )
    };
    let past = past_prefix(prefix).ok_or_else(invalid)?;
    read_rows_bound(
        connection,
        INDEX_ROWS,
        &[
            SqlValue::Text(role.column().to_owned()),
            SqlValue::Text(prefix.to_owned()),
            SqlValue::Text(past),
        ],
        budget,
        &mut 0,
        false,
    )?
    .into_iter()
    .map(|row: SqlRow| match <[SqlValue; 5]>::try_from(row) {
        Ok(
            [
                SqlValue::Integer(sequence),
                SqlValue::Text(key),
                SqlValue::Text(event_id),
                SqlValue::Text(value_sha256),
                record_sha256,
            ],
        ) => Ok(StoredIndexRow {
            sequence: decode(sequence),
            key,
            event_id,
            value_sha256,
            record_sha256: match record_sha256 {
                SqlValue::Text(hash) => Some(hash),
                _ => None,
            },
        }),
        _ => Err(invalid()),
    })
    .collect()
}

/// The least text greater than every text that starts with `prefix`; `None` for an empty one.
fn past_prefix(prefix: &str) -> Option<String> {
    let mut text = prefix.to_owned();
    let last = text.pop()?;
    text.push(char::from_u32(u32::from(last) + 1)?);
    Some(text)
}

/// The statement of the records at `count` sequences.
fn at_statement(count: usize) -> String {
    format!(
        "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE sequence IN ({}) ORDER BY sequence",
        vec!["?"; count].join(",")
    )
}

/// The statement of one page of a walk: the records of a type in a range of sequences, by the
/// event type index (`ledger_view_index_type_v1`, `event_type, sequence`), which gives them in
/// order from either end.
fn walk_statement(order: LedgerReportOrder, page_rows: usize) -> String {
    let direction = match order {
        LedgerReportOrder::NewestFirst => " DESC",
        LedgerReportOrder::OldestFirst => "",
    };
    format!(
        "SELECT {EVENT_COLUMNS} FROM ledger_events WHERE event_type=? AND sequence>? AND sequence<=? ORDER BY sequence{direction} LIMIT {page_rows}"
    )
}

/// The statement of a run's newest record of a type in a range of sequences, by the run's link
/// index (`ledger_links_run`, `run_id, sequence`) from its end.
fn newest_run_statement() -> String {
    let columns = EVENT_COLUMNS
        .split(',')
        .map(|column| format!("e.{column}"))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "SELECT {columns} FROM ledger_links l INDEXED BY ledger_links_run CROSS JOIN ledger_events e ON e.sequence=l.sequence WHERE l.run_id=?1 AND l.sequence>?2 AND l.sequence<=?3 AND +e.event_type=?4 ORDER BY l.sequence DESC LIMIT 1"
    )
}

/// An authenticated record as the event a caller reads; no artifact material is looked at.
pub(super) fn restored(event: LedgerEventMetadata) -> GlobalLedgerResult<PersistedEvent> {
    event
        .into_event_with_artifact_availability(&mut |_| Ok(None))
        .map_err(|error| {
            failure(
                error.code(),
                LedgerLocation::ValidatePersistedEvent.location(),
            )
        })
}

#[cfg(test)]
#[path = "gate_report_read.rs"]
mod gate_report_read;
