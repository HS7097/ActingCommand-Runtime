// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R5 (`contracts/ledger-maintenance.md`, "Writing reclaimed records back"): records that
//! were reclaimed and are wanted after all, written back from the database the ledger was made from,
//! which is only read.
//!
//! - **That database is the one.** It ends where this ledger says it was made from, with the same last
//!   record, and has every record. Otherwise nothing is written.
//! - **Each record is checked as it was when it was left out**: its bytes against its hash, its tag and
//!   the hash of the record before it; and where it is written back it joins the record before it and the
//!   one after it, where those are there.
//! - **So is what goes with it.** The old database may have lain on a disk for months, and its columns,
//!   its links, its artifacts and its frame index rows are in none of those hashes. Before a segment is
//!   committed it is read as every reader of the ledger reads it, each row of it held against what the
//!   record's own bytes say; what differs takes the whole segment back.
//! - **One transaction for each segment** (65,536 sequences): the records with their link, artifact and
//!   frame index rows, their bits, their counts, those of their runs, and the generation. So a stop, a
//!   failure or a crash leaves whole segments written back and the others as they were, and the same
//!   request goes on with those.
//! - **From which place on the facts can be told** (`facts_before_sequence`) stays where it is, unless no
//!   record through it is missing any more: a fact that was written back tells nothing of another one that
//!   still is, nor of a record it was dropped for.
//! - **A row of `ledger_reclaimed` that cannot be trusted** is written anew by the plan: of the records it
//!   let go, those that are not there, which have to be as many as the counts beside it say.

use super::super::reclaimed::{self, Reclaimed, SEGMENT_BYTES, Stored};
use super::super::{
    ARTIFACT_COLUMNS, EVENT_COLUMNS, FORMAL_FORMAT_VERSION, LINK_COLUMNS, RECLAIMED_FORMAT_VERSION,
    RowReader, SqlValue, append_detail, authenticated_head, decode, encode, failure,
    find_record_hash, frame_refs, read_rows_bound, sequence_discontinuity, sql_error,
    stored_format,
    usage_tally::{first_of, last_of, segment_of},
    views,
};
use super::build::{
    ARTIFACTS_OF_STRETCH, FRAME_REFS, OF_STRETCH, RECORD_TABLES, Tally, Transfer, authenticated,
    stoppable, unstoppable, walk,
};
use super::judge::{Bits, WALK, ordered, severities};
use super::{
    LedgerReclaimAmount, LedgerReclaimPass, LedgerReclaimPlan, LedgerReclaimWatch, RESTORE,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::{LedgerEventMetadata, LedgerEventRead};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{EventType, RunId};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, TransactionBehavior, params_from_iter};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Arc;

const STATE: &str = "SELECT generation,rule_version,plan_sha256,facts_before_sequence,source_head_sequence,source_head_sha256 FROM ledger_reclaim_state WHERE singleton=1";
const NEXT_GENERATION: &str =
    "UPDATE ledger_reclaim_state SET generation=generation+1 WHERE singleton=1";
const FACTS_ARE_WHOLE: &str =
    "UPDATE ledger_reclaim_state SET facts_before_sequence=NULL WHERE singleton=1";
const SEQUENCES_THERE: &str = "SELECT sequence FROM ledger_events NOT INDEXED WHERE sequence>=?1 AND sequence<=?2 ORDER BY sequence";
const COUNTED_AS_GONE: &str =
    "SELECT COALESCE(SUM(records),0) FROM ledger_reclaimed_counts WHERE segment=?1";
const TAKE_COUNT: &str = "UPDATE ledger_reclaimed_counts SET records=records-?4,bytes=bytes-?5 WHERE segment=?1 AND event_type=?2 AND warning=?3 AND records>=?4 AND bytes>=?5";
const DROP_COUNTS: &str = "DELETE FROM ledger_reclaimed_counts WHERE segment=?1 AND records=0";
const TAKE_RUN: &str = "UPDATE ledger_reclaimed_runs SET records=records-?3,at_unix_ms=?4 WHERE run_id=?1 AND class=?2 AND records>=?3";
const DROP_RUN: &str =
    "DELETE FROM ledger_reclaimed_runs WHERE run_id=?1 AND class=?2 AND records=0";
/// The first of a stretch of records that is not chained to the one before it, where that one is there.
const BROKEN_CHAIN: &str = "SELECT b.sequence FROM ledger_events a NOT INDEXED CROSS JOIN ledger_events b NOT INDEXED ON b.sequence=a.sequence+1 WHERE a.sequence>=?1 AND a.sequence<=?2 AND b.previous_record_sha256 IS NOT a.record_sha256 LIMIT 1";
const OF_RUN: &str =
    "SELECT sequence FROM ledger_links INDEXED BY ledger_links_run WHERE run_id=?1";
const OF_TYPE: &str = "SELECT sequence FROM ledger_events INDEXED BY ledger_view_index_type_v1 WHERE event_type=?1 AND sequence>=?2 AND sequence<=?3";
/// The frame index rows of a stretch of records.
const FRAME_REFS_OF_STRETCH: &str = "WHERE sequence>=?1 AND sequence<=?2";

/// The reclaimed records of one event type in a stretch of the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerReclaimStretch {
    pub event_type: EventType,
    pub from_sequence: u64,
    pub to_sequence: u64,
}

/// What is to be written back: what any of the three names and was reclaimed.
#[derive(Debug, Clone, Copy)]
pub struct LedgerReclaimRestoreInputs<'a> {
    pub sequences: &'a [u64],
    pub runs: &'a [RunId],
    pub kinds: &'a [LedgerReclaimStretch],
    /// The plan the records were reclaimed by, with the digest that names it: every row of
    /// `ledger_reclaimed` that cannot be trusted is first written anew by it.
    pub plan: Option<(&'a str, &'a LedgerReclaimPlan)>,
    /// When the rows that say what is still gone were written, as they say it.
    pub at_unix_ms: u64,
}

/// What was written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReclaimRestored {
    /// The records written back.
    pub restored: LedgerReclaimAmount,
    /// How many of the records that were asked for were there.
    pub there_already: u64,
    /// How many rows of `ledger_reclaimed` were written anew by the plan.
    pub rewritten_segments: u64,
    /// The ledger's generation now.
    pub generation: u64,
    /// The last place whose facts may have been reclaimed; none when every record through it is there.
    pub facts_before_sequence: Option<u64>,
    /// It was told to stop before it was through: what is written is whole, and the rest is as it was.
    pub stopped: bool,
}

fn sql_failed(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, RESTORE.location())
}

/// `ledger_reclaim_source_mismatch` of the check `name`.
fn another(name: &'static str) -> GlobalLedgerError {
    GlobalLedgerError::request(
        LedgerCode::LedgerReclaimSourceMismatch.code(),
        RESTORE.location(),
    )
    .with_outcome(
        Outcome::new(LedgerCode::LedgerReclaimSourceMismatch)
            .operation(RESTORE)
            .name(name),
    )
}

/// `ledger_index_mismatch`: a table that says what was reclaimed does not fit the records.
fn untold(what: String) -> GlobalLedgerError {
    failure(LedgerCode::LedgerIndexMismatch.code(), RESTORE.location()).with_detail(what)
}

/// `ledger_record_missing`: what was asked for is no record of the ledger.
fn no_record(what: String) -> GlobalLedgerError {
    GlobalLedgerError::request(LedgerCode::LedgerRecordMissing.code(), RESTORE.location())
        .with_detail(what)
}

/// The one row of `ledger_reclaim_state`.
struct State {
    generation: u64,
    rule_version: u64,
    plan_sha256: Option<String>,
    facts_before_sequence: Option<u64>,
    source_head_sequence: u64,
    source_head_sha256: Option<String>,
}

impl State {
    fn read(connection: &Connection) -> GlobalLedgerResult<Self> {
        let unreadable = || untold("table=ledger_reclaim_state".to_owned());
        let row = read_rows_bound(connection, STATE, &[], None, &mut 0, false)?
            .pop()
            .ok_or_else(unreadable)?;
        let [
            SqlValue::Integer(generation),
            SqlValue::Integer(rule_version),
            plan_sha256,
            facts_before_sequence,
            SqlValue::Integer(source_head_sequence),
            source_head_sha256,
        ] = <[SqlValue; 6]>::try_from(row).map_err(|_| unreadable())?
        else {
            return Err(unreadable());
        };
        let text = |value: SqlValue| match value {
            SqlValue::Null => Ok(None),
            SqlValue::Text(text) => Ok(Some(text)),
            _ => Err(unreadable()),
        };
        let facts_before_sequence = match facts_before_sequence {
            SqlValue::Null => None,
            SqlValue::Integer(sequence) => Some(decode(sequence)),
            _ => return Err(unreadable()),
        };
        Ok(Self {
            generation: u64::try_from(generation).map_err(|_| unreadable())?,
            rule_version: u64::try_from(rule_version).map_err(|_| unreadable())?,
            plan_sha256: text(plan_sha256)?,
            facts_before_sequence,
            source_head_sequence: decode(source_head_sequence),
            source_head_sha256: text(source_head_sha256)?,
        })
    }
}

/// Writes back into `database`, on its shared connection, what `inputs` name of `old`, which is only read.
/// Told to stop, it says what it had written until then.
pub(in crate::global) fn restore(
    database: &RuntimeDatabase,
    old: &RuntimeDatabase,
    inputs: &LedgerReclaimRestoreInputs<'_>,
    watch: &Arc<LedgerReclaimWatch>,
) -> GlobalLedgerResult<LedgerReclaimRestored> {
    let mut target = database.connection(RESTORE.location())?;
    let source = old.connection(RESTORE.location())?;
    stoppable(&target, watch).map_err(sql_failed)?;
    stoppable(&source, watch).map_err(sql_failed)?;
    let mut restored = LedgerReclaimRestored::default();
    let work = Restorer {
        databases: (database, old),
        source: &source,
        inputs,
        watch,
    };
    let done = watch.attend(|| work.run(&mut target, &mut restored));
    unstoppable(&target).map_err(sql_failed)?;
    unstoppable(&source).map_err(sql_failed)?;
    if watch.stopped() {
        // Whatever the interrupted statement said of itself, it was stopped, and its transaction is
        // taken back.
        restored.stopped = true;
        return Ok(restored);
    }
    done.map(|()| restored)
}

struct Restorer<'a> {
    databases: (&'a RuntimeDatabase, &'a RuntimeDatabase),
    source: &'a Connection,
    inputs: &'a LedgerReclaimRestoreInputs<'a>,
    watch: &'a LedgerReclaimWatch,
}

impl Restorer<'_> {
    fn run(
        &self,
        target: &mut Connection,
        restored: &mut LedgerReclaimRestored,
    ) -> GlobalLedgerResult<()> {
        self.watch.go_on()?;
        let state = self.admit(target)?;
        restored.generation = state.generation;
        restored.facts_before_sequence = state.facts_before_sequence;
        if let Some((plan_sha256, plan)) = self.inputs.plan {
            if state.plan_sha256.as_deref() != Some(plan_sha256) {
                return Err(another("plan"));
            }
            self.rewrite_segments(target, (plan, &state), restored)?;
        }

        let wanted = self.wanted(&state)?;
        let (head, _) = authenticated_head(self.databases.0, target)?;
        let gone = Bits(reclaimed::read_bits(self.databases.0, target, head)?);
        let mut goes_back = Bits::through(state.source_head_sequence)?;
        for sequence in wanted.each() {
            if gone.has(sequence) {
                goes_back.set(sequence);
            } else if find_record_hash(target, sequence, None, &mut 0)?.is_some() {
                restored.there_already += 1;
            } else {
                return Err(sequence_discontinuity());
            }
        }
        self.watch
            .begin(LedgerReclaimPass::Restore, goes_back.count());
        for (segment, stretches) in stretches_of(&goes_back) {
            self.watch.go_on()?;
            self.write_back(
                target,
                (segment, stretches.as_slice()),
                (&goes_back, &state),
                restored,
            )?;
            self.watch.at(restored.restored.records);
        }
        Ok(())
    }

    /// The ledger says that it was made from the other database, which still is that one. Its state.
    fn admit(&self, target: &Connection) -> GlobalLedgerResult<State> {
        let (database, old) = self.databases;
        if stored_format(target, RESTORE.location())? != Some(RECLAIMED_FORMAT_VERSION) {
            return Err(another("format"));
        }
        authenticated_head(database, target)?;
        let state = State::read(target)?;
        if stored_format(self.source, RESTORE.location())? != Some(FORMAL_FORMAT_VERSION) {
            return Err(another("old_format"));
        }
        // Of another root its head does not read with this one's key.
        let (head, head_sha256) = authenticated_head(old, self.source)
            .map_err(|error| another("old_head").with_detail(error.code().to_owned()))?;
        if (head, &head_sha256) != (state.source_head_sequence, &state.source_head_sha256) {
            return Err(another("old_head").with_detail(format!(
                "head_sequence={head} expected={}",
                state.source_head_sequence
            )));
        }
        // The rows are written value for value, by the places of their columns.
        for table in RECORD_TABLES.into_iter().chain([FRAME_REFS]) {
            if columns_of(self.source, table)? != columns_of(target, table)? {
                return Err(another("columns").with_detail(format!("table={table}")));
            }
        }
        Ok(state)
    }

    /// Every row of `ledger_reclaimed` that cannot be trusted, or is not there although records are
    /// missing, written anew by the plan.
    fn rewrite_segments(
        &self,
        target: &mut Connection,
        (plan, state): (&LedgerReclaimPlan, &State),
        restored: &mut LedgerReclaimRestored,
    ) -> GlobalLedgerResult<()> {
        let database = self.databases.0;
        let transaction = target
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_failed)?;
        let mut rewritten = 0_u64;
        for segment in 0..=segment_of(state.source_head_sequence) {
            self.watch.go_on()?;
            let without_a_row = match reclaimed::stored_segment(database, &transaction, segment)? {
                Stored::Bits { .. } => continue,
                Stored::Nothing => true,
                Stored::Unreadable(_) => false,
            };
            let from = first_of(segment);
            let through = last_of(segment).min(state.source_head_sequence);
            let (bits, missing) = missing_by_the_plan(&transaction, (from, through), plan)?;
            if without_a_row && missing == 0 {
                continue;
            }
            let key = [segment as i64];
            let counted: i64 = transaction
                .query_row(COUNTED_AS_GONE, key, |row| row.get(0))
                .map_err(sql_failed)?;
            if u64::try_from(counted) != Ok(missing) {
                return Err(untold(format!(
                    "segment={segment} missing={missing} counted={counted}"
                )));
            }
            let meta = (state.rule_version, self.inputs.at_unix_ms);
            reclaimed::put_segment(database, &transaction, segment, &bits, meta)
                .map_err(sql_failed)?;
            rewritten += 1;
        }
        if rewritten == 0 {
            return Ok(());
        }
        transaction
            .execute(NEXT_GENERATION, [])
            .map_err(sql_failed)?;
        transaction.commit().map_err(sql_failed)?;
        restored.rewritten_segments = rewritten;
        restored.generation += 1;
        Ok(())
    }

    /// The records the request names, by the old database, which has them all.
    fn wanted(&self, state: &State) -> GlobalLedgerResult<Bits> {
        let head = state.source_head_sequence;
        let mut wanted = Bits::through(head)?;
        for sequence in self.inputs.sequences {
            if !(1..=head).contains(sequence) {
                return Err(no_record(format!(
                    "sequence={sequence} head_sequence={head}"
                )));
            }
            wanted.set(*sequence);
        }
        for run in self.inputs.runs {
            self.watch.go_on()?;
            let run = views::key(run)?;
            let key = [SqlValue::Text(run.clone())];
            if self.add(&mut wanted, OF_RUN, &key)? == 0 {
                return Err(no_record(format!("run={run}")));
            }
        }
        for stretch in self.inputs.kinds {
            self.watch.go_on()?;
            let values = [
                SqlValue::Text(views::key(stretch.event_type)?),
                SqlValue::Integer(encode(stretch.from_sequence)),
                SqlValue::Integer(encode(stretch.to_sequence)),
            ];
            self.add(&mut wanted, OF_TYPE, &values)?;
        }
        Ok(wanted)
    }

    /// Adds the sequences a statement gives; how many they are.
    fn add(&self, wanted: &mut Bits, sql: &str, values: &[SqlValue]) -> GlobalLedgerResult<usize> {
        let mut statement = self.source.prepare(sql).map_err(sql_failed)?;
        let mut rows = statement
            .query(params_from_iter(values.iter()))
            .map_err(sql_failed)?;
        let mut added = 0;
        while let Some(row) = rows.next().map_err(sql_failed)? {
            wanted.set(ordered(row, 0)?);
            added += 1;
        }
        Ok(added)
    }

    /// Writes back the records of `stretches`, all of `segment`, and takes them out of what the ledger
    /// says is gone, in one transaction.
    fn write_back(
        &self,
        target: &mut Connection,
        (segment, stretches): (u64, &[(u64, u64)]),
        (goes_back, state): (&Bits, &State),
        restored: &mut LedgerReclaimRestored,
    ) -> GlobalLedgerResult<()> {
        let transaction = target
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_failed)?;
        let tally = self.write_rows(&transaction, stretches, goes_back)?;
        self.clear_bits(&transaction, (segment, stretches), state.rule_version)?;
        self.take_counts(&transaction, segment, &tally)?;
        self.read_back(&transaction, stretches)
            .map_err(|mut error| {
                append_detail(
                    &mut error,
                    &format!(
                        "segment={segment} was read again before its commit, and nothing of it was written back"
                    ),
                );
                error
            })?;
        transaction
            .execute(NEXT_GENERATION, [])
            .map_err(sql_failed)?;
        let mut facts_before_sequence = restored.facts_before_sequence;
        if let Some(through) = facts_before_sequence
            && !Reclaimed::of(self.databases.0, &transaction).any((1, through))?
        {
            transaction
                .execute(FACTS_ARE_WHOLE, [])
                .map_err(sql_failed)?;
            facts_before_sequence = None;
        }
        transaction.commit().map_err(sql_failed)?;
        restored.restored.add(tally.removed);
        restored.generation += 1;
        restored.facts_before_sequence = facts_before_sequence;
        Ok(())
    }

    /// The rows themselves, each record checked against the old database and where it is written back.
    fn write_rows(
        &self,
        target: &Connection,
        stretches: &[(u64, u64)],
        goes_back: &Bits,
    ) -> GlobalLedgerResult<Tally> {
        let known = severities()?;
        let both = (self.source, target);
        let mut columns = self.source.prepare(WALK).map_err(sql_failed)?;
        let [event_rows, link_rows, artifact_rows] = RECORD_TABLES;
        let mut events =
            Transfer::of_records(both, event_rows, EVENT_COLUMNS, OF_STRETCH, RESTORE)?;
        let mut links = Transfer::of_records(both, link_rows, LINK_COLUMNS, OF_STRETCH, RESTORE)?;
        let mut artifacts = Transfer::of_records(
            both,
            artifact_rows,
            ARTIFACT_COLUMNS,
            ARTIFACTS_OF_STRETCH,
            RESTORE,
        )?;
        let mut frame_refs =
            Transfer::of(both, FRAME_REFS, FRAME_REFS_OF_STRETCH, RESTORE).map_err(sql_failed)?;
        let mut tally = Tally::default();
        for (first, last) in stretches {
            self.watch.go_on()?;
            // Counts each as one that is gone, which it is told as until this transaction ends.
            walk(&mut columns, (*first, *last), goes_back, &known, &mut tally)?;
            let stretch = [*first, *last].map(|sequence| SqlValue::Integer(encode(sequence)));
            let mut previous = None;
            events.run(&stretch, |row| {
                let sequence = ordered(row, 0)?;
                let hash = authenticated(
                    self.databases.1,
                    self.source,
                    row,
                    sequence,
                    previous.take(),
                )?;
                previous = Some((sequence, hash));
                Ok(true)
            })?;
            links.run(&stretch, |_| Ok(true))?;
            artifacts.run(&stretch, |_| Ok(true))?;
            frame_refs.run(&stretch, |_| Ok(true))?;
            let joints = [first.saturating_sub(1), *last]
                .map(|sequence| SqlValue::Integer(encode(sequence)));
            let broken = read_rows_bound(target, BROKEN_CHAIN, &joints, None, &mut 0, false)?;
            if let Some([SqlValue::Integer(sequence)]) = broken.first().map(Vec::as_slice) {
                return Err(failure(
                    LedgerCode::LedgerRecordMismatch.code(),
                    LedgerLocation::VerifySqliteRecord.location(),
                )
                .with_detail(format!("sequence={} chain=broken", decode(*sequence))));
            }
        }
        Ok(tally)
    }

    /// Reads the records of `stretches` where they were written, once they are told as there: each row of
    /// them is the one the record's own bytes give, with its links and its artifacts, and where the frame
    /// index covers them so are its rows there. Where one differs its sequence is in the failure's detail:
    /// a segment has thousands of records, and the request goes on without that one.
    fn read_back(&self, target: &Connection, stretches: &[(u64, u64)]) -> GlobalLedgerResult<()> {
        let extent = frame_refs::read_extent(target)?;
        let mut reader = self.reader(target);
        for (first, last) in stretches {
            self.watch.go_on()?;
            let read = read_stretch(target, &mut reader, extent, (*first, *last));
            if let Err(mut error) = read {
                // Each of them by itself, for the reading of many at a time does not say which it was.
                let differs = (*first..=*last).find(|sequence| {
                    let alone = (*sequence, *sequence);
                    read_stretch(target, &mut self.reader(target), extent, alone).is_err()
                });
                if let Some(sequence) = differs {
                    append_detail(&mut error, &format!("sequence={sequence}"));
                }
                return Err(error);
            }
        }
        Ok(())
    }

    fn reader<'a>(&'a self, target: &'a Connection) -> RowReader<'a> {
        let mut reader = RowReader::new(self.databases.0, target, None);
        // Nothing a Runtime needs, which the log of a start's reads is of.
        reader.noted = false;
        reader
    }

    fn clear_bits(
        &self,
        target: &Connection,
        (segment, stretches): (u64, &[(u64, u64)]),
        rule_version: u64,
    ) -> GlobalLedgerResult<()> {
        let database = self.databases.0;
        let Stored::Bits { mut bits, .. } = reclaimed::stored_segment(database, target, segment)?
        else {
            return Err(untold(format!("segment={segment} bits=none")));
        };
        let from = first_of(segment);
        for (first, last) in stretches {
            for index in first - from..=last - from {
                // Within the segment, whose bits these are all of.
                if let Some(byte) = bits.get_mut((index / 8) as usize) {
                    *byte &= !(1_u8 << (index % 8));
                }
            }
        }
        let meta = (rule_version, self.inputs.at_unix_ms);
        reclaimed::put_segment(database, target, segment, &bits, meta).map_err(sql_failed)
    }

    /// Takes the records of `tally` out of the counts of what is gone, by segment and type and by run.
    fn take_counts(
        &self,
        target: &Connection,
        segment: u64,
        tally: &Tally,
    ) -> GlobalLedgerResult<()> {
        let take = |sql: &str, values: &[SqlValue], what: &str| -> GlobalLedgerResult<()> {
            let changed = target
                .execute(sql, params_from_iter(values.iter()))
                .map_err(sql_failed)?;
            if changed != 1 {
                return Err(untold(format!("table={what} segment={segment}")));
            }
            Ok(())
        };
        for row in tally.count_rows() {
            take(TAKE_COUNT, &row, "ledger_reclaimed_counts")?;
        }
        target
            .execute(DROP_COUNTS, [segment as i64])
            .map_err(sql_failed)?;
        for row in tally.run_rows() {
            let [run, class, _, gone] = <[SqlValue; 4]>::try_from(row)
                .map_err(|_| untold("table=ledger_reclaimed_runs".to_owned()))?;
            let at = SqlValue::Integer(encode(self.inputs.at_unix_ms));
            let of_run = [run, class, gone, at];
            take(TAKE_RUN, &of_run, "ledger_reclaimed_runs")?;
            target
                .execute(DROP_RUN, params_from_iter(of_run.iter().take(2)))
                .map_err(sql_failed)?;
        }
        Ok(())
    }
}

/// Reads the records of one stretch with `reader`, each held against its own bytes, and where `extent` of
/// the frame index covers them their rows there too.
fn read_stretch(
    target: &Connection,
    reader: &mut RowReader<'_>,
    extent: Option<(u64, u64)>,
    (first, last): (u64, u64),
) -> GlobalLedgerResult<()> {
    let after = first.saturating_sub(1);
    let mut named = Vec::new();
    reader.read_chunks(
        &[],
        after,
        last,
        true,
        &mut |event: LedgerEventMetadata| -> GlobalLedgerResult<bool> {
            let sequence = event.sequence();
            if extent.is_some_and(|(from, through)| (from..=through).contains(&sequence)) {
                named.push((sequence, frame_refs::frame_refs(&event)?));
            }
            Ok(true)
        },
    )?;
    if let Some(extent) = extent {
        frame_refs::check_chunk(target, extent, (after, last), &named)?;
    }
    Ok(())
}

/// The names of the columns of `table`, in their order.
fn columns_of(connection: &Connection, table: &str) -> GlobalLedgerResult<Vec<String>> {
    let statement = connection
        .prepare(&format!("SELECT * FROM {table} LIMIT 0"))
        .map_err(sql_failed)?;
    Ok(statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect())
}

/// The bits of the segment that begins at `from` for the records of `from..=through` that are not there,
/// and how many they are. Each has to be one the plan let go: another one was lost.
fn missing_by_the_plan(
    target: &Connection,
    (from, through): (u64, u64),
    plan: &LedgerReclaimPlan,
) -> GlobalLedgerResult<(Vec<u8>, u64)> {
    let range = [from, through].map(|sequence| SqlValue::Integer(encode(sequence)));
    let there = read_rows_bound(target, SEQUENCES_THERE, &range, None, &mut 0, false)?
        .iter()
        .filter_map(|row| match row.first() {
            Some(SqlValue::Integer(sequence)) => Some(decode(*sequence)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let (mut bits, mut missing) = (vec![0_u8; SEGMENT_BYTES], 0_u64);
    let mut expected = from;
    for sequence in there.into_iter().chain([through.saturating_add(1)]) {
        for gone in expected..sequence {
            if !plan.removes(gone) {
                return Err(sequence_discontinuity());
            }
            let index = gone - from;
            if let Some(byte) = bits.get_mut((index / 8) as usize) {
                *byte |= 1_u8 << (index % 8);
            }
            missing += 1;
        }
        expected = sequence.saturating_add(1);
    }
    Ok((bits, missing))
}

/// The set sequences as stretches without a gap, each in one segment, by segment.
fn stretches_of(bits: &Bits) -> BTreeMap<u64, Vec<(u64, u64)>> {
    let mut segments = BTreeMap::<u64, Vec<(u64, u64)>>::new();
    for sequence in bits.each() {
        let stretches = segments.entry(segment_of(sequence)).or_default();
        match stretches.last_mut() {
            Some((_, last)) if *last + 1 == sequence => *last = sequence,
            _ => stretches.push((sequence, sequence)),
        }
    }
    segments
}

/// Tests: the statements on the tables every ledger has, for the plan check.
#[cfg(test)]
pub(super) const STATEMENTS: [&str; 4] = [SEQUENCES_THERE, BROKEN_CHAIN, OF_RUN, OF_TYPE];
