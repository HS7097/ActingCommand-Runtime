// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): the usage tally, how many records of
//! each event type the ledger holds and how many bytes their canonical records take, counted as
//! they are written. Nothing is deleted or moved by it, and no history is read for it.
//!
//! - **The tables.** A segment is [`SEGMENT_RECORDS`] consecutive sequences, from 1.
//!   `ledger_usage_tally` holds, by segment, event type and whether the severity is warning or
//!   above, the records and the bytes of their `canonical_record`; `ledger_usage_segments` holds,
//!   by segment, how many records were counted, the last of them and the first and the last time
//!   among them. The type is stored, never a class of types, so that classing them otherwise counts
//!   nothing again.
//! - **Whole or not** is derived when the tables are read ([`read`]), never stored: a segment is
//!   complete when as many records were counted as the ledger holds of it. A writer that counted
//!   nothing (an older build's) or lost a count therefore cannot leave a segment that passes for
//!   complete.
//! - **Counting.** The writer adds each committed batch in memory. Once [`FLUSH_RECORDS`] wait, the
//!   next batch takes them to the tables in its own transaction, under a savepoint; so does the
//!   close, in a transaction of its own. Each record is counted once: a segment refuses counts that
//!   begin at or before the last record it counted.
//! - **A count never fails a batch.** The counts are written before the batch's own rows. When a
//!   statement fails the savepoint takes them back; when the failure took the whole transaction
//!   with it (a full disk, an I/O error), nothing of the batch was in it yet, and the batch begins
//!   again without them. An attempt after one that did not commit never carries counts, so the
//!   write's own retry does not meet the tally either, and a write of one attempt is made once
//!   more without them (`super::super::storage`'s `persist_once`, [`UsageTally::failed_with_counts`]).
//!   A joint record's transaction never carries any. Counts that did not reach the tables wait in
//!   memory for the next write, until [`CATCH_UP_RECORDS`] of them wait: then they are given up, and
//!   their segments stay incomplete.
//! - **The writer open** reads where the counting stopped and, when at most [`CATCH_UP_RECORDS`]
//!   records follow it, their types, severities, times and lengths (`length` of a BLOB is in the
//!   row's header: no record is read). A longer stretch, which an older build wrote, is not
//!   counted. A ledger without the tables gets them, empty, and not one record more is read. The
//!   open never fails for the tally.
//!
//! No name starts with `ledger_view_`, and the table count stays at the four ledger tables, so an
//! older build opens, writes and scrubs the database unchanged.

use super::{
    ProjectedRecord, Reclaimed, decode, encode, failure, id_from_text, read_rows_bound, sql_error,
};
use crate::PersistedEvent;
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::EventSeverity;
use actingcommand_contract::outcome::Location;
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value as SqlValue};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The records of one segment. Part of what the tables mean: another length takes other tables.
pub(super) const SEGMENT_RECORDS: u64 = if cfg!(test) { 64 } else { 65_536 };
/// The records that wait in memory at most before a batch takes their counts to the tables.
pub(super) const FLUSH_RECORDS: u64 = if cfg!(test) { 16 } else { 1_024 };
/// The records after the last one counted that the writer open counts by their lengths, and that
/// wait in memory at most while the tables take nothing.
pub(super) const CATCH_UP_RECORDS: u64 = if cfg!(test) { 48 } else { 4_096 };
// What a process that is killed leaves uncounted is always within what the next open counts.
const _: () = assert!(FLUSH_RECORDS <= CATCH_UP_RECORDS && CATCH_UP_RECORDS <= SEGMENT_RECORDS);

const OPERATION: Location = LedgerLocation::LedgerUsageTally.location();

/// The tables, in `schema.sql`'s own words; the writer open of an older root creates them.
const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS ledger_usage_tally (
    segment INTEGER NOT NULL,
    event_type TEXT NOT NULL,
    warning INTEGER NOT NULL CHECK (warning IN (0, 1)),
    records INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    PRIMARY KEY (segment, event_type, warning)
) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS ledger_usage_segments (
    segment INTEGER PRIMARY KEY,
    records INTEGER NOT NULL,
    through_sequence INTEGER NOT NULL,
    first_timestamp_unix_ms INTEGER NOT NULL,
    last_timestamp_unix_ms INTEGER NOT NULL
) STRICT;";

/// Whether `name` is one of their names, `ledger_usage_tally` or `ledger_usage_segments`. Matched
/// in two parts: the first table is spelled as this file's registered location is, and a literal
/// of that spelling would read as the location's name (outcome guard, G5).
pub(super) fn is_table_name(name: &str) -> bool {
    matches!(
        name.strip_prefix("ledger_"),
        Some("usage_tally" | "usage_segments")
    )
}

// The statements; each is held to the plan rule (`plan_check`) by the gate. Sequences and times are
// stored as `ordered-u64-v1`; segments, records and bytes as plain counts, which SQL adds.
const TABLES: &str = "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN ('ledger_usage_tally','ledger_usage_segments')";
const COUNTED_THROUGH: &str = "SELECT through_sequence FROM ledger_usage_segments WHERE segment=(SELECT MAX(segment) FROM ledger_usage_segments)";
// `?6` is the first sequence added: a segment that already counted it refuses the row.
const ADD_SEGMENT: &str = "INSERT INTO ledger_usage_segments (segment,records,through_sequence,first_timestamp_unix_ms,last_timestamp_unix_ms) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(segment) DO UPDATE SET records=ledger_usage_segments.records+excluded.records,through_sequence=excluded.through_sequence,first_timestamp_unix_ms=min(ledger_usage_segments.first_timestamp_unix_ms,excluded.first_timestamp_unix_ms),last_timestamp_unix_ms=max(ledger_usage_segments.last_timestamp_unix_ms,excluded.last_timestamp_unix_ms) WHERE ledger_usage_segments.through_sequence<?6";
const ADD_COUNT: &str = "INSERT INTO ledger_usage_tally (segment,event_type,warning,records,bytes) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(segment,event_type,warning) DO UPDATE SET records=ledger_usage_tally.records+excluded.records,bytes=ledger_usage_tally.bytes+excluded.bytes";
// No WHERE, so SQLite clears the tables' pages.
const CLEAR: [&str; 2] = [
    "DELETE FROM ledger_usage_tally",
    "DELETE FROM ledger_usage_segments",
];
const TAIL_LENGTHS: &str = "SELECT sequence,event_type,severity,timestamp_unix_ms,length(canonical_record) FROM ledger_events NOT INDEXED WHERE sequence>?1 AND sequence<=?2 ORDER BY sequence";
const READ_HEAD: &str = "SELECT head_sequence FROM ledger_meta WHERE singleton=1";
const READ_SEGMENTS: &str = "SELECT segment,records,through_sequence,first_timestamp_unix_ms,last_timestamp_unix_ms FROM ledger_usage_segments WHERE segment>=?1 ORDER BY segment";
const READ_COUNTS: &str = "SELECT segment,event_type,warning,records,bytes FROM ledger_usage_tally WHERE segment>=?1 ORDER BY segment,event_type,warning";

/// Tests: every statement of the tally, for the plan check.
#[cfg(test)]
pub(super) const STATEMENTS: [&str; 10] = [
    TABLES,
    COUNTED_THROUGH,
    ADD_SEGMENT,
    ADD_COUNT,
    CLEAR[0],
    CLEAR[1],
    TAIL_LENGTHS,
    READ_HEAD,
    READ_SEGMENTS,
    READ_COUNTS,
];

// The positions of the `ledger_events` columns (`EVENT_COLUMNS`) the tally counts by.
const EVENT_TYPE: usize = 3;
const CANONICAL_RECORD: usize = 10;

/// The segment of `sequence`, and its first and its last sequence.
pub(super) const fn segment_of(sequence: u64) -> u64 {
    sequence.saturating_sub(1) / SEGMENT_RECORDS
}
pub(super) const fn first_of(segment: u64) -> u64 {
    segment.saturating_mul(SEGMENT_RECORDS).saturating_add(1)
}
pub(super) const fn last_of(segment: u64) -> u64 {
    segment.saturating_add(1).saturating_mul(SEGMENT_RECORDS)
}

/// A sequence or a time as the tables store it.
fn ordered(value: u64) -> SqlValue {
    SqlValue::Integer(encode(value))
}

/// A segment, a number of records or of bytes as the tables store it.
fn plain(value: u64) -> SqlValue {
    SqlValue::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

fn sql(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, OPERATION)
}

/// `ledger_index_mismatch`: a row of the tables that is not of their shape.
fn unreadable() -> GlobalLedgerError {
    failure(LedgerCode::LedgerIndexMismatch.code(), OPERATION)
}

// ---------------------------------------------------------------------------------------------
// The counts in memory.

/// One record, as the tally counts it.
pub(super) struct CountedRecord<'a> {
    pub(super) sequence: u64,
    pub(super) event_type: &'a str,
    pub(super) warning: bool,
    pub(super) timestamp_unix_ms: u64,
    pub(super) bytes: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Count {
    records: u64,
    bytes: u64,
}

impl Count {
    fn add(&mut self, other: Self) {
        self.records = self.records.saturating_add(other.records);
        self.bytes = self.bytes.saturating_add(other.bytes);
    }
}

/// What a run of records adds to one segment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SegmentCounts {
    from: u64,
    through: u64,
    records: u64,
    first_ms: u64,
    last_ms: u64,
    /// By event type: below warning, and warning or above.
    types: BTreeMap<String, [Count; 2]>,
}

/// What a run of records adds to the tables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Counts {
    records: u64,
    segments: BTreeMap<u64, SegmentCounts>,
}

impl Counts {
    /// A batch's. A row that is not of the writer's own shape is left out, which its segment then
    /// shows as a gap.
    fn of(events: &[PersistedEvent], projected: &[ProjectedRecord]) -> Self {
        let mut counts = Self::default();
        for (event, record) in events.iter().zip(projected) {
            if let (Some(SqlValue::Text(event_type)), Some(SqlValue::Blob(stored))) = (
                record.event.get(EVENT_TYPE),
                record.event.get(CANONICAL_RECORD),
            ) {
                counts.add(&CountedRecord {
                    sequence: event.sequence(),
                    event_type,
                    warning: event.severity() >= EventSeverity::Warning,
                    timestamp_unix_ms: event.timestamp_unix_ms(),
                    bytes: stored.len() as u64,
                });
            }
        }
        counts
    }

    /// Adds a record that follows those added before.
    pub(super) fn add(&mut self, record: &CountedRecord<'_>) {
        self.records = self.records.saturating_add(1);
        let segment = self
            .segments
            .entry(segment_of(record.sequence))
            .or_insert_with(|| SegmentCounts {
                from: record.sequence,
                through: record.sequence,
                records: 0,
                first_ms: record.timestamp_unix_ms,
                last_ms: record.timestamp_unix_ms,
                types: BTreeMap::new(),
            });
        segment.through = record.sequence;
        segment.records = segment.records.saturating_add(1);
        segment.first_ms = segment.first_ms.min(record.timestamp_unix_ms);
        segment.last_ms = segment.last_ms.max(record.timestamp_unix_ms);
        let side = usize::from(record.warning);
        let one = Count {
            records: 1,
            bytes: record.bytes,
        };
        match segment.types.get_mut(record.event_type) {
            Some(sides) => sides[side].add(one),
            None => {
                let mut sides = [Count::default(); 2];
                sides[side] = one;
                segment.types.insert(record.event_type.to_owned(), sides);
            }
        }
    }

    /// Adds the counts of records that follow these.
    fn absorb(&mut self, later: Self) {
        self.records = self.records.saturating_add(later.records);
        for (segment, added) in later.segments {
            match self.segments.entry(segment) {
                Entry::Vacant(slot) => {
                    slot.insert(added);
                }
                Entry::Occupied(mut held) => {
                    let held = held.get_mut();
                    held.through = added.through;
                    held.records = held.records.saturating_add(added.records);
                    held.first_ms = held.first_ms.min(added.first_ms);
                    held.last_ms = held.last_ms.max(added.last_ms);
                    for (event_type, sides) in added.types {
                        let into = held.types.entry(event_type).or_default();
                        for (into, side) in into.iter_mut().zip(sides) {
                            into.add(side);
                        }
                    }
                }
            }
        }
    }

    /// The first and the last sequence counted.
    fn range(&self) -> Option<(u64, u64)> {
        let first = self.segments.first_key_value()?.1;
        let last = self.segments.last_key_value()?.1;
        Some((first.from, last.through))
    }

    /// What [`stored`] reads of tables that hold these counts and no others, when they are of every
    /// record a ledger was given (Workflow #285 R4): each segment is then complete.
    pub(super) fn of_every_record(&self) -> Vec<LedgerUsageSegment> {
        self.segments
            .iter()
            .map(|(segment, counted)| {
                let mut counts = Vec::new();
                for (event_type, sides) in &counted.types {
                    for (warning, side) in [false, true].into_iter().zip(sides) {
                        if side.records > 0 {
                            counts.push(LedgerUsageCount {
                                event_type: event_type.clone(),
                                warning,
                                records: side.records,
                                bytes: side.bytes,
                            });
                        }
                    }
                }
                LedgerUsageSegment {
                    segment: *segment,
                    first_sequence: first_of(*segment),
                    through_sequence: counted.through,
                    records: counted.records,
                    first_timestamp_unix_ms: counted.first_ms,
                    last_timestamp_unix_ms: counted.last_ms,
                    has_gap: false,
                    complete: true,
                    counts,
                }
            })
            .collect()
    }
}

/// Adds `counts` to the tables, in the caller's transaction. A segment that already counted one of
/// its records refuses them (`ledger_insert_incomplete`).
pub(super) fn write_counts(connection: &Connection, counts: &Counts) -> GlobalLedgerResult<()> {
    let mut add_segment = connection.prepare_cached(ADD_SEGMENT).map_err(sql)?;
    let mut add_count = connection.prepare_cached(ADD_COUNT).map_err(sql)?;
    for (segment, added) in &counts.segments {
        let changed = add_segment
            .execute(params_from_iter([
                plain(*segment),
                plain(added.records),
                ordered(added.through),
                ordered(added.first_ms),
                ordered(added.last_ms),
                ordered(added.from),
            ]))
            .map_err(sql)?;
        if changed != 1 {
            return Err(failure(
                LedgerCode::LedgerInsertIncomplete.code(),
                OPERATION,
            ));
        }
        for (event_type, sides) in &added.types {
            for (warning, side) in [false, true].into_iter().zip(sides) {
                if side.records == 0 {
                    continue;
                }
                add_count
                    .execute(params_from_iter([
                        plain(*segment),
                        SqlValue::Text(event_type.clone()),
                        SqlValue::Integer(i64::from(warning)),
                        plain(side.records),
                        plain(side.bytes),
                    ]))
                    .map_err(sql)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// The writer's counting.

/// One line of actingd about the usage tally, `actingd ledger ` and [`Self::line`]
/// (`contracts/ledger-observer.md` §11.10). No batch failed for it and nothing is latched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LedgerUsageTallyLine {
    /// The tables did not take counts, whether their own statement failed or the batch they were in
    /// could not be committed: the failure's code and operation, its detail (SQLite's extended
    /// code), and the records whose counts wait in memory. Said once until they take some again.
    Failed {
        cause: (&'static str, &'static str),
        detail: Option<String>,
        waiting_records: u64,
    },
    /// The records `from..=through` are not counted, and their segments not complete: an older
    /// build wrote them, or their counts waited too long for the tables.
    Uncounted { from: u64, through: u64 },
}

impl LedgerUsageTallyLine {
    /// The line's `key=value` tokens: `usage_tally=failed cause=<code> cause_operation=<operation>
    /// waiting_records=<n> detail="<… or none>"` or `usage_tally=uncounted from_sequence=<…>
    /// through_sequence=<…>`.
    pub fn line(&self) -> String {
        match self {
            Self::Failed {
                cause: (failed, at),
                detail,
                waiting_records,
            } => format!(
                "usage_tally=failed cause={failed} cause_operation={at} waiting_records={waiting_records} detail={:?}",
                detail.as_deref().unwrap_or("none")
            ),
            Self::Uncounted { from, through } => {
                format!("usage_tally=uncounted from_sequence={from} through_sequence={through}")
            }
        }
    }
}

/// The lines the writer hands to actingd, oldest first.
#[derive(Default)]
pub(in crate::global) struct UsageTallyLines(Mutex<Vec<LedgerUsageTallyLine>>);

impl UsageTallyLines {
    fn held(&self) -> MutexGuard<'_, Vec<LedgerUsageTallyLine>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The lines since the previous call.
    pub(in crate::global) fn take(&self) -> Vec<LedgerUsageTallyLine> {
        std::mem::take(&mut *self.held())
    }
}

/// The counts one batch is to take to the tables, and what became of them in its transaction.
pub(super) struct Flush {
    counts: Counts,
    /// They are in the transaction the batch's own rows went into.
    written: bool,
    /// Why they did not reach the tables: their own statement's failure, or the batch's
    /// ([`Attempt::failed`]).
    failed: Option<GlobalLedgerError>,
}

impl Flush {
    fn of(counts: Counts) -> Self {
        Self {
            counts,
            written: false,
            failed: None,
        }
    }

    /// Writes the counts under a savepoint, in the transaction of a batch whose own rows are not
    /// written yet. Whether that transaction still serves the batch: after a failure that took it
    /// along, or whose savepoint cannot be taken back, the caller begins another one, without the
    /// counts.
    pub(super) fn write(&mut self, connection: &Connection) -> bool {
        if let Err(error) = connection.execute_batch("SAVEPOINT ledger_usage_tally") {
            self.failed = Some(sql(error));
            return !connection.is_autocommit();
        }
        let written = write_counts(connection, &self.counts);
        let closed = connection
            .execute_batch(match &written {
                Ok(()) => "RELEASE ledger_usage_tally",
                Err(_) => "ROLLBACK TO ledger_usage_tally; RELEASE ledger_usage_tally",
            })
            .map_err(sql);
        let serves = closed.is_ok() && !connection.is_autocommit();
        match written.and(closed) {
            Ok(()) => self.written = serves,
            Err(error) => self.failed = Some(error),
        }
        serves
    }
}

/// One attempt of a batch: its own counts, and those it is to take to the tables when they are due.
#[derive(Default)]
pub(super) struct Attempt {
    batch: Counts,
    flush: Option<Flush>,
}

impl Attempt {
    pub(super) fn flush(&mut self) -> Option<&mut Flush> {
        self.flush.as_mut()
    }

    /// The writer, when the batch failed with `error`: counts that were in its transaction failed
    /// with it, and when it could not be written (a full disk) they may be what it failed for. An
    /// integrity failure of the store says nothing about them.
    pub(super) fn failed(&mut self, error: &GlobalLedgerError) {
        if let Some(flush) = &mut self.flush
            && flush.written
            && error.is_write_failure()
        {
            flush.failed = Some(error.clone());
        }
    }
}

/// How a batch's attempt ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AttemptEnd {
    Committed,
    Absent,
    /// The commit reported a failure: only the read back tells ([`UsageTally::read_back`]).
    Unknown,
}

/// What the writer counts between two writes of the tables.
pub(super) struct UsageTally {
    /// The counts of committed records that the tables do not hold.
    pending: Counts,
    /// How many records wait when a batch next takes them along.
    due: u64,
    /// The latest attempt is known to have committed. An attempt after any other carries no counts,
    /// and the close writes none.
    settled: bool,
    /// The latest attempt did not commit, as far as the writer knows, and its counts failed in it.
    failed_with_counts: bool,
    /// The attempt whose end is not known.
    unknown: Option<Attempt>,
    /// A `failed` line is out and the tables have taken nothing since.
    said: bool,
    lines: Arc<UsageTallyLines>,
}

impl UsageTally {
    /// The writer open's step, after the views and indexes exist and before any record is appended;
    /// `head` is the head the open verified. It never fails: a failure is a line, and the counting
    /// goes on after the head.
    pub(super) fn open(database: &RuntimeDatabase, head: u64, lines: Arc<UsageTallyLines>) -> Self {
        let mut tally = Self {
            pending: Counts::default(),
            due: FLUSH_RECORDS,
            settled: true,
            failed_with_counts: false,
            unknown: None,
            said: false,
            lines,
        };
        if skipped(database.root()) {
            return tally;
        }
        match resume(database, head) {
            Ok(resumed) => {
                tally.pending = resumed.tail;
                if let Some((from, through)) = resumed.uncounted {
                    tally.say(LedgerUsageTallyLine::Uncounted { from, through });
                }
            }
            Err(error) => tally.say_failed(&error),
        }
        tally
    }

    /// The counts of the batch `events`, which the writer is about to try to commit, with those
    /// that wait when they are due. `joint`: the batch is a joint record with its state work, whose
    /// transaction carries none.
    pub(super) fn attempt(
        &self,
        root: &Path,
        events: &[PersistedEvent],
        projected: &[ProjectedRecord],
        joint: bool,
    ) -> Attempt {
        if skipped(root) {
            return Attempt::default();
        }
        let batch = Counts::of(events, projected);
        let due = self.pending.records.saturating_add(batch.records) >= self.due;
        let flush = (due && self.settled && !joint).then(|| {
            let mut counts = self.pending.clone();
            counts.absorb(batch.clone());
            Flush::of(counts)
        });
        Attempt { batch, flush }
    }

    /// The writer, once an attempt ended.
    pub(super) fn ended(&mut self, attempt: Attempt, end: AttemptEnd) {
        self.settled = end == AttemptEnd::Committed;
        let Attempt { batch, flush } = attempt;
        self.failed_with_counts =
            !self.settled && flush.as_ref().is_some_and(|flush| flush.failed.is_some());
        match end {
            AttemptEnd::Committed => match flush {
                // The counts the tables took hold this batch's too.
                Some(flush) if flush.written => {
                    self.pending = Counts::default();
                    self.due = FLUSH_RECORDS;
                    self.said = false;
                }
                flush => {
                    self.pending.absorb(batch);
                    if let Some(flush) = flush {
                        self.put_off(flush.failed.as_ref());
                    }
                }
            },
            AttemptEnd::Absent => {
                if let Some(flush) = flush {
                    self.put_off(flush.failed.as_ref());
                }
            }
            AttemptEnd::Unknown => self.unknown = Some(Attempt { batch, flush }),
        }
    }

    /// Whether the latest attempt failed and its counts with it, so that they may be what it failed
    /// for. The next attempt carries none.
    pub(super) fn failed_with_counts(&self) -> bool {
        self.failed_with_counts
    }

    /// The writer, once it read back an attempt whose commit had reported a failure. The batch and
    /// the counts it carried were one transaction: both are there, or neither.
    pub(super) fn read_back(&mut self, committed: bool) {
        if let Some(attempt) = self.unknown.take() {
            self.ended(
                attempt,
                if committed {
                    AttemptEnd::Committed
                } else {
                    AttemptEnd::Absent
                },
            );
        }
    }

    /// The counts a batch was to take along did not reach the tables: they wait for
    /// `FLUSH_RECORDS` more records, or are given up once `CATCH_UP_RECORDS` of them wait.
    fn put_off(&mut self, failed: Option<&GlobalLedgerError>) {
        if let Some(error) = failed {
            self.say_failed(error);
        }
        if self.pending.records >= CATCH_UP_RECORDS {
            if let Some((from, through)) = self.pending.range() {
                self.say(LedgerUsageTallyLine::Uncounted { from, through });
            }
            self.pending = Counts::default();
        }
        self.due = self.pending.records.saturating_add(FLUSH_RECORDS);
    }

    /// The clean close's write of what waits, in a transaction of its own. It neither waits for the
    /// shared connection nor fails the close: the next open counts what it leaves, from the records'
    /// lengths, so nothing is lost by it and there is nothing to say.
    pub(super) fn close(&mut self, database: &RuntimeDatabase) {
        if self.pending.records == 0 || !self.settled || skipped(database.root()) {
            return;
        }
        let Ok(mut connection) = database.try_connection(OPERATION) else {
            return;
        };
        let counts = std::mem::take(&mut self.pending);
        let _left_to_the_next_open = in_write(&mut connection, |transaction| {
            write_counts(transaction, &counts)
        });
    }

    fn say(&self, line: LedgerUsageTallyLine) {
        self.lines.held().push(line);
    }

    fn say_failed(&mut self, error: &GlobalLedgerError) {
        if !self.said {
            self.said = true;
            self.say(LedgerUsageTallyLine::Failed {
                cause: (error.code(), error.operation()),
                detail: error.detail().map(str::to_owned),
                waiting_records: self.pending.records,
            });
        }
    }
}

/// `work` in one write transaction of `connection`, taken back when it fails.
fn in_write(
    connection: &mut Connection,
    work: impl FnOnce(&Connection) -> GlobalLedgerResult<()>,
) -> GlobalLedgerResult<()> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(sql)?;
    match work(&transaction) {
        Ok(()) => transaction.commit().map_err(sql),
        Err(error) => Err(error.with_close_result(transaction.rollback().map_err(sql))),
    }
}

/// Where an open takes the counting up: the counts of the records after the last one counted, or
/// the records it leaves uncounted.
#[derive(Default)]
struct Resumed {
    tail: Counts,
    uncounted: Option<(u64, u64)>,
}

/// [`UsageTally::open`]'s work. A root without the tables gets them, empty: its history is not
/// counted, which is no loss and no line.
fn resume(database: &RuntimeDatabase, head: u64) -> GlobalLedgerResult<Resumed> {
    let mut connection = database.connection(OPERATION)?;
    if !has_tables(&connection)? {
        in_write(&mut connection, |transaction| {
            transaction.execute_batch(SCHEMA).map_err(sql)?;
            clear(transaction)
        })?;
        return Ok(Resumed::default());
    }
    let counted = counted_through(&connection)?;
    let after = counted.unwrap_or(0);
    if after > head {
        // Counts of records the ledger does not hold: none of them is trusted.
        in_write(&mut connection, clear)?;
        return Ok(Resumed {
            uncounted: (head != 0).then_some((1, head)),
            ..Resumed::default()
        });
    }
    if head - after <= CATCH_UP_RECORDS {
        // One snapshot: the rows, and what tells of the records without one (Workflow #285 R2).
        let snapshot = connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(sql)?;
        let tail = read_tail(database, &snapshot, after, head)?;
        snapshot.commit().map_err(sql)?;
        return Ok(Resumed {
            tail,
            uncounted: None,
        });
    }
    Ok(Resumed {
        uncounted: counted.map(|after| (after + 1, head)),
        ..Resumed::default()
    })
}

/// Whether both tables are there. The first writer open of an older root makes them.
pub(super) fn has_tables(connection: &Connection) -> GlobalLedgerResult<bool> {
    let tables: i64 = connection
        .query_row(TABLES, [], |row| row.get(0))
        .map_err(sql)?;
    Ok(tables == 2)
}

fn clear(connection: &Connection) -> GlobalLedgerResult<()> {
    for statement in CLEAR {
        connection.execute(statement, []).map_err(sql)?;
    }
    Ok(())
}

/// The last record counted, `None` while no segment is.
fn counted_through(connection: &Connection) -> GlobalLedgerResult<Option<u64>> {
    match connection.query_row(COUNTED_THROUGH, [], |row| row.get::<_, i64>(0)) {
        Ok(through) => Ok(Some(decode(through))),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(error) => Err(sql(error)),
    }
}

/// The counts of the records `after < sequence <= head`, by their lengths: no record is read.
/// Workflow #285 R2: a reclaimed one among them is not counted, and no damage.
fn read_tail(
    database: &RuntimeDatabase,
    connection: &Connection,
    after: u64,
    head: u64,
) -> GlobalLedgerResult<Counts> {
    let mut counts = Counts::default();
    if after == head {
        return Ok(counts);
    }
    let rows = read_rows_bound(
        connection,
        TAIL_LENGTHS,
        &[ordered(after), ordered(head)],
        None,
        &mut 0,
        false,
    )?;
    let mut stored = Vec::with_capacity(rows.len());
    for row in &rows {
        let [
            SqlValue::Integer(sequence),
            SqlValue::Text(event_type),
            SqlValue::Text(severity),
            SqlValue::Integer(timestamp),
            SqlValue::Integer(bytes),
        ] = row.as_slice()
        else {
            return Err(failure(LedgerCode::InvalidEventColumn.code(), OPERATION));
        };
        counts.add(&CountedRecord {
            sequence: decode(*sequence),
            event_type,
            warning: id_from_text::<EventSeverity>(severity)? >= EventSeverity::Warning,
            timestamp_unix_ms: decode(*timestamp),
            bytes: u64::try_from(*bytes).map_err(|_| unreadable())?,
        });
        stored.push(decode(*sequence));
    }
    if counts.records != head - after {
        Reclaimed::of(database, connection).cover((after, head), stored, || {
            failure(LedgerCode::SequenceDiscontinuity.code(), OPERATION)
        })?;
    }
    Ok(counts)
}

/// The synthetic appender's batch (`super::synthetic`), which leaves its counts in the tables as
/// the writer's batches do, each batch its own.
#[cfg(any(test, feature = "test-hooks"))]
pub(super) fn write_batch(
    root: &Path,
    connection: &Connection,
    events: &[PersistedEvent],
    projected: &[ProjectedRecord],
) -> GlobalLedgerResult<()> {
    if skipped(root) {
        return Ok(());
    }
    let mut flush = Flush::of(Counts::of(events, projected));
    if flush.write(connection) {
        return Ok(());
    }
    Err(flush.failed.unwrap_or_else(unreadable))
}

// ---------------------------------------------------------------------------------------------
// The read.

/// Workflow #285 M1 (`contracts/ledger-observer.md` §11.10): the usage tally in one snapshot of the
/// ledger (`GlobalLedger::usage_tally`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerUsageTally {
    /// The ledger's head. Its sequences run from 1, so this is also how many records it was given;
    /// the reclaimed ones (Workflow #285 R2) are among them and among the counts.
    pub head_sequence: u64,
    /// The segments of which a record is counted, ascending. Nothing is known of any other.
    pub segments: Vec<LedgerUsageSegment>,
}

/// The counts of one segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerUsageSegment {
    pub segment: u64,
    pub first_sequence: u64,
    /// The last record counted. The newest segment's trails the head by what still waits in the
    /// writer's memory.
    pub through_sequence: u64,
    /// The records counted.
    pub records: u64,
    /// The earliest and the latest time of the records counted.
    pub first_timestamp_unix_ms: u64,
    pub last_timestamp_unix_ms: u64,
    /// A record before `through_sequence` is not counted.
    pub has_gap: bool,
    /// Every record the ledger was given of the segment is counted. Whether it still has them all
    /// this does not say.
    pub complete: bool,
    /// In the order of the event type, then below warning before the others.
    pub counts: Vec<LedgerUsageCount>,
}

/// The counted records of one event type on one side of the severity warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerUsageCount {
    /// The event type as the record stores it.
    pub event_type: String,
    /// Whether the severity is warning or above.
    pub warning: bool,
    pub records: u64,
    /// The bytes of the `canonical_record`s.
    pub bytes: u64,
}

/// The tables from `from_segment` on, on a read-only connection of their own, in one snapshot. It
/// reads no record. A failure is never fatal: nothing but the tally is unread.
pub(in crate::global) fn read(
    database: &RuntimeDatabase,
    from_segment: u64,
) -> GlobalLedgerResult<LedgerUsageTally> {
    read_tables(database, from_segment)
        .map_err(|error| error.into_warning_of(OPERATION, "usage_tally=unread"))
}

fn read_tables(
    database: &RuntimeDatabase,
    from_segment: u64,
) -> GlobalLedgerResult<LedgerUsageTally> {
    let mut connection = database.read_snapshot_connection(OPERATION)?;
    let snapshot = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(sql)?;
    let tally = stored(&snapshot, from_segment)?;
    snapshot.commit().map_err(sql)?;
    Ok(tally)
}

/// The tables from `from_segment` on, as `connection` reads them in its transaction.
pub(super) fn stored(
    connection: &Connection,
    from_segment: u64,
) -> GlobalLedgerResult<LedgerUsageTally> {
    let head: i64 = connection
        .query_row(READ_HEAD, [], |row| row.get(0))
        .map_err(sql)?;
    let head_sequence = decode(head);
    let from = [plain(from_segment)];
    let segments = read_rows_bound(connection, READ_SEGMENTS, &from, None, &mut 0, false)?;
    let counts = read_rows_bound(connection, READ_COUNTS, &from, None, &mut 0, false)?;
    let mut read = BTreeMap::new();
    for row in &segments {
        let segment = stored_segment(row)?;
        read.insert(segment.segment, segment);
    }
    for row in &counts {
        let (segment, counted) = stored_count(row)?;
        read.get_mut(&segment)
            .ok_or_else(unreadable)?
            .counts
            .push(counted);
    }
    let mut segments = read.into_values().collect::<Vec<_>>();
    for segment in &mut segments {
        // The two tables are written together; were they ever to differ, neither is taken for whole.
        let by_type = segment
            .counts
            .iter()
            .map(|count| count.records)
            .sum::<u64>();
        let through = segment.through_sequence;
        let span = through
            .saturating_add(1)
            .saturating_sub(segment.first_sequence);
        segment.has_gap = segment.records != span || by_type != segment.records;
        segment.complete =
            !segment.has_gap && through == last_of(segment.segment).min(head_sequence);
    }
    Ok(LedgerUsageTally {
        head_sequence,
        segments,
    })
}

/// A plain count, read back.
fn counted(value: i64) -> GlobalLedgerResult<u64> {
    u64::try_from(value).map_err(|_| unreadable())
}

/// A row of `READ_SEGMENTS`, its counts and what follows from them still to come.
fn stored_segment(row: &[SqlValue]) -> GlobalLedgerResult<LedgerUsageSegment> {
    let [
        SqlValue::Integer(segment),
        SqlValue::Integer(records),
        SqlValue::Integer(through),
        SqlValue::Integer(first),
        SqlValue::Integer(last),
    ] = row
    else {
        return Err(unreadable());
    };
    let segment = counted(*segment)?;
    Ok(LedgerUsageSegment {
        segment,
        first_sequence: first_of(segment),
        through_sequence: decode(*through),
        records: counted(*records)?,
        first_timestamp_unix_ms: decode(*first),
        last_timestamp_unix_ms: decode(*last),
        has_gap: true,
        complete: false,
        counts: Vec::new(),
    })
}

/// A row of `READ_COUNTS` and its segment.
fn stored_count(row: &[SqlValue]) -> GlobalLedgerResult<(u64, LedgerUsageCount)> {
    let [
        SqlValue::Integer(segment),
        SqlValue::Text(event_type),
        SqlValue::Integer(warning),
        SqlValue::Integer(records),
        SqlValue::Integer(bytes),
    ] = row
    else {
        return Err(unreadable());
    };
    Ok((
        counted(*segment)?,
        LedgerUsageCount {
            event_type: event_type.clone(),
            warning: *warning != 0,
            records: counted(*records)?,
            bytes: counted(*bytes)?,
        },
    ))
}

// ---------------------------------------------------------------------------------------------
// Tests: a writer that keeps no tally, as an older build's.

#[cfg(test)]
fn skipping_roots() -> &'static Mutex<Vec<std::path::PathBuf>> {
    static ROOTS: std::sync::OnceLock<Mutex<Vec<std::path::PathBuf>>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

#[cfg(test)]
fn skipped(root: &Path) -> bool {
    skipping_roots()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|skipping| skipping == root)
}

#[cfg(not(test))]
fn skipped(_root: &Path) -> bool {
    false
}

/// Tests: while armed for a state root, a writer there neither reads nor writes the usage tally, as
/// an older build's does not.
#[cfg(test)]
pub(super) struct LedgerUsageTallySkipGate {
    root: std::path::PathBuf,
}

#[cfg(test)]
impl LedgerUsageTallySkipGate {
    /// Arms the gate for `state_root`, an existing directory.
    pub(super) fn arm(state_root: &Path) -> std::io::Result<Self> {
        let root = state_root.canonicalize()?;
        skipping_roots()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(root.clone());
        Ok(Self { root })
    }
}

#[cfg(test)]
impl Drop for LedgerUsageTallySkipGate {
    fn drop(&mut self) {
        skipping_roots()
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|skipping| *skipping != self.root);
    }
}
