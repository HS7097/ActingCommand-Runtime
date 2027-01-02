// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/ledger-maintenance.md`, "A database without the reclaimed records"): a
//! database written anew held against the one it was made from. Both are only read, each in one read
//! transaction. What it finds is a list of checks, each passed or with the first thing that differs;
//! only a database that passes all of them is one to use.
//!
//! It trusts nothing the writing told: the records that are missing are the ones the new database
//! itself says were reclaimed, and the rest is read side by side with the old one, value for value.
//!
//! A check that is not passed says what differs so far that the next look is at the one record, run or
//! file it is about: the two databases are large, and a second comparison takes as long as the first.

use super::super::frame_query::{
    DiagnosticAnswer, FrameQuery, FrameQueryOutcome, FrameQuerySettings, KeptFrameAnswer,
    LiveFrameAnswer,
};
use super::super::{
    RECLAIMED_FORMAT_VERSION, RUN_STARTS, SCOPE_EXTENTS, SqlRow, SqlValue, authenticated_head,
    decode, encode, read_lab_relations, read_rows_bound, reclaimed, rows_end_at,
    scope_extent_values, sql_error, stored_format, stored_record_hash,
    usage_tally::{self, LedgerUsageSegment, last_of, segment_of},
    views,
};
use super::build::{
    ARTIFACTS_OF_STRETCH, FRAME_REFS, LedgerReclaimBuilt, OF_STRETCH, RECORD_TABLES, SchemaObject,
    Tally, quoted, schema_of, state_values, stoppable, unstoppable, walk,
};
use super::judge::{Bits, WALK, ordered, severities, start_line_of, text};
use super::{
    COMPARE, LedgerReclaimAmount, LedgerReclaimFiles, LedgerReclaimPass, LedgerReclaimPlan,
    LedgerReclaimStarts, LedgerReclaimWatch,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::history::LabRelations;
use crate::global::{
    DEFAULT_REPORT_CHECK_VM_STEPS, FrameRetentionSwitches, GlobalLedgerError, GlobalLedgerResult,
};
use actingcommand_contract::EventType;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, Row, Statement, TransactionBehavior, params_from_iter};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The stored files the frame cleaner's questions are asked of at a time.
const FILES_AT_A_TIME: usize = 256;
/// An age no file reaches.
const NEVER_MS: u64 = 1 << 60;

const COUNT_ROWS: &str =
    "SELECT COUNT(*) FROM ledger_events NOT INDEXED WHERE sequence>=?1 AND sequence<=?2";
/// The index rows whose record is not there, or is another one.
const UNNAMED: &str = "SELECT i.role,i.sequence FROM ledger_index i LEFT JOIN ledger_events e ON e.sequence=i.sequence WHERE e.record_sha256 IS NOT i.value_sha256 LIMIT 1";
const COUNT_ROWS_STORED: &str = "SELECT segment,event_type,warning,records,bytes FROM ledger_reclaimed_counts ORDER BY segment,event_type,warning";
const RUN_ROWS_STORED: &str =
    "SELECT run_id,class,state,records FROM ledger_reclaimed_runs ORDER BY run_id,class";
const STATE_STORED: &str = "SELECT generation,rule_version,steps_before_unix_ms,observations_before_unix_ms,evidence_before_unix_ms,facts_before_sequence,plan_sha256,source_head_sequence,source_head_sha256 FROM ledger_reclaim_state";
/// Of each key on each instance the latest admission and the latest end of each kind.
const LATEST_OF_PAIRS: &str = "SELECT sequence,run_id,kind FROM ledger_run_facts WHERE sequence IN (SELECT MAX(sequence) FROM ledger_run_facts WHERE kind<>'dispatch' GROUP BY key,instance_id,kind) ORDER BY sequence";
/// A run's last frame.
const LAST_CAPTURE: &str = "SELECT MAX(l.sequence) FROM ledger_links l INDEXED BY ledger_links_run CROSS JOIN ledger_events e ON e.sequence=l.sequence WHERE l.run_id=?1 AND +e.event_type=?2";
const TIME_OF: &str = "SELECT timestamp_unix_ms FROM ledger_events WHERE sequence=?1";
const TYPE_OF: &str = "SELECT event_type FROM ledger_events WHERE sequence=?1";

/// One thing a new database has to pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedgerReclaimCheck {
    /// It is a ledger of format 3 that gives its free pages back and keeps a log, and has every table,
    /// index and view of the old one in the same words, with the four tables and nothing else.
    SchemaSame,
    /// The head, its hash and the keyed row they are in are the same, and the rows end there.
    HeadSame,
    /// Every sequence has its row or is recorded as reclaimed, never both and never neither, and only
    /// what the plan lets go is recorded; just after it was written, exactly what was left out.
    RecordsAccounted,
    /// Every record that stays has the same row, link row and artifact rows, and no other rows are
    /// there.
    RecordsSame,
    /// Every other table has the same rows: the State's among them, the index table and the run index;
    /// the frame index those of the records that stay.
    TablesSame,
    /// What was reclaimed is told as the old ledger has it: of each segment and type how much, of each
    /// run how many records, by which plan and up to where.
    ReclaimedTold,
    /// The usage tally has of every segment and type, below warning and from there on, what the records
    /// of the old ledger come to, each read for it: so it is what is there and what was reclaimed
    /// together. Of a segment the old ledger had counted whole it has the same rows too.
    UsageAccounted,
    /// Every record the index table or the State projection names is there, and is the one it names.
    NamedPresent,
    /// The frame cleaner gets the same answers about every stored file.
    FramesSame,
    /// The next start would read back to the same record, and read the same runs, scopes and Lab
    /// relations.
    StartsSame,
    /// Of each package and application the latest admission and the latest end of each kind are there,
    /// and the last frame of the latest failed run.
    LatestPresent,
    /// No record a rehearsed start read was reclaimed. Only where its log was given.
    StartReadsPresent,
    /// SQLite finds the whole file sound.
    StructureSound,
    /// The new file is, byte for byte, the one that passed before. Only where it is compared again.
    FileSame,
    /// The files of the old database are as they were before the first read.
    SourceUnchanged,
}

impl LedgerReclaimCheck {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SchemaSame => "schema_same",
            Self::HeadSame => "head_same",
            Self::RecordsAccounted => "records_accounted",
            Self::RecordsSame => "records_same",
            Self::TablesSame => "tables_same",
            Self::ReclaimedTold => "reclaimed_told",
            Self::UsageAccounted => "usage_accounted",
            Self::NamedPresent => "named_present",
            Self::FramesSame => "frames_same",
            Self::StartsSame => "starts_same",
            Self::LatestPresent => "latest_present",
            Self::StartReadsPresent => "start_reads_present",
            Self::StructureSound => "structure_sound",
            Self::FileSame => "file_same",
            Self::SourceUnchanged => "source_unchanged",
        }
    }

    /// What every new database passed that may be used (Workflow #285 R5): a log of a start's reads is
    /// not always given, and the file itself is only held against one that passed before.
    pub const OF_A_DATABASE_TO_USE: [Self; 13] = [
        Self::SchemaSame,
        Self::HeadSame,
        Self::RecordsAccounted,
        Self::RecordsSame,
        Self::TablesSame,
        Self::ReclaimedTold,
        Self::UsageAccounted,
        Self::NamedPresent,
        Self::FramesSame,
        Self::StartsSame,
        Self::LatestPresent,
        Self::StructureSound,
        Self::SourceUnchanged,
    ];

    /// `ledger_reclaim_build_mismatch` of `failed` checks of which this is the first, `told` being what
    /// each of them found.
    pub(super) fn mismatch(
        self,
        operation: LedgerLocation,
        failed: usize,
        told: String,
    ) -> GlobalLedgerError {
        GlobalLedgerError::request(
            LedgerCode::LedgerReclaimBuildMismatch.code(),
            operation.location(),
        )
        .with_detail(told)
        .with_outcome(
            Outcome::new(LedgerCode::LedgerReclaimBuildMismatch)
                .operation(operation)
                .name(self.as_str())
                .count(failed),
        )
    }
}

/// How a check came out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimCheckResult {
    pub check: LedgerReclaimCheck,
    pub passed: bool,
    /// The first thing that differs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
}

/// What the Runtime's own state says of one of the two databases.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReclaimSide {
    pub starts: LedgerReclaimStarts,
    /// The sequences the State projection names.
    pub projection_sequences: BTreeSet<u64>,
}

/// What two databases are compared with.
#[derive(Debug, Clone, Copy)]
pub struct LedgerReclaimCompareInputs<'a> {
    pub plan: &'a LedgerReclaimPlan,
    pub plan_sha256: &'a str,
    pub files: &'a LedgerReclaimFiles,
    pub source: &'a LedgerReclaimSide,
    pub built: &'a LedgerReclaimSide,
    /// What was just written, when it was.
    pub written: Option<&'a LedgerReclaimBuilt>,
    /// The log of what a rehearsed start read, one bit for each sequence as a plan's.
    pub start_reads: Option<&'a [u8]>,
}

/// The checks in the order they were made, and what the new database has and has not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReclaimComparison {
    pub checks: Vec<LedgerReclaimCheckResult>,
    pub head_sequence: u64,
    pub head_sha256: Option<String>,
    pub left: LedgerReclaimAmount,
    pub removed: LedgerReclaimAmount,
}

impl LedgerReclaimComparison {
    /// Adds a check whoever asked made itself: passed when nothing was found.
    pub fn add(&mut self, check: LedgerReclaimCheck, found: Option<String>) {
        self.checks.push(LedgerReclaimCheckResult {
            check,
            passed: found.is_none(),
            found,
        });
    }

    pub fn passed(&self) -> bool {
        self.checks.iter().all(|check| check.passed)
    }

    /// `ledger_reclaim_build_mismatch` of the checks it did not pass; `None` when it passed them all.
    pub fn refusal(&self) -> Option<GlobalLedgerError> {
        let failed = self
            .checks
            .iter()
            .filter(|check| !check.passed)
            .collect::<Vec<_>>();
        let first = failed.first()?;
        let told = failed
            .iter()
            .map(|failed| {
                let found = failed.found.as_deref().unwrap_or_default();
                format!("{}: {found}", failed.check.as_str())
            })
            .collect::<Vec<_>>();
        Some(first.check.mismatch(COMPARE, failed.len(), told.join("; ")))
    }
}

fn sql_failed(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, COMPARE.location())
}

/// Compares `built` with `source`, each on its shared connection, which is held to the end. `None`: it
/// was told to stop.
pub(in crate::global) fn compare(
    source: &Arc<RuntimeDatabase>,
    built: &Arc<RuntimeDatabase>,
    inputs: LedgerReclaimCompareInputs<'_>,
    watch: &Arc<LedgerReclaimWatch>,
) -> GlobalLedgerResult<Option<LedgerReclaimComparison>> {
    if watch.asks_to_stop() {
        return Ok(None);
    }
    let mut old = source.connection(COMPARE.location())?;
    let mut new = built.connection(COMPARE.location())?;
    for connection in [&*old, &*new] {
        stoppable(connection, watch).map_err(sql_failed)?;
    }
    let compared = watch.attend(|| {
        let old = old
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(sql_failed)?;
        let new = new
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(sql_failed)?;
        Comparer {
            databases: (source, built),
            old: &old,
            new: &new,
            inputs,
            watch,
        }
        .run()
    });
    for connection in [&*old, &*new] {
        unstoppable(connection).map_err(sql_failed)?;
    }
    if watch.stopped() {
        // Whatever the interrupted statement said of itself, it was stopped.
        return Ok(None);
    }
    compared.map(Some)
}

/// The first thing a check found, or nothing.
type Found = GlobalLedgerResult<Option<String>>;

/// What a check met: one that could not be made to its end is not passed, and says why.
fn met(found: Found) -> Option<String> {
    found.unwrap_or_else(|error| {
        let detail = error.detail().unwrap_or("no detail");
        Some(format!(
            "{} during {}: {detail}",
            error.code(),
            error.operation()
        ))
    })
}

struct Comparer<'a> {
    databases: (&'a Arc<RuntimeDatabase>, &'a Arc<RuntimeDatabase>),
    old: &'a Connection,
    new: &'a Connection,
    inputs: LedgerReclaimCompareInputs<'a>,
    watch: &'a Arc<LedgerReclaimWatch>,
}

impl Comparer<'_> {
    fn run(&self) -> GlobalLedgerResult<LedgerReclaimComparison> {
        use LedgerReclaimCheck as Check;
        let (head, head_sha256) = authenticated_head(self.databases.0, self.old)?;
        self.watch.begin(LedgerReclaimPass::Compare, head);
        let mut comparison = LedgerReclaimComparison {
            checks: Vec::new(),
            head_sequence: head,
            head_sha256,
            left: LedgerReclaimAmount::default(),
            removed: LedgerReclaimAmount::default(),
        };
        let schema = schema_of(self.old).map_err(sql_failed)?;
        comparison.add(Check::SchemaSame, self.schema(&schema)?);
        if !comparison.passed() {
            // The other checks read tables by their names and columns.
            return Ok(comparison);
        }
        let ends = self.head(head, &comparison.head_sha256)?;
        comparison.add(Check::HeadSame, ends);
        let removed = match reclaimed::read_bits(self.databases.1, self.new, head) {
            Ok(bits) => Bits(bits),
            Err(error) => {
                let found = error.detail().unwrap_or(error.code()).to_owned();
                comparison.add(Check::RecordsAccounted, Some(found));
                return Ok(comparison);
            }
        };

        let (accounted, same, tally) = self.records(head, &removed)?;
        comparison.add(Check::RecordsAccounted, accounted);
        comparison.add(Check::RecordsSame, same);
        (comparison.left, comparison.removed) = (tally.left, tally.removed);
        let tallied = usage_tally::has_tables(self.old)?;
        let tables = met(self.tables(&schema, (&removed, tallied)));
        comparison.add(Check::TablesSame, tables);
        let told = met(self.told(head, &comparison.head_sha256, &tally));
        comparison.add(Check::ReclaimedTold, told);
        // Without both of its tables there is no tally, and what there is of it was copied.
        let usage = if tallied {
            met(self.usage(&tally))
        } else {
            None
        };
        comparison.add(Check::UsageAccounted, usage);
        comparison.add(Check::NamedPresent, met(self.named(head, &removed)));
        comparison.add(Check::LatestPresent, met(self.latest(&removed)));
        comparison.add(Check::StartsSame, met(self.starts(head)));
        if let Some(read) = self.inputs.start_reads {
            let gone = met(self.start_reads(read, &removed));
            comparison.add(Check::StartReadsPresent, gone);
        }
        comparison.add(Check::FramesSame, met(self.frames(head)));
        Ok(comparison)
    }

    fn rows(&self, sql: &str, values: &[SqlValue]) -> GlobalLedgerResult<Vec<SqlRow>> {
        read_rows_bound(self.new, sql, values, None, &mut 0, false)
    }

    fn schema(&self, schema: &[SchemaObject]) -> Found {
        let format = match stored_format(self.new, COMPARE.location()) {
            Ok(format) => format,
            Err(error) => return Ok(Some(error.code().to_owned())),
        };
        if format != Some(RECLAIMED_FORMAT_VERSION) {
            return Ok(Some(format!("format={format:?}")));
        }
        match views::installed(self.new) {
            Ok(true) => {}
            Ok(false) => return Ok(Some("views=missing".to_owned())),
            Err(error) => return Ok(Some(error.code().to_owned())),
        }
        if !RuntimeDatabase::gives_pages_back(self.new, COMPARE.location())? {
            return Ok(Some("free_pages=kept".to_owned()));
        }
        if !RuntimeDatabase::keeps_a_log(self.new, COMPARE.location())? {
            return Ok(Some("journal=other".to_owned()));
        }
        let old = schema.iter().cloned().collect::<BTreeSet<_>>();
        let new = schema_of(self.new)
            .map_err(sql_failed)?
            .into_iter()
            .filter(|object| !reclaimed::TABLES.contains(&object.name.as_str()))
            .collect::<BTreeSet<_>>();
        Ok(old
            .symmetric_difference(&new)
            .next()
            .map(|object| format!("object={}", object.name)))
    }

    fn head(&self, head: u64, head_sha256: &Option<String>) -> Found {
        let (new_head, new_sha256) = match authenticated_head(self.databases.1, self.new) {
            Ok(head) => head,
            Err(error) => return Ok(Some(error.code().to_owned())),
        };
        if (new_head, &new_sha256) != (head, head_sha256) {
            return Ok(Some(format!("head_sequence={new_head} expected={head}")));
        }
        let ends = rows_end_at(self.new, head, None)?
            && (head == 0
                || Some(stored_record_hash(self.new, head, None, &mut 0)?) == *head_sha256);
        Ok((!ends).then(|| format!("the rows do not end at {head}")))
    }

    /// The walk over the records of both, a segment at a time: what is not accounted for, what is not
    /// the same, and what goes and stays as the old ledger has it.
    fn records(
        &self,
        head: u64,
        removed: &Bits,
    ) -> GlobalLedgerResult<(Option<String>, Option<String>, Tally)> {
        let known = severities()?;
        let mut tally = Tally::default();
        let (mut accounted, mut same) = (self.approved(removed), None);
        let mut columns = self.old.prepare(WALK).map_err(sql_failed)?;
        let mut stored = self.new.prepare(COUNT_ROWS).map_err(sql_failed)?;
        let mut tables = Vec::new();
        for (table, which) in
            RECORD_TABLES
                .into_iter()
                .zip([OF_STRETCH, OF_STRETCH, ARTIFACTS_OF_STRETCH])
        {
            let sql = format!("SELECT * FROM {table} {which}");
            let old = self.old.prepare(&sql).map_err(sql_failed)?;
            let new = self.new.prepare(&sql).map_err(sql_failed)?;
            tables.push((table, old, new, 0_u64));
        }
        let mut from = 1;
        while from <= head {
            self.watch.go_on()?;
            let through = last_of(segment_of(from)).min(head);
            let stays = walk(&mut columns, (from, through), removed, &known, &mut tally)?;
            let expected: u64 = stays.iter().map(|(first, last)| last - first + 1).sum();
            let rows = count_of(&mut stored, [encode(from), encode(through)])?;
            if rows != expected && accounted.is_none() {
                accounted = Some(format!(
                    "sequences={from}..={through} stored={rows} expected={expected}"
                ));
            }
            for (first, last) in stays {
                if same.is_some() {
                    break;
                }
                let stretch = [first, last].map(|sequence| SqlValue::Integer(encode(sequence)));
                for (table, old, new, seen) in &mut tables {
                    match same_rows(old, new, &stretch, |_| Ok(true))? {
                        Ok(rows) => *seen += rows,
                        Err(after) => {
                            same = Some(format!(
                                "table={table} sequences={first}..={last} row={}",
                                after + 1
                            ));
                            break;
                        }
                    }
                }
                self.watch.at(last);
            }
            from = through + 1;
        }
        if same.is_none() {
            // No row of a record that is not there any more, and none of no record.
            for (table, _, _, seen) in &tables {
                let mut all = self
                    .new
                    .prepare(&format!("SELECT COUNT(*) FROM {table}"))
                    .map_err(sql_failed)?;
                let rows = count_of(&mut all, [])?;
                if rows != *seen {
                    same = Some(format!("table={table} stored={rows} expected={seen}"));
                    break;
                }
            }
        }
        Ok((accounted, same, tally))
    }

    /// Nothing is recorded as reclaimed that the plan does not let go; just after the writing, nothing
    /// but what was left out.
    fn approved(&self, removed: &Bits) -> Option<String> {
        let planned = removed.clone().and(&self.inputs.plan.removed);
        if planned != *removed {
            return Some(format!(
                "reclaimed={} in_plan={}",
                removed.count(),
                planned.count()
            ));
        }
        let written = self.inputs.written?;
        (written.bits != *removed).then(|| {
            format!(
                "reclaimed={} left_out={}",
                removed.count(),
                written.bits.count()
            )
        })
    }

    fn tables(&self, schema: &[SchemaObject], (removed, tallied): (&Bits, bool)) -> Found {
        for table in schema
            .iter()
            .filter(|object| object.has_the_same_rows(tallied))
        {
            self.watch.go_on()?;
            let sql = format!("SELECT * FROM {} NOT INDEXED", quoted(&table.name));
            let mut old = self.old.prepare(&sql).map_err(sql_failed)?;
            let mut new = self.new.prepare(&sql).map_err(sql_failed)?;
            let of_record = if table.name == FRAME_REFS {
                Some(old.column_index("sequence").map_err(sql_failed)?)
            } else {
                None
            };
            let same = same_rows(&mut old, &mut new, &[], |row| match of_record {
                Some(column) => Ok(!removed.has(ordered(row, column)?)),
                None => Ok(true),
            })?;
            if let Err(after) = same {
                return Ok(Some(format!("table={} row={}", table.name, after + 1)));
            }
        }
        Ok(None)
    }

    fn told(&self, head: u64, head_sha256: &Option<String>, tally: &Tally) -> Found {
        let plan = self.inputs.plan;
        let state = state_values(plan, self.inputs.plan_sha256, (head, head_sha256));
        for (table, sql, expected) in [
            (
                "ledger_reclaimed_counts",
                COUNT_ROWS_STORED,
                tally.count_rows(),
            ),
            ("ledger_reclaimed_runs", RUN_ROWS_STORED, tally.run_rows()),
            ("ledger_reclaim_state", STATE_STORED, vec![state]),
        ] {
            if self.rows(sql, &[])? != expected {
                return Ok(Some(format!("table={table}")));
            }
        }
        Ok(None)
    }

    /// `tally` counted every record of the old ledger: those whose row is there, which
    /// [`Self::records`] found the same in both, and those [`Self::told`] found told as reclaimed.
    fn usage(&self, tally: &Tally) -> Found {
        let counted = tally.counted.of_every_record();
        let stored = usage_tally::stored(self.new, 0)?.segments;
        if let Some(found) = usage_difference(&stored, &counted) {
            return Ok(Some(found));
        }
        counted_before(self.old, &counted)
    }

    fn named(&self, head: u64, removed: &Bits) -> Found {
        let unnamed = self.rows(UNNAMED, &[])?;
        match unnamed.first().map(Vec::as_slice) {
            None => {}
            Some([SqlValue::Text(role), SqlValue::Integer(sequence)]) => {
                let sequence = decode(*sequence);
                return Ok(Some(format!("index={role} sequence={sequence}")));
            }
            Some(_) => return Ok(Some("index=unreadable".to_owned())),
        }
        Ok(self
            .inputs
            .built
            .projection_sequences
            .iter()
            .find(|sequence| !(1..=head).contains(*sequence) || removed.has(**sequence))
            .map(|sequence| format!("projection sequence={sequence}")))
    }

    fn latest(&self, removed: &Bits) -> Found {
        let capture = views::key(EventType::CaptureCompleted)?;
        let mut latest = self.old.prepare(LATEST_OF_PAIRS).map_err(sql_failed)?;
        let mut last_capture = self.old.prepare(LAST_CAPTURE).map_err(sql_failed)?;
        let mut rows = latest.query([]).map_err(sql_failed)?;
        while let Some(row) = rows.next().map_err(sql_failed)? {
            let (sequence, kind) = (ordered(row, 0)?, text(row, 2)?.unwrap_or_default());
            if removed.has(sequence) {
                return Ok(Some(format!("kind={kind} sequence={sequence}")));
            }
            if kind != "failed" {
                continue;
            }
            let frame = last_capture
                .query_row([text(row, 1)?, Some(capture.as_str())], |row| {
                    row.get::<_, Option<i64>>(0)
                })
                .map_err(sql_failed)?
                .map(decode);
            if let Some(frame) = frame.filter(|frame| removed.has(*frame)) {
                return Ok(Some(format!("last_frame={frame} of_end={sequence}")));
            }
        }
        Ok(None)
    }

    /// What a start reads back to, and what it reads from there on.
    fn starts(&self, head: u64) -> Found {
        let old = start_line_of(
            self.databases.0,
            self.old,
            head,
            &self.inputs.source.starts,
            self.watch,
        )?;
        let new = start_line_of(
            self.databases.1,
            self.new,
            head,
            &self.inputs.built.starts,
            self.watch,
        )?;
        if old != new {
            return Ok(Some(format!(
                "start_line={} expected={}",
                new.sequence, old.sequence
            )));
        }
        let from = old.sequence;
        let after = [from.saturating_sub(1), head].map(|at| SqlValue::Integer(encode(at)));
        for (what, sql, values) in [
            ("scopes", SCOPE_EXTENTS, scope_extent_values((from, head))?),
            ("runs", RUN_STARTS, after.to_vec()),
        ] {
            let mut old = self.old.prepare(sql).map_err(sql_failed)?;
            let mut new = self.new.prepare(sql).map_err(sql_failed)?;
            if let Err(after) = same_rows(&mut old, &mut new, &values, |_| Ok(true))? {
                return Ok(Some(format!("{what} row={}", after + 1)));
            }
        }
        let none = LabRelations::default();
        let lab = [self.old, self.new].map(|one| read_lab_relations(one, head, &none));
        let [old, new] = lab;
        let (old, new) = (old?, new?);
        // The runs follow from the other two, but it is a run somebody can look at.
        let found = match only_in_one("run", &old.runs, &new.runs)? {
            Some(run) => Some(run),
            None => match only_in_one("request", &old.requests, &new.requests)? {
                Some(request) => Some(request),
                None => only_in_one("correlation", &old.correlations, &new.correlations)?,
            },
        };
        Ok(found.map(|found| format!("lab_relations {found}")))
    }

    /// The records a rehearsed start read that are gone: the first one, and how many there are of each
    /// type, the most first. Which reader the rules miss is told by the types.
    fn start_reads(&self, read: &[u8], removed: &Bits) -> Found {
        let both = removed.clone().and(read);
        let Some(first) = both.first() else {
            return Ok(None);
        };
        let mut type_of = self.old.prepare(TYPE_OF).map_err(sql_failed)?;
        let mut types = BTreeMap::<String, u64>::new();
        for sequence in both.each() {
            let name: String = type_of
                .query_row([encode(sequence)], |row| row.get(0))
                .map_err(sql_failed)?;
            *types.entry(name).or_default() += 1;
        }
        let mut types = types.into_iter().collect::<Vec<_>>();
        types.sort_by_key(|(_, records)| Reverse(*records));
        let types = types
            .iter()
            .map(|(name, records)| format!("{name}:{records}"))
            .collect::<Vec<_>>();
        Ok(Some(format!(
            "sequence={first} records={} types={}",
            both.count(),
            types.join(",")
        )))
    }

    /// What the frame cleaner asks, at the time of the ledger's newest record: of each live frame its
    /// class and action, with its two switches on and off, of each kept frame its action at an age it
    /// never reaches, and of each document its action at any age and at none.
    fn frames(&self, head: u64) -> Found {
        let files = self.inputs.files;
        let live = files.live_frames.iter().copied().collect::<Vec<_>>();
        let kept = files.kept_frames.iter().copied().collect::<Vec<_>>();
        let documents = files.live_documents.iter().copied().collect::<Vec<_>>();
        let total = live.len() + kept.len() + documents.len();
        self.watch.begin(LedgerReclaimPass::Frames, total as u64);
        let time = self.rows(TIME_OF, &[SqlValue::Integer(encode(head))])?;
        let now_unix_ms = match time.first().map(Vec::as_slice) {
            Some([SqlValue::Integer(at)]) => decode(*at),
            _ => 0,
        };
        let open = |database: &Arc<RuntimeDatabase>| {
            let watch = Arc::clone(self.watch);
            FrameQuery::open(
                Arc::clone(database),
                Arc::new(move || watch.asks_to_stop()),
                DEFAULT_REPORT_CHECK_VM_STEPS,
            )
        };
        let (mut old, mut new) = (open(self.databases.0)?, open(self.databases.1)?);
        let waits = match (answered(old.waits()?)?, answered(new.waits()?)?) {
            (Some(old), Some(new)) if old == new => old,
            (Some(old), Some(new)) => {
                let told = [&old, &new]
                    .map(|waits| format!("{}@{}", waits.open_runs().len(), waits.head()));
                let [old, new] = told;
                return Ok(Some(format!("open_runs old={old} new={new}")));
            }
            (old, _) => return Ok(Some(incomplete("open_runs", old.is_none()))),
        };
        let settings = |on: bool| FrameQuerySettings {
            now_unix_ms,
            switches: FrameRetentionSwitches {
                dedup_error: on,
                dedup_lab: on,
            },
            evidence_max_age_ms: NEVER_MS,
        };
        let mut asked = 0;
        for chunk in live.chunks(FILES_AT_A_TIME) {
            for (on, what) in [(true, "live switches=on"), (false, "live switches=off")] {
                let answers = (
                    answered(old.live(chunk, &waits, &settings(on))?)?,
                    answered(new.live(chunk, &waits, &settings(on))?)?,
                );
                if let Some(found) = answers_differ(what, answers, live_words)? {
                    return Ok(Some(found));
                }
            }
            asked += chunk.len() as u64;
            self.watch.at(asked);
        }
        for chunk in kept.chunks(FILES_AT_A_TIME) {
            let answers = (
                answered(old.kept(chunk, &settings(false))?)?,
                answered(new.kept(chunk, &settings(false))?)?,
            );
            if let Some(found) = answers_differ("kept", answers, kept_words)? {
                return Ok(Some(found));
            }
            asked += chunk.len() as u64;
            self.watch.at(asked);
        }
        for chunk in documents.chunks(FILES_AT_A_TIME) {
            for (max_age_ms, what) in [(0, "document age=any"), (NEVER_MS, "document age=none")] {
                let answers = (
                    answered(old.diagnostics(chunk, now_unix_ms, max_age_ms)?)?,
                    answered(new.diagnostics(chunk, now_unix_ms, max_age_ms)?)?,
                );
                if let Some(found) = answers_differ(what, answers, document_words)? {
                    return Ok(Some(found));
                }
            }
            asked += chunk.len() as u64;
            self.watch.at(asked);
        }
        Ok(None)
    }
}

/// The frame index of one of the two does not cover every record, so it answers nothing.
fn incomplete(what: &str, of_the_old: bool) -> String {
    let database = if of_the_old { "old" } else { "new" };
    format!("{what} frame_index=incomplete database={database}")
}

/// A file's id and, in words, what was answered about it.
type FileAnswer = (String, String);

/// What two answers about the same files differ in: the first file that is not answered the same about,
/// and both answers; none of a file is an answer too.
fn answers_differ<T: PartialEq>(
    what: &str,
    (old, new): (Option<Vec<T>>, Option<Vec<T>>),
    words: impl Fn(&T) -> GlobalLedgerResult<FileAnswer>,
) -> Found {
    let (old, new) = match (old, new) {
        (Some(old), Some(new)) if old == new => return Ok(None),
        (Some(old), Some(new)) => (old, new),
        (old, _) => return Ok(Some(incomplete(what, old.is_none()))),
    };
    let by_file = |answers: &[T]| {
        answers
            .iter()
            .map(&words)
            .collect::<GlobalLedgerResult<BTreeMap<String, String>>>()
    };
    let (old, new) = (by_file(&old)?, by_file(&new)?);
    let differs = old
        .keys()
        .chain(new.keys())
        .filter(|file| old.get(*file) != new.get(*file))
        .min();
    Ok(Some(match differs {
        Some(file) => {
            let [old, new] =
                [&old, &new].map(|side| side.get(file).map_or("none", |words| words.as_str()));
            format!("{what} file={file} old=[{old}] new=[{new}]")
        }
        // The same of each file, and not the same answer: more than one of a file, or another order.
        None => format!("{what} answers old={} new={}", old.len(), new.len()),
    }))
}

/// The id of a link, where there is one.
fn link(id: Option<impl Serialize>) -> GlobalLedgerResult<String> {
    match id {
        Some(id) => views::key(id),
        None => Ok("none".to_owned()),
    }
}

fn live_words(answer: &LiveFrameAnswer) -> GlobalLedgerResult<FileAnswer> {
    let words = format!(
        "class={:?} action={} at={} frame={} instance={} run={} lease={}",
        answer.class,
        answer.action.as_str(),
        answer.created_at_unix_ms,
        link(answer.frame_id.as_ref())?,
        link(answer.instance_id.as_ref())?,
        link(answer.run_id.as_ref())?,
        link(answer.lease_id.as_ref())?
    );
    Ok((views::key(answer.artifact_id)?, words))
}

fn kept_words(answer: &KeptFrameAnswer) -> GlobalLedgerResult<FileAnswer> {
    let words = format!(
        "action={} at={} run={}",
        answer.action.as_str(),
        answer.created_at_unix_ms,
        link(answer.run_id.as_ref())?
    );
    Ok((views::key(answer.artifact_id)?, words))
}

fn document_words(answer: &DiagnosticAnswer) -> GlobalLedgerResult<FileAnswer> {
    let words = format!(
        "action={} at={} run={}",
        answer.action.as_str(),
        answer.created_at_unix_ms,
        link(Some(&answer.run_id))?
    );
    Ok((views::key(answer.artifact_id)?, words))
}

/// The first of `old` and `new` that only one of them has, which one, and how many such there are.
fn only_in_one<T: Ord + Serialize>(
    what: &str,
    old: &BTreeSet<T>,
    new: &BTreeSet<T>,
) -> GlobalLedgerResult<Option<String>> {
    let Some(first) = old.symmetric_difference(new).next() else {
        return Ok(None);
    };
    let only_in = if old.contains(first) { "old" } else { "new" };
    Ok(Some(format!(
        "{what}={} only_in={only_in} differing={}",
        views::key(first)?,
        old.symmetric_difference(new).count()
    )))
}

/// Where the old ledger had counted a segment whole otherwise than `counted`, a walk over its records, has
/// it. What the writer counted as it wrote the records is the one count that is not a walk's.
pub(super) fn counted_before(old: &Connection, counted: &[LedgerUsageSegment]) -> Found {
    let whole = usage_tally::stored(old, 0)?
        .segments
        .into_iter()
        .filter(|segment| segment.complete)
        .collect::<Vec<_>>();
    let of_those = counted
        .iter()
        .filter(|segment| whole.iter().any(|one| one.segment == segment.segment))
        .cloned()
        .collect::<Vec<_>>();
    Ok(usage_difference(&of_those, &whole).map(|found| format!("counted_before {found}")))
}

/// The first segment two lists of them do not have the same of, with what each counted of it.
fn usage_difference(
    stored: &[LedgerUsageSegment],
    expected: &[LedgerUsageSegment],
) -> Option<String> {
    let both = stored.len().min(expected.len());
    let at = (0..both)
        .find(|at| stored[*at] != expected[*at])
        .or_else(|| (stored.len() != expected.len()).then_some(both))?;
    let (stored, expected) = (stored.get(at), expected.get(at));
    let told = |one: Option<&LedgerUsageSegment>| {
        one.map_or_else(
            || "none".to_owned(),
            |one| {
                format!(
                    "segment={} records={} through={} from_ms={} to_ms={}",
                    one.segment,
                    one.records,
                    one.through_sequence,
                    one.first_timestamp_unix_ms,
                    one.last_timestamp_unix_ms
                )
            },
        )
    };
    // Of two that count as many, the first type they do not count the same of.
    let counts = |one: Option<&LedgerUsageSegment>, name: &str, warning: bool| {
        one.and_then(|one| {
            one.counts
                .iter()
                .find(|count| count.event_type == name && count.warning == warning)
        })
        .map_or_else(
            || "none".to_owned(),
            |count| format!("{}/{}", count.records, count.bytes),
        )
    };
    let of_type = stored
        .into_iter()
        .chain(expected)
        .flat_map(|one| &one.counts)
        .map(|count| (count.event_type.as_str(), count.warning))
        .find(|(name, warning)| counts(stored, name, *warning) != counts(expected, name, *warning))
        .map(|(name, warning)| {
            format!(
                " type={name} warning={warning} records/bytes={} expected={}",
                counts(stored, name, warning),
                counts(expected, name, warning)
            )
        });
    Some(format!(
        "{} expected={}{}",
        told(stored),
        told(expected),
        of_type.unwrap_or_default()
    ))
}

/// The value of an answer; `None` where the frame index does not cover every record.
fn answered<T>(outcome: FrameQueryOutcome<T>) -> GlobalLedgerResult<Option<T>> {
    match outcome {
        FrameQueryOutcome::Answered { value, .. } => Ok(Some(value)),
        FrameQueryOutcome::Incomplete => Ok(None),
        // Only the watch stops it, and then this is not looked at.
        FrameQueryOutcome::Stopped => Err(GlobalLedgerError::request(
            LedgerCode::LedgerReadBudgetExceeded.code(),
            COMPARE.location(),
        )),
    }
}

fn count_of<const N: usize>(
    statement: &mut Statement<'_>,
    values: [i64; N],
) -> GlobalLedgerResult<u64> {
    statement
        .query_row(params_from_iter(values), |row| row.get::<_, i64>(0))
        .map(|count| u64::try_from(count).unwrap_or(0))
        .map_err(sql_failed)
}

/// Reads both statements side by side, of the old one only the rows that stay: how many rows they both
/// have, or how many were the same before the first that is not.
fn same_rows(
    old: &mut Statement<'_>,
    new: &mut Statement<'_>,
    values: &[SqlValue],
    mut stays: impl FnMut(&Row<'_>) -> GlobalLedgerResult<bool>,
) -> GlobalLedgerResult<Result<u64, u64>> {
    let columns = old.column_count();
    if new.column_count() != columns {
        return Ok(Err(0));
    }
    let mut old = old
        .query(params_from_iter(values.iter()))
        .map_err(sql_failed)?;
    let mut new = new
        .query(params_from_iter(values.iter()))
        .map_err(sql_failed)?;
    let mut same = 0;
    loop {
        let left = loop {
            match old.next().map_err(sql_failed)? {
                Some(row) if !stays(row)? => {}
                row => break row,
            }
        };
        match (left, new.next().map_err(sql_failed)?) {
            (None, None) => return Ok(Ok(same)),
            (Some(left), Some(right)) => {
                for column in 0..columns {
                    let (left, right) = (left.get_ref(column), right.get_ref(column));
                    if left.map_err(sql_failed)? != right.map_err(sql_failed)? {
                        return Ok(Err(same));
                    }
                }
                same += 1;
            }
            _ => return Ok(Err(same)),
        }
    }
}
