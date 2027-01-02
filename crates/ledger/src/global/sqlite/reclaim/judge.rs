// SPDX-License-Identifier: AGPL-3.0-only

//! The judgment of a reclaim plan: each record of the ledger once, whether it may go.
//!
//! A record goes only when its type is a step or an observation by class, its look-back has passed by
//! the clock and by the ledger's order, and no rule of [`LedgerReclaimRule`] keeps it. Every read of an
//! index that could miss a record that keeps another is checked for being whole, or the record it
//! cannot tell about stays.
//!
//! The judgment reads records that may go themselves (the end of a step finishes its press), so a
//! ledger is judged whole before anything of it goes, never a part at a time.

use super::super::{
    SqlValue, authenticated_head, decode, encode, failure, frame_refs, read_history_rows,
    refuse_unsupported_format, report_read, rows_end_at, run_facts, sql_error, stored_record_hash,
    tagged::publication_looked_at, time_start, views,
};
use super::plan::{
    LedgerReclaimAmount, LedgerReclaimBits, LedgerReclaimClass, LedgerReclaimKept,
    LedgerReclaimKind, LedgerReclaimLines, LedgerReclaimPlan, LedgerReclaimRule,
    LedgerReclaimStartLine, LedgerReclaimUndecided, LedgerReclaimUnfinished,
    LedgerReclaimUnfinishedRuns, LedgerReclaimUnjudged, RULE_VERSION,
};
use super::{
    LedgerReclaimCutoffs, LedgerReclaimHold, LedgerReclaimInputs, LedgerReclaimPass,
    LedgerReclaimStarts, PLAN, Watch, identifier,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::StoredEventRecord;
use crate::global::history::{DEFAULT_HISTORY_PAGE_ROWS, HistorySelection, MAX_HISTORY_PAGE_ROWS};
use crate::global::retention::{OwnersAhead, owners_ahead, read_for_owners};
use crate::global::storage::UniqueJsonValue;
use crate::global::{
    GlobalLedgerError, GlobalLedgerResult, LedgerIndexRole, instance_fact_state_key,
};
use actingcommand_contract::outcome::Code;
use actingcommand_contract::{
    ArtifactId, EventPayload, EventQuery, EventSeverity, EventSource, EventType, FactPayload,
    InstanceId, LedgerHeld, RunId,
};
use actingcommand_runtime_database::{RuntimeDatabase, digest};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, Row, params_from_iter};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// The most rows a page of the next start's history reads may have, whatever its
/// `ledger_observer.history_page_rows` is then: what the plan keeps holds for every setting.
const ANY_PAGE_ROWS: u64 = MAX_HISTORY_PAGE_ROWS as u64;

/// Each run's first and last record, from the run's link index alone.
const RUN_SPANS: &str = "SELECT run_id,MIN(sequence),MAX(sequence) FROM ledger_links INDEXED BY ledger_links_run WHERE run_id>'' GROUP BY run_id";
/// The records of a type that belong to a run: the type index and the link row's key.
const RUN_RECORDS: &str = "SELECT e.sequence,l.run_id FROM ledger_events e INDEXED BY ledger_view_index_type_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?1 AND e.sequence>?2 AND e.sequence<=?3 AND l.run_id IS NOT NULL ORDER BY e.sequence";
/// The presses of the runs' steps and what becomes of one, in the ledger's order, each with its run and
/// the action of its step: a press was announced (0), its effect completed or its step finished (1), an
/// input of the run was made (2, whose own action is another one). Each part is in order by the type
/// index, so they are merged and nothing is sorted.
const STEP_EFFECTS: &str = "SELECT e.sequence,l.run_id,l.action_id,0 FROM ledger_events e INDEXED BY ledger_view_index_type_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?1 AND e.sequence>?5 AND e.sequence<=?6 AND l.run_id IS NOT NULL UNION ALL SELECT e.sequence,l.run_id,l.action_id,1 FROM ledger_events e INDEXED BY ledger_view_index_type_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?2 AND e.sequence>?5 AND e.sequence<=?6 AND l.run_id IS NOT NULL UNION ALL SELECT e.sequence,l.run_id,l.action_id,1 FROM ledger_events e INDEXED BY ledger_view_index_type_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?3 AND e.sequence>?5 AND e.sequence<=?6 AND l.run_id IS NOT NULL UNION ALL SELECT e.sequence,l.run_id,l.action_id,2 FROM ledger_events e INDEXED BY ledger_view_index_type_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?4 AND e.sequence>?5 AND e.sequence<=?6 AND l.run_id IS NOT NULL ORDER BY 1";
/// The records of a type with their runs and times.
const TIMED_RECORDS: &str = "SELECT e.sequence,l.run_id,e.timestamp_unix_ms FROM ledger_events e INDEXED BY ledger_view_index_type_v1 LEFT JOIN ledger_links l ON l.sequence=e.sequence WHERE e.event_type=?1 AND e.sequence>?2 AND e.sequence<=?3 ORDER BY e.sequence";
/// The records of a type with their bytes.
const STORED_RECORDS: &str = "SELECT sequence,canonical_record FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>?2 AND sequence<=?3 ORDER BY sequence";
/// What the run index says of the runs' ends.
const TERMINAL_FACTS: &str = "SELECT sequence,kind,code FROM ledger_run_facts WHERE sequence>=?1 AND sequence<=?2 ORDER BY sequence";
/// Every row of the index table: a few thousand.
const INDEX_NAMES: &str = "SELECT role,sequence FROM ledger_index";
/// The bytes of the record at a sequence, when it is of a type.
const RECORD_OF_TYPE: &str =
    "SELECT canonical_record FROM ledger_events NOT INDEXED WHERE sequence=?1 AND event_type=?2";
const RUN_OF: &str = "SELECT run_id FROM ledger_links WHERE sequence=?1";
const INSTANCE_OF_RUN: &str = "SELECT instance_id FROM ledger_links INDEXED BY ledger_links_run WHERE run_id=?1 AND instance_id IS NOT NULL ORDER BY sequence LIMIT 1";
const ARTIFACT_RECORDS: &str = "SELECT a.sequence,a.run_id,l.run_id,a.frame_id FROM ledger_artifacts a INDEXED BY ledger_artifacts_artifact LEFT JOIN ledger_links l ON l.sequence=a.sequence WHERE a.artifact_id=?1";
const FRAME_RECORDS: &str =
    "SELECT sequence FROM ledger_links INDEXED BY ledger_links_frame WHERE frame_id=?1";
const NAMING_RECORDS: &str =
    "SELECT sequence FROM ledger_frame_refs WHERE target_kind=?1 AND target_id=?2";
const TIME_OF: &str = "SELECT timestamp_unix_ms FROM ledger_events WHERE sequence=?1";
/// Of the records before a place and a time, the one of the latest time, the last of them where several
/// name it: by the time index from its end.
const LATEST_BEFORE: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_time_v1 WHERE timestamp_unix_ms<?1 AND sequence<?2 ORDER BY timestamp_unix_ms DESC,sequence DESC LIMIT 1";
/// The runs of the records of a stretch of time, by the time index.
const RUNS_OF_TIME: &str = "SELECT l.run_id FROM ledger_events e INDEXED BY ledger_view_index_time_v1 CROSS JOIN ledger_links l ON l.sequence=e.sequence WHERE e.timestamp_unix_ms>=?1 AND e.timestamp_unix_ms<=?2 AND l.run_id IS NOT NULL";
/// Every record in the ledger's order, with its link row, by both tables' keys. The length of a BLOB is
/// in its row's header: no record is read.
pub(super) const WALK: &str = "SELECT e.sequence,e.event_type,e.severity,e.origin_source,e.timestamp_unix_ms,length(e.canonical_record),l.sequence,l.instance_id,l.run_id FROM ledger_events e NOT INDEXED LEFT JOIN ledger_links l ON l.sequence=e.sequence WHERE e.sequence>?1 AND e.sequence<=?2 ORDER BY e.sequence";

/// Tests: every statement of the plan, for the plan check; [`INDEX_NAMES`] reads its table whole.
#[cfg(test)]
pub(super) const STATEMENTS: [&str; 15] = [
    RUN_SPANS,
    RUN_RECORDS,
    STEP_EFFECTS,
    TIMED_RECORDS,
    STORED_RECORDS,
    TERMINAL_FACTS,
    RECORD_OF_TYPE,
    RUN_OF,
    INSTANCE_OF_RUN,
    ARTIFACT_RECORDS,
    FRAME_RECORDS,
    NAMING_RECORDS,
    LATEST_BEFORE,
    RUNS_OF_TIME,
    WALK,
];

/// One bit for each sequence from 1 through the head, as `plan.bits` has them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bits(pub(super) Vec<u8>);

impl Bits {
    pub(super) fn through(head: u64) -> GlobalLedgerResult<Self> {
        usize::try_from(head.div_ceil(8))
            .map(|bytes| Self(vec![0; bytes]))
            .map_err(|_| {
                failure(
                    LedgerCode::LedgerSnapshotOverflow.code(),
                    LedgerLocation::CountSqliteBytes.location(),
                )
            })
    }

    /// The byte and the bit of `sequence`; none for 0.
    fn place(sequence: u64) -> Option<(usize, u8)> {
        let at = sequence.checked_sub(1)?;
        Some((usize::try_from(at / 8).ok()?, 1 << (at % 8)))
    }

    /// A sequence past the head names no record of this plan.
    pub(super) fn set(&mut self, sequence: u64) {
        if let Some((byte, bit)) = Self::place(sequence)
            && let Some(byte) = self.0.get_mut(byte)
        {
            *byte |= bit;
        }
    }

    pub(super) fn has(&self, sequence: u64) -> bool {
        Self::place(sequence)
            .and_then(|(byte, bit)| Some(self.0.get(byte)? & bit != 0))
            .unwrap_or(false)
    }

    /// How many are set.
    pub(super) fn count(&self) -> u64 {
        self.0.iter().map(|byte| u64::from(byte.count_ones())).sum()
    }

    /// Those of these that are set in `other` too, which may be shorter.
    pub(super) fn and(mut self, other: &[u8]) -> Self {
        for (at, byte) in self.0.iter_mut().enumerate() {
            *byte &= other.get(at).copied().unwrap_or(0);
        }
        self
    }

    /// The first that is set.
    pub(super) fn first(&self) -> Option<u64> {
        let at = self.0.iter().position(|byte| *byte != 0)?;
        let bit = u64::from(self.0[at].trailing_zeros());
        Some(at as u64 * 8 + bit + 1)
    }

    /// Each that is set, in order.
    pub(super) fn each(&self) -> impl Iterator<Item = u64> + '_ {
        (0_u64..)
            .zip(self.0.iter().copied())
            .filter(|(_, byte)| *byte != 0)
            .flat_map(|(at, byte)| {
                (0_u64..8)
                    .filter(move |bit| byte & (1_u8 << *bit) != 0)
                    .map(move |bit| at * 8 + bit + 1)
            })
    }
}

/// The end of a look-back, by the clock and by the ledger's order.
#[derive(Clone, Copy)]
struct Expiry {
    before_unix_ms: u64,
    /// The record after the latest one that has outlived the look-back. Nothing in the ledger promises
    /// that its times only rise: a clock that was set back writes old times after newer records. So
    /// none from the first record of that time or a later one on has outlived it, whatever time it
    /// names; and none after the latest time before that record either, for it was written after a
    /// record whose clock was ahead of its own: a machine that was off for longer than the look-back and
    /// came up with its clock reset leaves no record within the look-back before such a stretch.
    before_sequence: u64,
}

impl Expiry {
    fn of(ledger: &Ledger<'_>, before_unix_ms: u64) -> GlobalLedgerResult<Self> {
        let first_after = time_start(ledger.connection, before_unix_ms)?
            .unwrap_or_else(|| ledger.head.saturating_add(1));
        let mut latest = None;
        let values = [before_unix_ms, first_after].map(|value| SqlValue::Integer(encode(value)));
        ledger.each(LATEST_BEFORE, &values, |row| {
            latest = Some(ordered(row, 0)?);
            Ok(())
        })?;
        Ok(Self {
            before_unix_ms,
            before_sequence: latest.map_or(first_after, |latest: u64| latest.saturating_add(1)),
        })
    }
}

/// The ends of the three look-backs ([`LedgerReclaimCutoffs`]).
#[derive(Clone, Copy)]
struct Expiries {
    observations: Expiry,
    steps: Expiry,
    evidence: Expiry,
}

impl Expiries {
    fn of(ledger: &Ledger<'_>, cutoffs: LedgerReclaimCutoffs) -> GlobalLedgerResult<Self> {
        Ok(Self {
            observations: Expiry::of(ledger, cutoffs.observations_before_unix_ms)?,
            steps: Expiry::of(ledger, cutoffs.steps_before_unix_ms)?,
            evidence: Expiry::of(ledger, cutoffs.evidence_before_unix_ms)?,
        })
    }

    fn lines(&self) -> LedgerReclaimLines {
        LedgerReclaimLines {
            observations_before_sequence: self.observations.before_sequence,
            steps_before_sequence: self.steps.before_sequence,
            evidence_before_sequence: self.evidence.before_sequence,
        }
    }
}

/// A place in the ledger and the time it names.
#[derive(Clone, Copy)]
struct Moment {
    sequence: u64,
    at_unix_ms: u64,
}

impl Moment {
    /// The later of the two by each of its members: what is over by both is over by this.
    fn or_later(self, other: Self) -> Self {
        Self {
            sequence: self.sequence.max(other.sequence),
            at_unix_ms: self.at_unix_ms.max(other.at_unix_ms),
        }
    }
}

/// The end of a run.
#[derive(Clone, Copy)]
struct Terminal {
    at: Moment,
    succeeded: bool,
    /// It is, or may be, the one a start writes for a run its predecessor was cut in.
    cut: bool,
    /// The run index tells what it is. A record of the same type that the index does not list (a
    /// client's own) ends the run only when the index lists none.
    indexed: bool,
}

/// What the first pass knows of a run.
#[derive(Default)]
struct Run {
    first_sequence: u64,
    last_sequence: u64,
    requested: bool,
    dispatches_admitted: u64,
    dispatches_completed: u64,
    /// It began a step: what the step does is announced (a press) or is not (starting the
    /// application, a program of somebody else's).
    began: bool,
    /// The actions of its steps whose latest press has no end yet, each with whether the run recorded
    /// an input after that press and before its next one.
    open_effects: BTreeMap<String, bool>,
    /// The action of its latest press.
    latest_press: Option<String>,
    /// The index table still holds one of its intents open.
    open_intent: bool,
    terminal: Option<Terminal>,
    last_capture: Option<u64>,
    first_entry: Option<u64>,
    live_frame: bool,
    kept_frame: bool,
    held: bool,
    /// Its terminal; without one, the start after its last record. None while its start goes on.
    settled: Option<Moment>,
}

impl Run {
    fn ends(&mut self, next: Terminal) {
        self.terminal = Some(match self.terminal {
            Some(known) if known.indexed && !next.indexed => known,
            Some(known) if known.indexed == next.indexed => Terminal {
                at: known.at.or_later(next.at),
                succeeded: known.succeeded && next.succeeded,
                cut: known.cut || next.cut,
                indexed: known.indexed,
            },
            _ => next,
        });
    }

    fn succeeded(&self) -> bool {
        self.terminal.is_some_and(|terminal| terminal.succeeded)
    }

    /// Why what it began has no known end, if it has none.
    ///
    /// Every attempt of a step has an action of its own, and a press is ended by a later record of its
    /// own action alone: by the completion of its effect, or by the end of the step, which is written
    /// only where every input of the step was made. How many there are of each tells nothing: starting
    /// the application completes an effect nobody announced, and a list is scrolled, or several things
    /// are chosen, by more presses than are completed.
    ///
    /// A list that was scrolled and never showed what the step looked for ends the run without the end
    /// of the step, though every press of it was made, which the run's own input records say. Such a
    /// run stays whole as well, and is counted apart from one whose press may not have been made.
    fn unfinished(&self) -> Option<LedgerReclaimUnfinished> {
        if self.open_effects.values().any(|made| !made) {
            Some(LedgerReclaimUnfinished::OpenEffect)
        } else if self.dispatches_admitted > self.dispatches_completed {
            Some(LedgerReclaimUnfinished::OpenDispatch)
        } else if self.open_intent {
            Some(LedgerReclaimUnfinished::OpenIntent)
        } else if self.began && self.terminal.is_none_or(|terminal| terminal.cut) {
            Some(LedgerReclaimUnfinished::Cut)
        } else if !self.open_effects.is_empty() {
            Some(LedgerReclaimUnfinished::MadeEffect)
        } else {
            None
        }
    }
}

/// The runs, by their ids' stored texts.
#[derive(Default)]
struct Runs(HashMap<String, Run>);

impl Runs {
    fn named(&mut self, id: Option<&str>) -> Option<&mut Run> {
        self.0.get_mut(id?)
    }
}

/// The records something names, and the runs' facts the walk asks for.
struct Named {
    by_index: Bits,
    by_projection: Bits,
    by_live_frame: Bits,
    by_kept_frame: Bits,
    last_named: Bits,
    facts: Bits,
    /// What a start looks at beside the latest record of a fact.
    looked_at: Bits,
    first_entries: Bits,
    /// A fact or a performance summary whose payload does not decode.
    unreadable: Bits,
    /// The last record before the steps' cutoff.
    fact_watermark: u64,
    /// The latest record of each tagged key, as the index table names it for the next start.
    latest_of_keys: Vec<u64>,
}

impl Named {
    /// Nothing named yet, of a ledger whose steps expire by `steps`.
    fn before(head: u64, steps: Expiry) -> GlobalLedgerResult<Self> {
        Ok(Self {
            by_index: Bits::through(head)?,
            by_projection: Bits::through(head)?,
            by_live_frame: Bits::through(head)?,
            by_kept_frame: Bits::through(head)?,
            last_named: Bits::through(head)?,
            facts: Bits::through(head)?,
            looked_at: Bits::through(head)?,
            first_entries: Bits::through(head)?,
            unreadable: Bits::through(head)?,
            fact_watermark: steps.before_sequence.saturating_sub(1),
            latest_of_keys: Vec::new(),
        })
    }
}

/// One read transaction at the ledger's head.
struct Ledger<'a> {
    connection: &'a Connection,
    head: u64,
    watch: &'a Watch,
}

impl Ledger<'_> {
    /// Hands each row of a statement to `visit`.
    fn each(
        &self,
        sql: &str,
        values: &[SqlValue],
        mut visit: impl FnMut(&Row<'_>) -> GlobalLedgerResult<()>,
    ) -> GlobalLedgerResult<()> {
        let mut statement = self.connection.prepare_cached(sql).map_err(sql_failed)?;
        let mut rows = statement
            .query(params_from_iter(values.iter()))
            .map_err(sql_failed)?;
        while let Some(row) = rows.next().map_err(sql_failed)? {
            visit(row)?;
        }
        Ok(())
    }

    /// The records of `event_type` through `through` by a statement whose first column is the
    /// sequence.
    fn of_type(
        &self,
        sql: &str,
        event_type: EventType,
        through: u64,
        mut visit: impl FnMut(u64, &Row<'_>) -> GlobalLedgerResult<()>,
    ) -> GlobalLedgerResult<()> {
        let values = [
            SqlValue::Text(views::key(event_type)?),
            SqlValue::Integer(encode(0)),
            SqlValue::Integer(encode(through)),
        ];
        self.each(sql, &values, |row| {
            let sequence = ordered(row, 0)?;
            self.watch.at(sequence);
            visit(sequence, row)
        })
    }

    /// The records of `event_type` that belong to a run.
    fn of_runs(
        &self,
        event_type: EventType,
        runs: &mut Runs,
        mut mark: impl FnMut(&mut Run, u64),
    ) -> GlobalLedgerResult<()> {
        self.of_type(RUN_RECORDS, event_type, self.head, |sequence, row| {
            if let Some(run) = runs.named(text(row, 1)?) {
                mark(run, sequence);
            }
            Ok(())
        })
    }
}

fn sql_failed(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, PLAN.location())
}

/// A column that holds something the ledger never stores there.
fn unreadable() -> GlobalLedgerError {
    failure(LedgerCode::InvalidSqliteValue.code(), PLAN.location())
}

/// A sequence or a time, as the ledger's tables store them.
pub(super) fn ordered(row: &Row<'_>, column: usize) -> GlobalLedgerResult<u64> {
    match row.get_ref(column).map_err(sql_failed)? {
        ValueRef::Integer(value) => Ok(decode(value)),
        _ => Err(unreadable()),
    }
}

/// A plain count of bytes.
pub(super) fn count(row: &Row<'_>, column: usize) -> GlobalLedgerResult<u64> {
    match row.get_ref(column).map_err(sql_failed)? {
        ValueRef::Integer(value) => u64::try_from(value).map_err(|_| unreadable()),
        _ => Err(unreadable()),
    }
}

pub(super) fn text<'r>(row: &'r Row<'_>, column: usize) -> GlobalLedgerResult<Option<&'r str>> {
    match row.get_ref(column).map_err(sql_failed)? {
        ValueRef::Null => Ok(None),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes)
            .map(Some)
            .map_err(|_| unreadable()),
        _ => Err(unreadable()),
    }
}

/// The payload of a stored record; none when it does not decode.
fn payload(row: &Row<'_>, column: usize) -> GlobalLedgerResult<Option<EventPayload>> {
    let ValueRef::Blob(record) = row.get_ref(column).map_err(sql_failed)? else {
        return Ok(None);
    };
    Ok(serde_json::from_slice::<UniqueJsonValue>(record)
        .ok()
        .and_then(|value| serde_json::from_value::<StoredEventRecord>(value.0).ok())
        .map(|stored| stored.payload().clone()))
}

/// Judges every record through the head of `connection`'s snapshot.
pub(super) fn judge(
    database: &RuntimeDatabase,
    connection: &Connection,
    inputs: &LedgerReclaimInputs,
    watch: &Watch,
) -> GlobalLedgerResult<LedgerReclaimPlan> {
    refuse_unsupported_format(connection)?;
    // Every pass is driven by the derived indexes: a root no writer of them opened is refused.
    if !views::installed(connection)? {
        return Err(failure(
            LedgerCode::LedgerSchemaIncomplete.code(),
            LedgerLocation::VerifyLedgerViews.location(),
        ));
    }
    let (head, head_sha256) = authenticated_head(database, connection)?;
    let head_row_is_the_heads = rows_end_at(connection, head, None)?
        && (head == 0 || Some(stored_record_hash(connection, head, None, &mut 0)?) == head_sha256);
    if !head_row_is_the_heads {
        return Err(failure(
            LedgerCode::LedgerMetaMismatch.code(),
            LedgerLocation::VerifySqliteHead.location(),
        ));
    }
    watch.head(head);
    let ledger = Ledger {
        connection,
        head,
        watch,
    };
    let expiries = Expiries::of(&ledger, inputs.cutoffs)?;
    let starts = starts(&ledger)?;
    let owners = next_owners(database, &ledger, &starts, ANY_PAGE_ROWS)?;
    let start_line = start_line(&ledger, &inputs.starts, owners.first_to_settle);
    let mut named = Named::before(head, expiries.steps)?;
    let mut runs = runs(&ledger, inputs, &starts, &mut named)?;
    watch.enter(LedgerReclaimPass::Named);
    name_records(&ledger, inputs, start_line.sequence, &mut runs, &mut named)?;
    name_looked_at(&ledger, &mut named)?;
    watch.enter(LedgerReclaimPass::Records);
    let judged = Judge {
        expiries,
        start_line: start_line.sequence,
        owners_read_from: owners.read_from,
        holds: &inputs.holds,
        runs: &runs,
        named: &named,
    }
    .walk(&ledger)?;

    let mut head_unix_ms = None;
    if head > 0 {
        ledger.each(TIME_OF, &[SqlValue::Integer(encode(head))], |row| {
            head_unix_ms = Some(ordered(row, 0)?);
            Ok(())
        })?;
    }
    let bits = LedgerReclaimBits {
        sequences: head,
        byte_count: judged.removed.0.len() as u64,
        sha256: digest(&judged.removed.0),
    };
    Ok(LedgerReclaimPlan {
        rule_version: RULE_VERSION,
        head_sequence: head,
        head_sha256,
        head_unix_ms,
        cutoffs: inputs.cutoffs,
        cutoff_lines: expiries.lines(),
        start_line,
        fact_watermark: named.fact_watermark,
        holds: inputs.holds.clone(),
        stored_files: inputs.files.counts(),
        total: judged.total,
        remove: judged.remove,
        undecided: judged.undecided,
        kinds: judged.kinds,
        kept: judged.kept,
        unfinished: judged.unfinished,
        unjudged: judged.unjudged,
        bits,
        removed: judged.removed.0,
    })
}

/// The daemon's starts, each its record and its time, in the ledger's order.
fn starts(ledger: &Ledger<'_>) -> GlobalLedgerResult<Vec<(u64, u64)>> {
    let mut starts = Vec::new();
    for event_type in [EventType::RuntimeStarted, EventType::RuntimeTakeover] {
        ledger.of_type(TIMED_RECORDS, event_type, ledger.head, |sequence, row| {
            starts.push((sequence, ordered(row, 2)?));
            Ok(())
        })?;
    }
    starts.sort_unstable();
    Ok(starts)
}

/// The start line of the ledger `connection` reads, whose head is `head`, alone: how far back the next
/// start would read in it.
pub(super) fn start_line_of(
    database: &RuntimeDatabase,
    connection: &Connection,
    head: u64,
    known: &LedgerReclaimStarts,
    watch: &Watch,
) -> GlobalLedgerResult<LedgerReclaimStartLine> {
    let ledger = Ledger {
        connection,
        head,
        watch,
    };
    let owners = next_owners(database, &ledger, &starts(&ledger)?, ANY_PAGE_ROWS)?;
    Ok(start_line(&ledger, known, owners.first_to_settle))
}

/// What the next start needs of the owner records, whose history reads have pages of up to `page_rows`
/// rows.
fn next_owners(
    database: &RuntimeDatabase,
    ledger: &Ledger<'_>,
    starts: &[(u64, u64)],
    page_rows: u64,
) -> GlobalLedgerResult<OwnersAhead> {
    let sequences = starts
        .iter()
        .map(|(sequence, _)| *sequence)
        .collect::<Vec<_>>();
    owners_ahead(&sequences, ledger.head, page_rows, |event_type, range| {
        ledger.watch.go_on()?;
        let query = EventQuery {
            event_type: Some(event_type),
            ..EventQuery::default()
        };
        read_history_rows(
            database,
            ledger.connection,
            (&HistorySelection::of(&query), None),
            range,
            DEFAULT_HISTORY_PAGE_ROWS,
        )?
        .into_iter()
        .map(report_read::restored)
        .collect()
    })
}

/// Tests: from where on the open of a start whose history reads have pages of `page_rows` rows reads the
/// owner records of the closed `database`, as [`LedgerReclaimRule::ReadBackByStart`] has it.
#[cfg(test)]
pub(in crate::global) fn owners_read_from_for_test(
    database: &RuntimeDatabase,
    page_rows: u64,
) -> GlobalLedgerResult<u64> {
    let connection = database.connection(PLAN.location())?;
    let (head, _) = authenticated_head(database, &connection)?;
    let watch = Watch::new(|_| false);
    let ledger = Ledger {
        connection: &connection,
        head,
        watch: &watch,
    };
    let owners = next_owners(database, &ledger, &starts(&ledger)?, page_rows)?;
    Ok(owners.read_from)
}

/// The start line, and what it is the least of.
fn start_line(
    ledger: &Ledger<'_>,
    known: &LedgerReclaimStarts,
    owner_epochs: Option<u64>,
) -> LedgerReclaimStartLine {
    // As the frame cleaner asks it: an extent that cannot be read covers nothing.
    let frame_index_whole = matches!(
        frame_refs::read_extent(ledger.connection),
        Ok(Some((1, through))) if through >= ledger.head
    );
    let named = [
        owner_epochs,
        known.contained_settlement,
        known.planning_checkpoint,
        known.fact_snapshot,
    ];
    let dump_waits = known.dump_waits;
    let sequence = named
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .filter(|_| frame_index_whole && !dump_waits)
        .and_then(|named| named.into_iter().min())
        .map_or(1, |least| least.max(1));
    let [
        owner_epochs,
        contained_settlement,
        planning_checkpoint,
        fact_snapshot,
    ] = named;
    LedgerReclaimStartLine {
        sequence,
        owner_epochs,
        contained_settlement,
        planning_checkpoint,
        fact_snapshot,
        frame_index_whole,
        dump_waits,
    }
}

/// The first pass: the runs, from the indexes, the link rows and the run index. It also takes what the
/// index table names.
fn runs(
    ledger: &Ledger<'_>,
    inputs: &LedgerReclaimInputs,
    starts: &[(u64, u64)],
    named: &mut Named,
) -> GlobalLedgerResult<Runs> {
    ledger.watch.enter(LedgerReclaimPass::Runs);
    let mut runs = Runs::default();
    ledger.each(RUN_SPANS, &[], |row| {
        let id = text(row, 0)?.ok_or_else(unreadable)?;
        let run = Run {
            first_sequence: ordered(row, 1)?,
            last_sequence: ordered(row, 2)?,
            ..Run::default()
        };
        runs.0.insert(id.to_owned(), run);
        Ok(())
    })?;
    hold_runs(ledger, &inputs.holds, &mut runs)?;

    ledger.of_runs(EventType::TaskRequested, &mut runs, |run, _| {
        run.requested = true;
    })?;
    ledger.of_runs(EventType::PolicyDispatchAdmitted, &mut runs, |run, _| {
        run.dispatches_admitted += 1;
    })?;
    ledger.of_runs(EventType::PolicyDispatchCompleted, &mut runs, |run, _| {
        run.dispatches_completed += 1;
    })?;
    ledger.of_runs(EventType::TaskStepStarted, &mut runs, |run, _| {
        run.began = true;
    })?;
    effects(ledger, &mut runs)?;
    ledger.of_runs(EventType::CaptureCompleted, &mut runs, |run, sequence| {
        run.last_capture = Some(sequence);
    })?;
    ledger.of_runs(EventType::TaskEntryPreflight, &mut runs, |run, sequence| {
        run.first_entry.get_or_insert(sequence);
    })?;

    let indexed = indexed_terminals(ledger, inputs.cut_run)?;
    for (event_type, succeeded) in [
        (EventType::TaskCompleted, true),
        (EventType::TaskFailed, false),
        (EventType::TaskCancelled, false),
    ] {
        ledger.of_type(TIMED_RECORDS, event_type, ledger.head, |sequence, row| {
            if let Some(run) = runs.named(text(row, 1)?) {
                let known = indexed.get(&sequence).copied();
                run.ends(Terminal {
                    at: Moment {
                        sequence,
                        at_unix_ms: ordered(row, 2)?,
                    },
                    succeeded,
                    // A start writes a cancellation; of one the run index does not list, nothing says
                    // that it was not that.
                    cut: known.unwrap_or(event_type == EventType::TaskCancelled),
                    indexed: known.is_some(),
                });
            }
            Ok(())
        })?;
    }

    let mut open = Vec::new();
    ledger.each(INDEX_NAMES, &[], |row| {
        let sequence = ordered(row, 1)?;
        named.by_index.set(sequence);
        let role = text(row, 0)?;
        if role == Some(LedgerIndexRole::Open.column()) {
            open.push(sequence);
        } else if role == Some(LedgerIndexRole::State.column()) {
            named.latest_of_keys.push(sequence);
        }
        Ok(())
    })?;
    for sequence in open {
        ledger.each(RUN_OF, &[SqlValue::Integer(encode(sequence))], |row| {
            if let Some(run) = runs.named(text(row, 0)?) {
                run.open_intent = true;
            }
            Ok(())
        })?;
    }

    for run in runs.0.values_mut() {
        run.settled = match run.terminal {
            Some(terminal) => Some(terminal.at),
            None => starts
                .get(starts.partition_point(|(sequence, _)| *sequence <= run.last_sequence))
                .map(|(sequence, at_unix_ms)| Moment {
                    sequence: *sequence,
                    at_unix_ms: *at_unix_ms,
                }),
        };
        if !run.succeeded()
            && let Some(frame) = run.last_capture
        {
            named.last_named.set(frame);
        }
        if !run.requested
            && run.terminal.is_none()
            && let Some(entry) = run.first_entry
        {
            named.first_entries.set(entry);
        }
    }
    Ok(runs)
}

/// The presses the runs' steps began, which of them have an end, and after which of the others the run
/// recorded an input ([`Run::unfinished`]). A press without an action cannot be found again: it stays
/// open.
fn effects(ledger: &Ledger<'_>, runs: &mut Runs) -> GlobalLedgerResult<()> {
    let mut values = Vec::new();
    for event_type in [
        EventType::TaskEffectIntent,
        EventType::TaskEffectCompleted,
        EventType::TaskStepFinished,
        EventType::InputCommitted,
    ] {
        values.push(SqlValue::Text(views::key(event_type)?));
    }
    values.extend([0, ledger.head].map(|sequence| SqlValue::Integer(encode(sequence))));
    ledger.each(STEP_EFFECTS, &values, |row| {
        ledger.watch.at(ordered(row, 0)?);
        let Some(run) = runs.named(text(row, 1)?) else {
            return Ok(());
        };
        let action = text(row, 2)?;
        match count(row, 3)? {
            0 => {
                let action = action.unwrap_or_default().to_owned();
                run.began = true;
                run.open_effects.insert(action.clone(), false);
                run.latest_press = Some(action);
            }
            1 => {
                if let Some(action) = action {
                    run.open_effects.remove(action);
                }
            }
            _ => {
                if let Some(made) = run
                    .latest_press
                    .as_ref()
                    .and_then(|press| run.open_effects.get_mut(press))
                {
                    *made = true;
                }
            }
        }
        Ok(())
    })
}

/// The terminals the run index lists, by their sequences: whether each is the one a start writes for a
/// run its predecessor was cut in, whose code is `cut_run`. None of a root without the index.
fn indexed_terminals(ledger: &Ledger<'_>, cut_run: Code) -> GlobalLedgerResult<HashMap<u64, bool>> {
    let mut terminals = HashMap::new();
    let Some((from, through)) = run_facts::read_coverage(ledger.connection)? else {
        return Ok(terminals);
    };
    let range = [from, through].map(|sequence| SqlValue::Integer(encode(sequence)));
    ledger.each(TERMINAL_FACTS, &range, |row| {
        if matches!(text(row, 1)?, Some("completed" | "failed" | "cancelled")) {
            let cut = text(row, 2)? == Some(cut_run.as_str());
            terminals.insert(ordered(row, 0)?, cut);
        }
        Ok(())
    })?;
    Ok(terminals)
}

/// The runs the holds keep whole: the one a hold names; and of a range's application, each that lies
/// over a part of it or has a record of its time, whatever the place of that record.
fn hold_runs(
    ledger: &Ledger<'_>,
    holds: &[LedgerReclaimHold],
    runs: &mut Runs,
) -> GlobalLedgerResult<()> {
    for hold in holds {
        ledger.watch.go_on()?;
        let (from_sequence, to_sequence, times) = match &hold.held {
            LedgerHeld::Run { run_id } => {
                if let Some(run) = runs.named(Some(&views::key(run_id)?)) {
                    run.held = true;
                }
                continue;
            }
            LedgerHeld::Range {
                from_sequence,
                to_sequence,
                from_unix_ms,
                to_unix_ms,
                ..
            } => (*from_sequence, *to_sequence, [*from_unix_ms, *to_unix_ms]),
        };
        let mut touched = runs
            .0
            .iter()
            .filter(|(_, run)| {
                run.first_sequence <= to_sequence && from_sequence <= run.last_sequence
            })
            .map(|(id, _)| id.clone())
            .collect::<HashSet<_>>();
        let times = times.map(|at| SqlValue::Integer(encode(at)));
        ledger.each(RUNS_OF_TIME, &times, |row| {
            if let Some(id) = text(row, 0)?
                && !touched.contains(id)
            {
                touched.insert(id.to_owned());
            }
            Ok(())
        })?;
        for id in touched {
            ledger.watch.go_on()?;
            let mut instance = None;
            ledger.each(INSTANCE_OF_RUN, &[SqlValue::Text(id.clone())], |row| {
                instance = text(row, 0)?.and_then(identifier::<InstanceId>);
                Ok(())
            })?;
            // Of the range only its application is asked here.
            if hold.held.covers(None, None, instance.as_ref(), None)
                && let Some(run) = runs.named(Some(&id))
            {
                run.held = true;
            }
        }
    }
    Ok(())
}

/// The second pass: the records the State projection, the stored files, the facts and the starts name.
fn name_records(
    ledger: &Ledger<'_>,
    inputs: &LedgerReclaimInputs,
    start_line: u64,
    runs: &mut Runs,
    named: &mut Named,
) -> GlobalLedgerResult<()> {
    for sequence in &inputs.projection_sequences {
        named.by_projection.set(*sequence);
    }
    for id in &inputs.files.live_frames {
        for run in name_frame(ledger, id, &mut named.by_live_frame)? {
            if let Some(run) = runs.named(Some(&run)) {
                run.live_frame = true;
            }
        }
    }
    for id in &inputs.files.kept_frames {
        for run in name_frame(ledger, id, &mut named.by_kept_frame)? {
            if let Some(run) = runs.named(Some(&run)) {
                run.kept_frame = true;
            }
        }
    }
    for id in &inputs.files.live_documents {
        ledger.watch.go_on()?;
        name_target(
            ledger,
            (frame_refs::ARTIFACT, views::key(id)?),
            &mut named.facts,
        )?;
    }

    // The facts through the watermark: of each key the latest publication, and beside it the latest
    // invalidation. The later of the two alone is not enough: a publication is written after it took
    // effect, and another thread may write what invalidates the reading before it in between, so that
    // the invalidation of an old reading can stand after the reading that holds. An older invalidation
    // that a tombstone of the State names stays as well, as every record the projection names does.
    for event_type in [EventType::FactPublished, EventType::FactInvalidated] {
        let mut latest = HashMap::<String, u64>::new();
        ledger.of_type(
            STORED_RECORDS,
            event_type,
            named.fact_watermark,
            |sequence, row| {
                let keys = payload(row, 1)?.map_or_else(Vec::new, |payload| fact_keys(&payload));
                if keys.is_empty() {
                    named.unreadable.set(sequence);
                }
                // In the ledger's order: the last one read of a key is its latest.
                latest.extend(keys.into_iter().map(|key| (key, sequence)));
                Ok(())
            },
        )?;
        for sequence in latest.into_values() {
            named.facts.set(sequence);
        }
    }

    // The summary that names another owner than the one before it: the first of each start among them.
    let mut owner = None;
    ledger.of_type(
        STORED_RECORDS,
        EventType::PerformanceSummary,
        start_line.saturating_sub(1),
        |sequence, row| {
            let Some(payload) = payload(row, 1)? else {
                named.unreadable.set(sequence);
                owner = None;
                return Ok(());
            };
            let capacity = payload
                .performance_summary()
                .and_then(|summary| summary.capacity());
            if let Some(capacity) = capacity
                && owner.replace(capacity.owner_epoch) != Some(capacity.owner_epoch)
            {
                named.last_named.set(sequence);
            }
            Ok(())
        },
    )
}

/// What the next start looks at beside the latest record of a fact: of each key whose latest record, as
/// the index table names it, is a `fact.invalidated`, the one publication the start's own load asks for
/// there ([`publication_looked_at`], which both ask), or none. That one is mostly an old one of another
/// key; without it the start would load the same, but it reads it, and what a start reads stays.
///
/// A latest record that does not decode hides which one that is. A start stops at such a record, and the
/// plan is refused.
fn name_looked_at(ledger: &Ledger<'_>, named: &mut Named) -> GlobalLedgerResult<()> {
    let invalidated = SqlValue::Text(views::key(EventType::FactInvalidated)?);
    for sequence in std::mem::take(&mut named.latest_of_keys) {
        ledger.watch.go_on()?;
        let values = [SqlValue::Integer(encode(sequence)), invalidated.clone()];
        ledger.each(RECORD_OF_TYPE, &values, |row| {
            let Some(EventPayload::Fact(FactPayload::Invalidated(ended))) = payload(row, 0)? else {
                return Err(
                    unreadable().with_detail(format!("record {sequence} is not a fact's end"))
                );
            };
            if let Some(published) =
                publication_looked_at(ledger.connection, sequence, ended.invalidation())?
            {
                named.looked_at.set(published);
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// The keys a fact record sets or drops, as the index table writes them.
fn fact_keys(payload: &EventPayload) -> Vec<String> {
    match payload {
        EventPayload::Fact(FactPayload::Published(published)) => published
            .records()
            .map(|record| instance_fact_state_key(&record.scope, &record.key))
            .collect(),
        EventPayload::Fact(FactPayload::Invalidated(invalidated)) => {
            let invalidation = invalidated.invalidation();
            vec![instance_fact_state_key(
                &invalidation.scope,
                &invalidation.key,
            )]
        }
        _ => Vec::new(),
    }
}

/// Marks every record that names the stored frame `id`, by its artifact, its frame link and the frame
/// index, and returns the runs it belongs to.
fn name_frame(
    ledger: &Ledger<'_>,
    id: &ArtifactId,
    named: &mut Bits,
) -> GlobalLedgerResult<BTreeSet<String>> {
    ledger.watch.go_on()?;
    let artifact = views::key(id)?;
    let (mut runs, mut frames) = (BTreeSet::new(), BTreeSet::new());
    ledger.each(
        ARTIFACT_RECORDS,
        &[SqlValue::Text(artifact.clone())],
        |row| {
            named.set(ordered(row, 0)?);
            for column in [1, 2] {
                runs.extend(text(row, column)?.map(str::to_owned));
            }
            frames.extend(text(row, 3)?.map(str::to_owned));
            Ok(())
        },
    )?;
    name_target(ledger, (frame_refs::ARTIFACT, artifact), named)?;
    for frame in frames {
        ledger.each(FRAME_RECORDS, &[SqlValue::Text(frame.clone())], |row| {
            named.set(ordered(row, 0)?);
            Ok(())
        })?;
        name_target(ledger, (frame_refs::FRAME, frame), named)?;
    }
    Ok(runs)
}

/// Marks the records whose payload names a target, by the frame index.
fn name_target(
    ledger: &Ledger<'_>,
    (kind, target): (&str, String),
    named: &mut Bits,
) -> GlobalLedgerResult<()> {
    let values = [SqlValue::Text(kind.to_owned()), SqlValue::Text(target)];
    ledger.each(NAMING_RECORDS, &values, |row| {
        named.set(ordered(row, 0)?);
        Ok(())
    })
}

/// One record as the walk reads it.
struct Record<'a> {
    sequence: u64,
    class: LedgerReclaimClass,
    /// A published or invalidated fact.
    fact: bool,
    /// Of a type the open of a start reads to tell the owners.
    for_owners: bool,
    /// At Warning or above; none for a severity this build does not know.
    warning: Option<bool>,
    of_the_lab: bool,
    at_unix_ms: u64,
    has_links: bool,
    instance: Option<&'a str>,
    run: Option<&'a str>,
}

enum Fate {
    Goes,
    Stays(LedgerReclaimRule),
    Undecided(LedgerReclaimUndecided),
}

/// The runs of one cause that did not finish what they began, and what stays because of them.
#[derive(Default)]
struct Unfinished<'a> {
    runs: HashSet<&'a str>,
    kept: LedgerReclaimAmount,
}

/// What the walk judges by.
struct Judge<'a> {
    expiries: Expiries,
    start_line: u64,
    /// From where on the next start's open reads the records that tell the owners.
    owners_read_from: u64,
    holds: &'a [LedgerReclaimHold],
    runs: &'a Runs,
    named: &'a Named,
}

/// The walk's counts and bits.
struct Judged {
    removed: Bits,
    total: LedgerReclaimAmount,
    remove: LedgerReclaimAmount,
    undecided: LedgerReclaimAmount,
    kinds: Vec<LedgerReclaimKind>,
    kept: Vec<LedgerReclaimKept>,
    unfinished: Vec<LedgerReclaimUnfinishedRuns>,
    unjudged: Vec<LedgerReclaimUnjudged>,
}

/// An event type as the walk knows it: what it is, and its records below Warning and from there on.
struct Kind {
    class: LedgerReclaimClass,
    fact: bool,
    for_owners: bool,
    /// Its link rows tell what a run began and how it ended. A missing one would hide that from the
    /// first pass, and other records of the run would go because of it.
    tells_of_runs: bool,
    total: [LedgerReclaimAmount; 2],
    remove: [LedgerReclaimAmount; 2],
}

impl Kind {
    fn of(name: &str) -> Self {
        let event_type =
            serde_json::from_value::<EventType>(serde_json::Value::String(name.to_owned())).ok();
        let class = LedgerReclaimClass::of(event_type);
        Self {
            class,
            fact: matches!(
                event_type,
                Some(EventType::FactPublished | EventType::FactInvalidated)
            ),
            for_owners: event_type.is_some_and(read_for_owners),
            tells_of_runs: class == LedgerReclaimClass::NeverReclaimed
                || event_type == Some(EventType::TaskStepStarted),
            total: Default::default(),
            remove: Default::default(),
        }
    }
}

impl Judge<'_> {
    /// Whether a record of a class that may go does.
    fn fate(&self, record: &Record<'_>) -> GlobalLedgerResult<Fate> {
        use LedgerReclaimRule as Rule;
        use LedgerReclaimUndecided as Undecided;
        let Some(warning) = record.warning else {
            return Ok(Fate::Undecided(Undecided::SeverityUnknown));
        };
        if !record.has_links {
            return Ok(Fate::Undecided(Undecided::LinkRowMissing));
        }
        let run = match record.run {
            Some(id) => match self.runs.0.get(id) {
                Some(run) => Some(run),
                None => return Ok(Fate::Undecided(Undecided::RunUnknown)),
            },
            None => None,
        };
        // A record written after its run was settled counts from its own time and place.
        let own = Moment {
            sequence: record.sequence,
            at_unix_ms: record.at_unix_ms,
        };
        let counts_from = match run {
            Some(run) => match run.settled {
                Some(settled) => settled.or_later(own),
                None => return Ok(Fate::Stays(Rule::WithinLookBack)),
            },
            None => own,
        };
        let steps = record.class == LedgerReclaimClass::Steps;
        let expiry = if warning || (steps && run.is_some_and(|run| !run.succeeded())) {
            self.expiries.evidence
        } else if steps {
            self.expiries.steps
        } else {
            self.expiries.observations
        };
        if counts_from.at_unix_ms >= expiry.before_unix_ms {
            return Ok(Fate::Stays(Rule::WithinLookBack));
        }
        if counts_from.sequence >= expiry.before_sequence {
            return Ok(Fate::Stays(Rule::TimeOutOfOrder));
        }

        let (named, sequence) = (self.named, record.sequence);
        let of_run = |holds: fn(&Run) -> bool| run.is_some_and(holds);
        let rule = if sequence >= self.start_line {
            Rule::AfterStartLine
        } else if named.by_index.has(sequence) {
            Rule::NamedByIndex
        } else if named.by_projection.has(sequence) {
            Rule::NamedByProjection
        } else if of_run(|run| run.unfinished().is_some()) {
            Rule::UnfinishedRun
        } else if of_run(|run| run.live_frame) || named.by_live_frame.has(sequence) {
            Rule::LiveFrame
        } else if (of_run(|run| run.kept_frame) && (steps || warning))
            || named.by_kept_frame.has(sequence)
        {
            Rule::KeptFrame
        } else if record.of_the_lab {
            Rule::Lab
        } else if named.last_named.has(sequence) {
            Rule::LastNamed
        } else if record.fact && (sequence > named.fact_watermark || named.facts.has(sequence)) {
            Rule::Fact
        } else if named.looked_at.has(sequence) {
            Rule::LookedAtByStart
        } else if record.for_owners && sequence >= self.owners_read_from {
            Rule::ReadBackByStart
        } else if of_run(|run| run.held) || self.holds(record) {
            Rule::Held
        } else if named.first_entries.has(sequence) {
            Rule::FirstEntry
        } else if named.unreadable.has(sequence) {
            return Ok(Fate::Undecided(Undecided::RecordUnreadable));
        } else {
            return Ok(Fate::Goes);
        };
        Ok(Fate::Stays(rule))
    }

    /// Whether a hold covers a record on its own.
    fn holds(&self, record: &Record<'_>) -> bool {
        if self.holds.is_empty() {
            return false;
        }
        let instance = record.instance.and_then(identifier::<InstanceId>);
        let run = record.run.and_then(identifier::<RunId>);
        self.holds.iter().any(|hold| {
            hold.held.covers(
                Some(record.sequence),
                Some(record.at_unix_ms),
                instance.as_ref(),
                run.as_ref(),
            )
        })
    }

    /// The third pass: every record once, in the ledger's order, and none missing.
    fn walk(&self, ledger: &Ledger<'_>) -> GlobalLedgerResult<Judged> {
        let lab = views::key(EventSource::Lab)?;
        let known = severities()?;
        let mut kinds = HashMap::<String, Kind>::new();
        let mut kept = BTreeMap::<_, LedgerReclaimAmount>::new();
        let mut unfinished = BTreeMap::<_, Unfinished<'_>>::new();
        let mut unjudged = BTreeMap::<_, LedgerReclaimAmount>::new();
        let mut removed = Bits::through(ledger.head)?;
        let mut last = 0_u64;
        let range = [0, ledger.head].map(|sequence| SqlValue::Integer(encode(sequence)));
        ledger.each(WALK, &range, |row| {
            let sequence = ordered(row, 0)?;
            if sequence != last + 1 {
                return Err(discontinuity());
            }
            last = sequence;
            ledger.watch.at(sequence);
            let (Some(name), Some(severity), Some(origin)) =
                (text(row, 1)?, text(row, 2)?, text(row, 3)?)
            else {
                return Err(unreadable());
            };
            let kind = match kinds.get_mut(name) {
                Some(kind) => kind,
                None => kinds
                    .entry(name.to_owned())
                    .or_insert_with(|| Kind::of(name)),
            };
            let record = Record {
                sequence,
                class: kind.class,
                fact: kind.fact,
                for_owners: kind.for_owners,
                warning: known
                    .iter()
                    .find_map(|(known, warning)| (known == severity).then_some(*warning)),
                of_the_lab: origin == lab,
                at_unix_ms: ordered(row, 4)?,
                has_links: !matches!(row.get_ref(6).map_err(sql_failed)?, ValueRef::Null),
                instance: text(row, 7)?,
                run: text(row, 8)?,
            };
            if kind.tells_of_runs && !record.has_links {
                return Err(failure(
                    LedgerCode::LedgerIndexMismatch.code(),
                    LedgerLocation::VerifySqliteRelations.location(),
                )
                .with_detail(format!("record {sequence} has no link row")));
            }
            let amount = LedgerReclaimAmount {
                records: 1,
                bytes: count(row, 5)?,
            };
            // A severity this build does not know counts with the warnings.
            let side = usize::from(record.warning.unwrap_or(true));
            kind.total[side].add(amount);
            let fate = match kind.class {
                class if class.may_go() => self.fate(&record)?,
                LedgerReclaimClass::Unknown => Fate::Undecided(LedgerReclaimUndecided::TypeUnknown),
                _ => return Ok(()),
            };
            let stays = match fate {
                Fate::Goes => {
                    kind.remove[side].add(amount);
                    removed.set(sequence);
                    return Ok(());
                }
                Fate::Stays(rule) => {
                    if rule == LedgerReclaimRule::UnfinishedRun
                        && let Some((id, run)) =
                            record.run.and_then(|id| self.runs.0.get_key_value(id))
                        && let Some(cause) = run.unfinished()
                    {
                        let of_cause = unfinished.entry(cause).or_default();
                        of_cause.runs.insert(id.as_str());
                        of_cause.kept.add(amount);
                    }
                    kept.entry((kind.class, rule)).or_default()
                }
                Fate::Undecided(cause) => unjudged.entry((kind.class, cause)).or_default(),
            };
            stays.add(amount);
            Ok(())
        })?;
        if last != ledger.head {
            return Err(discontinuity());
        }
        Ok(Judged::of(removed, kinds, kept, unfinished, unjudged))
    }
}

impl Judged {
    fn of(
        removed: Bits,
        kinds: HashMap<String, Kind>,
        kept: BTreeMap<(LedgerReclaimClass, LedgerReclaimRule), LedgerReclaimAmount>,
        unfinished: BTreeMap<LedgerReclaimUnfinished, Unfinished<'_>>,
        unjudged: BTreeMap<(LedgerReclaimClass, LedgerReclaimUndecided), LedgerReclaimAmount>,
    ) -> Self {
        let mut judged = Self {
            removed,
            total: LedgerReclaimAmount::default(),
            remove: LedgerReclaimAmount::default(),
            undecided: LedgerReclaimAmount::default(),
            kinds: Vec::new(),
            kept: kept
                .into_iter()
                .map(|((class, rule), kept)| LedgerReclaimKept { class, rule, kept })
                .collect(),
            unfinished: unfinished
                .into_iter()
                .map(|(cause, of_cause)| LedgerReclaimUnfinishedRuns {
                    cause,
                    runs: of_cause.runs.len() as u64,
                    kept: of_cause.kept,
                })
                .collect(),
            unjudged: unjudged
                .into_iter()
                .map(|((class, cause), kept)| LedgerReclaimUnjudged { class, cause, kept })
                .collect(),
        };
        for unjudged in &judged.unjudged {
            judged.undecided.add(unjudged.kept);
        }
        // By name, so that two plans of the same ledger have them in one order.
        for (event_type, kind) in kinds.into_iter().collect::<BTreeMap<_, _>>() {
            for (side, warning) in [false, true].into_iter().enumerate() {
                let (total, remove) = (kind.total[side], kind.remove[side]);
                if total.records == 0 {
                    continue;
                }
                judged.total.add(total);
                judged.remove.add(remove);
                judged.kinds.push(LedgerReclaimKind {
                    event_type: event_type.clone(),
                    class: kind.class,
                    warning,
                    total,
                    remove,
                });
            }
        }
        judged
    }
}

/// The stored texts of the severities, each with whether it is Warning or above.
pub(super) fn severities() -> GlobalLedgerResult<Vec<(String, bool)>> {
    let high = views::severities(Some(EventSeverity::Warning), None)?;
    views::severities(None, None)?
        .into_iter()
        .map(|severity| {
            let warning = high.contains(&severity);
            match severity {
                SqlValue::Text(severity) => Ok((severity, warning)),
                _ => Err(unreadable()),
            }
        })
        .collect()
}

fn discontinuity() -> GlobalLedgerError {
    failure(
        LedgerCode::SequenceDiscontinuity.code(),
        LedgerLocation::RecoverSequence.location(),
    )
}
