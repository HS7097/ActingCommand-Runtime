// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R4 (`contracts/ledger-maintenance.md`, "A database without the reclaimed records"): a
//! new database beside a stopped one, with everything that one has but the records of an approved plan.
//! The old one is only read, and the new one is no Runtime's: whoever asked puts it in place, or not.
//!
//! - **Only less than the plan goes.** The ledger is judged once more as it is now, with the plan's own
//!   cutoffs, and only what both let go is left out: a record that came after the plan, or that a new
//!   hold, a new frame or anything else names since, stays. What that comes to is told before a byte is
//!   written, and where it is too little of the plan nothing is ([`LedgerReclaimJudged`]).
//! - **What stays is checked and written value for value**: the bytes of each record against its hash,
//!   its tag and the hash of the record before it, which is read where that one goes. Nothing is
//!   decoded and written again.
//! - **One read transaction** from the judgment to the last row, so both see one ledger.
//! - **The new file is filled in one transaction** without indexes, which are made at the end of it in
//!   the words the old file has for them. The format's number is the last thing written: a file that is
//!   not finished has none.
//! - **The usage tally** of the new file is counted anew on the way, every record that stays and every
//!   one that goes, for an older build's records were never counted. What is there of a segment is then
//!   what the tally has of it less what `ledger_reclaimed_counts` has.

use super::super::{
    ARTIFACT_COLUMNS, EVENT_COLUMNS, FORMAL_FORMAT_VERSION, LINK_COLUMNS, RECLAIMED_FORMAT_VERSION,
    SqlRow, SqlValue, authenticated_head, encode, failure, reclaimed, record_tag,
    sequence_discontinuity, sql_error, stored_format, stored_record_hash,
    usage_tally::{self, CountedRecord, Counts, last_of, segment_of},
};
use super::compare::{LedgerReclaimCheck, counted_before};
use super::judge::{Bits, WALK, count, judge, ordered, severities, text};
use super::plan::mismatch;
use super::{
    BUILD, LedgerReclaimAmount, LedgerReclaimClass, LedgerReclaimInputs, LedgerReclaimPass,
    LedgerReclaimPlan, LedgerReclaimStartLine, LedgerReclaimWatch, STEPS_PER_LOOK, identifier,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_contract::EventType;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_database::{DatabaseRebuild, RebuildSettings, RuntimeDatabase, digest};
use rusqlite::types::{ToSqlOutput, ValueRef};
use rusqlite::{Connection, Row, Statement, TransactionBehavior, params_from_iter};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

/// The tables of the records themselves, of which the rows that stay are written; every other table is
/// written whole.
pub(super) const RECORD_TABLES: [&str; 3] = ["ledger_events", "ledger_links", "ledger_artifacts"];
/// The one other table that has rows of single records.
pub(super) const FRAME_REFS: &str = "ledger_frame_refs";
/// The stretch of a table of the records, by its key.
pub(super) const OF_STRETCH: &str =
    "NOT INDEXED WHERE sequence>=?1 AND sequence<=?2 ORDER BY sequence";
/// The same of the artifact rows, of which a record has several.
pub(super) const ARTIFACTS_OF_STRETCH: &str =
    "WHERE sequence>=?1 AND sequence<=?2 ORDER BY sequence,ordinal";
/// The first change of what the reclaiming goes by.
const GENERATION: u64 = 1;

/// Who let the plan be carried out, and when: what the request says of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerReclaimApproval {
    pub approved_by: Option<String>,
    pub approved_at_unix_ms: Option<u64>,
}

/// What a new database is made with.
#[derive(Debug, Clone)]
pub struct LedgerReclaimBuildInputs {
    /// The approved plan, as [`LedgerReclaimPlan::read`] gives it, and the digest that names it.
    pub plan: LedgerReclaimPlan,
    pub plan_sha256: String,
    /// What the ledger is judged with as it is now. Its cutoffs are not asked: they are the plan's.
    pub now: LedgerReclaimInputs,
    /// How many of a hundred of the plan's records may stay before it is too little to write for.
    pub max_spared_percent: u64,
    /// An empty folder for the new file.
    pub folder: PathBuf,
    pub settings: RebuildSettings,
    pub approval: LedgerReclaimApproval,
    /// When the records were reclaimed, as the new ledger says it.
    pub at_unix_ms: u64,
}

/// What the judgment of the ledger as it is now leaves of a plan. It is told before anything is written,
/// for the writing takes long and is worth nothing where nothing goes: a start line whose places are not
/// all known, or a dump that waits for the next start, keeps every record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerReclaimJudged {
    /// The records the plan lets go, and those of them that go now.
    pub planned_records: u64,
    pub now_records: u64,
    /// The least of them that have to go for anything to be written.
    pub least_records: u64,
    /// How far back the next start reads, as it is now.
    pub start_line: LedgerReclaimStartLine,
}

impl LedgerReclaimJudged {
    fn of(
        (planned_records, now_records): (u64, u64),
        max_spared_percent: u64,
        start_line: LedgerReclaimStartLine,
    ) -> Self {
        let may_stay = u128::from(planned_records) * u128::from(max_spared_percent.min(100)) / 100;
        let may_stay = u64::try_from(may_stay).unwrap_or(planned_records);
        Self {
            planned_records,
            now_records,
            // One at least, however many may stay, where the plan lets any go.
            least_records: (planned_records - may_stay).max(planned_records.min(1)),
            start_line,
        }
    }

    /// It in `key=value` words, for a person to read.
    pub fn words(&self) -> String {
        let place =
            |place: Option<u64>| place.map_or_else(|| "unknown".to_owned(), |at| at.to_string());
        let line = &self.start_line;
        format!(
            "planned_records={} now_records={} least_records={} start_line={} owner_epochs={} contained_settlement={} planning_checkpoint={} fact_snapshot={} frame_index_whole={} dump_waits={}",
            self.planned_records,
            self.now_records,
            self.least_records,
            line.sequence,
            place(line.owner_epochs),
            place(line.contained_settlement),
            place(line.planning_checkpoint),
            place(line.fact_snapshot),
            line.frame_index_whole,
            line.dump_waits
        )
    }

    /// `ledger_reclaim_shortfall` where less goes than has to.
    fn admit(&self) -> GlobalLedgerResult<()> {
        if self.now_records >= self.least_records {
            return Ok(());
        }
        Err(
            GlobalLedgerError::request(LedgerCode::LedgerReclaimShortfall.code(), BUILD.location())
                .with_detail(self.words())
                .with_outcome(
                    Outcome::new(LedgerCode::LedgerReclaimShortfall)
                        .operation(BUILD)
                        .count(self.now_records)
                        .limit_count(self.least_records)
                        .ledger_sequence(self.start_line.sequence),
                ),
        )
    }
}

/// A database that was written to its end. It is none to use before it was compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerReclaimBuilt {
    pub head_sequence: u64,
    pub head_sha256: Option<String>,
    /// The records it has, and those it has not.
    pub left: LedgerReclaimAmount,
    pub removed: LedgerReclaimAmount,
    /// The records of the plan that stay all the same, for something names them since.
    pub spared_records: u64,
    pub(super) bits: Bits,
}

fn sql_failed(error: rusqlite::Error) -> GlobalLedgerError {
    sql_error(error, BUILD.location())
}

/// A name of the schema in a statement.
pub(super) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Lets whoever asked stop the statements of `connection`.
pub(super) fn stoppable(
    connection: &Connection,
    watch: &Arc<LedgerReclaimWatch>,
) -> rusqlite::Result<()> {
    let watch = Arc::clone(watch);
    connection.progress_handler(STEPS_PER_LOOK, Some(move || watch.asks_to_stop()))
}

pub(super) fn unstoppable(connection: &Connection) -> rusqlite::Result<()> {
    connection.progress_handler(0, None::<fn() -> bool>)
}

/// Writes the new database of `database`, on its shared connection, which is held to the end. `judged` is
/// told what goes before a file is made. `None`: it was told to stop, and what is in the folder is no
/// database.
pub(in crate::global) fn build(
    database: &RuntimeDatabase,
    inputs: &LedgerReclaimBuildInputs,
    watch: &Arc<LedgerReclaimWatch>,
    judged: impl FnOnce(&LedgerReclaimJudged),
) -> GlobalLedgerResult<Option<LedgerReclaimBuilt>> {
    if watch.asks_to_stop() {
        return Ok(None);
    }
    let mut connection = database.connection(BUILD.location())?;
    stoppable(&connection, watch).map_err(sql_failed)?;
    let built = watch.attend(|| write(database, &mut connection, inputs, watch, judged));
    unstoppable(&connection).map_err(sql_failed)?;
    if watch.stopped() {
        // Whatever the interrupted statement said of itself, it was stopped.
        return Ok(None);
    }
    built.map(Some)
}

fn write(
    database: &RuntimeDatabase,
    connection: &mut Connection,
    inputs: &LedgerReclaimBuildInputs,
    watch: &Arc<LedgerReclaimWatch>,
    judged: impl FnOnce(&LedgerReclaimJudged),
) -> GlobalLedgerResult<LedgerReclaimBuilt> {
    let snapshot = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|error| sql_error(error, LedgerLocation::BeginSqliteSnapshot.location()))?;
    let source: &Connection = &snapshot;
    admit(database, source, &inputs.plan)?;
    let mut now = judge(
        database,
        source,
        &LedgerReclaimInputs {
            cutoffs: inputs.plan.cutoffs,
            ..inputs.now.clone()
        },
        watch,
    )?;
    let removed = Bits(std::mem::take(&mut now.removed)).and(&inputs.plan.removed);
    let left_of_the_plan = LedgerReclaimJudged::of(
        (inputs.plan.remove.records, removed.count()),
        inputs.max_spared_percent,
        now.start_line,
    );
    judged(&left_of_the_plan);
    left_of_the_plan.admit()?;

    let rebuild =
        DatabaseRebuild::create(source, &inputs.folder, &inputs.settings, BUILD.location())?;
    let target = rebuild.connection();
    stoppable(target, watch).map_err(sql_failed)?;
    target
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(sql_failed)?;
    let schema = schema_of(source).map_err(sql_failed)?;
    for table in schema.iter().filter(|object| object.is_table()) {
        target.execute_batch(&table.sql).map_err(sql_failed)?;
    }
    let head = now.head_sequence;
    let tally = copy_records(database, (source, target), (&removed, head), watch)?;
    let tallied = usage_tally::has_tables(source)?;
    // The comparison asks the same at the end of an hour more. Every record of the old ledger was
    // counted just now, so a count of its own that is another is known here.
    if tallied && let Some(found) = counted_before(source, &tally.counted.of_every_record())? {
        return Err(LedgerReclaimCheck::UsageAccounted.mismatch(
            BUILD,
            1,
            format!("{}: {found}", LedgerReclaimCheck::UsageAccounted.as_str()),
        ));
    }
    copy_tables((source, target), &schema, (&removed, tallied), watch)?;
    if tallied {
        usage_tally::write_counts(target, &tally.counted)?;
    }
    let rest = schema
        .iter()
        .filter(|object| !object.is_table())
        .collect::<Vec<_>>();
    watch.begin(LedgerReclaimPass::Indexes, rest.len() as u64);
    for (made, object) in (1_u64..).zip(rest) {
        watch.go_on()?;
        target.execute_batch(&object.sql).map_err(sql_failed)?;
        watch.at(made);
    }
    record(database, target, inputs, (&now, &removed), &tally)?;
    target
        .pragma_update(None, "user_version", RECLAIMED_FORMAT_VERSION)
        .and_then(|()| target.execute_batch("COMMIT"))
        .map_err(sql_failed)?;
    snapshot
        .commit()
        .map_err(|error| sql_error(error, LedgerLocation::CloseSqliteSnapshot.location()))?;

    watch.begin(LedgerReclaimPass::Finish, 0);
    watch.go_on()?;
    rebuild.finish(BUILD.location())?;
    Ok(LedgerReclaimBuilt {
        head_sequence: head,
        head_sha256: now.head_sha256,
        left: tally.left,
        removed: tally.removed,
        spared_records: inputs
            .plan
            .remove
            .records
            .saturating_sub(tally.removed.records),
        bits: removed,
    })
}

/// The plan is one of this ledger: the record it ends with is here as it was. The ledger may have gone
/// on since.
fn admit(
    database: &RuntimeDatabase,
    source: &Connection,
    plan: &LedgerReclaimPlan,
) -> GlobalLedgerResult<()> {
    const HEAD: &str = "/plan/head_sequence";
    if stored_format(source, BUILD.location())? != Some(FORMAL_FORMAT_VERSION) {
        return Err(mismatch(HEAD).with_detail(
            "the ledger is not one of a Runtime, or records of it were reclaimed before".to_owned(),
        ));
    }
    let (head, _) = authenticated_head(database, source)?;
    if plan.head_sequence > head {
        return Err(mismatch(HEAD).with_detail(format!("the ledger ends at {head}")));
    }
    let stored = match plan.head_sequence {
        0 => None,
        sequence => Some(stored_record_hash(source, sequence, None, &mut 0)?),
    };
    if stored != plan.head_sha256 {
        return Err(mismatch("/plan/head_sha256"));
    }
    Ok(())
}

/// A table, an index or a view as the schema has it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct SchemaObject {
    kind: String,
    pub(super) name: String,
    sql: String,
}

impl SchemaObject {
    pub(super) fn is_table(&self) -> bool {
        self.kind == "table"
    }

    /// Whether it is a table the new file has the same rows of, the frame index those of the records that
    /// stay. The tables of the records are not, and where the old file has the usage tally (`tallied`)
    /// its two tables are not: that is counted anew.
    pub(super) fn has_the_same_rows(&self, tallied: bool) -> bool {
        let name = self.name.as_str();
        self.is_table()
            && !RECORD_TABLES.contains(&name)
            && !(tallied && usage_tally::is_table_name(name))
    }
}

/// What the schema of a database has, in the order it was made; SQLite's own tables and the indexes a
/// table's own words make are not among them.
pub(super) fn schema_of(connection: &Connection) -> rusqlite::Result<Vec<SchemaObject>> {
    connection
        .prepare(
            "SELECT type,name,sql FROM sqlite_schema WHERE sql IS NOT NULL AND name NOT GLOB 'sqlite_*' ORDER BY rowid",
        )?
        .query_map([], |row| {
            Ok(SchemaObject {
                kind: row.get(0)?,
                name: row.get(1)?,
                sql: row.get(2)?,
            })
        })?
        .collect()
}

/// A read of the old database and the write of the same columns into the new one.
pub(super) struct Transfer<'s, 't> {
    read: Statement<'s>,
    write: Statement<'t>,
    columns: usize,
    /// Whose work it is, for a failure to say.
    operation: LedgerLocation,
}

impl<'s, 't> Transfer<'s, 't> {
    /// The rows of `table` that `which` selects, with every column it has.
    pub(super) fn of(
        (source, target): (&'s Connection, &'t Connection),
        table: &str,
        which: &str,
        operation: LedgerLocation,
    ) -> rusqlite::Result<Self> {
        let table = quoted(table);
        let read = source.prepare(&format!("SELECT * FROM {table} {which}"))?;
        let columns = read.column_count();
        let values = (1..=columns)
            .map(|column| format!("?{column}"))
            .collect::<Vec<_>>()
            .join(",");
        let write = target.prepare(&format!("INSERT INTO {table} VALUES ({values})"))?;
        Ok(Self {
            read,
            write,
            columns,
            operation,
        })
    }

    /// The same of a table of the records, whose columns are `columns` and no others: they are read by
    /// their places.
    pub(super) fn of_records(
        both: (&'s Connection, &'t Connection),
        table: &str,
        columns: &str,
        which: &str,
        operation: LedgerLocation,
    ) -> GlobalLedgerResult<Self> {
        let transfer = Self::of(both, table, which, operation)
            .map_err(|error| sql_error(error, operation.location()))?;
        if transfer.read.column_names() != columns.split(',').collect::<Vec<_>>() {
            return Err(failure(
                LedgerCode::LedgerSchemaIncomplete.code(),
                operation.location(),
            )
            .with_detail(format!("table={table}")));
        }
        Ok(transfer)
    }

    /// Writes each row read with `values` that `stays` lets through, value for value.
    pub(super) fn run(
        &mut self,
        values: &[SqlValue],
        mut stays: impl FnMut(&Row<'_>) -> GlobalLedgerResult<bool>,
    ) -> GlobalLedgerResult<()> {
        let operation = self.operation;
        let sql_failed = |error| sql_error(error, operation.location());
        let mut rows = self
            .read
            .query(params_from_iter(values.iter()))
            .map_err(sql_failed)?;
        while let Some(row) = rows.next().map_err(sql_failed)? {
            if !stays(row)? {
                continue;
            }
            for column in 0..self.columns {
                let value = row.get_ref(column).map_err(sql_failed)?;
                self.write
                    .raw_bind_parameter(column + 1, ToSqlOutput::Borrowed(value))
                    .map_err(sql_failed)?;
            }
            if self.write.raw_execute().map_err(sql_failed)? != 1 {
                return Err(failure(
                    LedgerCode::LedgerInsertIncomplete.code(),
                    operation.location(),
                ));
            }
        }
        Ok(())
    }
}

/// What goes and what stays, as the tables beside the bits tell it.
#[derive(Default)]
pub(super) struct Tally {
    classes: HashMap<String, LedgerReclaimClass>,
    /// Every record, what goes and what stays together, as the usage tally counts them.
    pub(super) counted: Counts,
    /// What goes, by segment and type: below warning, and warning or above.
    counts: BTreeMap<u64, BTreeMap<String, [LedgerReclaimAmount; 2]>>,
    /// Of each run with a record that goes, how many of its steps and how many of its observations do.
    runs: HashMap<String, [u64; 2]>,
    pub(super) removed: LedgerReclaimAmount,
    pub(super) left: LedgerReclaimAmount,
}

/// The classes a run's records go by, as `ledger_reclaimed_runs` has them.
const RUN_CLASSES: [(LedgerReclaimClass, &str); 2] = [
    (LedgerReclaimClass::Steps, "steps"),
    (LedgerReclaimClass::Observations, "observations"),
];

impl Tally {
    /// Adds the record of a row of `WALK`.
    fn add(
        &mut self,
        row: &Row<'_>,
        sequence: u64,
        goes: bool,
        known: &[(String, bool)],
    ) -> GlobalLedgerResult<()> {
        let invalid = || failure(LedgerCode::InvalidSqliteValue.code(), BUILD.location());
        let name = text(row, 1)?.ok_or_else(invalid)?;
        let amount = LedgerReclaimAmount {
            records: 1,
            bytes: count(row, 5)?,
        };
        let severity = text(row, 2)?.ok_or_else(invalid)?;
        let warning = known
            .iter()
            .find_map(|(known, warning)| (known == severity).then_some(*warning));
        self.counted.add(&CountedRecord {
            sequence,
            event_type: name,
            // One this build does not know stays, and counts with the warnings as it does in the plan.
            warning: warning.unwrap_or(true),
            timestamp_unix_ms: ordered(row, 4)?,
            bytes: amount.bytes,
        });
        if !goes {
            self.left.add(amount);
            return Ok(());
        }
        self.removed.add(amount);
        let warning = warning.ok_or_else(invalid)?;
        let types = self.counts.entry(segment_of(sequence)).or_default();
        let sides = match types.get_mut(name) {
            Some(sides) => sides,
            None => types.entry(name.to_owned()).or_default(),
        };
        sides[usize::from(warning)].add(amount);
        let Some(run) = text(row, 8)? else {
            return Ok(());
        };
        let class = match self.classes.get(name) {
            Some(class) => *class,
            None => {
                let class = LedgerReclaimClass::of(identifier::<EventType>(name));
                self.classes.insert(name.to_owned(), class);
                class
            }
        };
        if let Some(at) = RUN_CLASSES.iter().position(|(one, _)| *one == class) {
            let classes = match self.runs.get_mut(run) {
                Some(classes) => classes,
                None => self.runs.entry(run.to_owned()).or_default(),
            };
            classes[at] += 1;
        }
        Ok(())
    }

    /// The rows of `ledger_reclaimed_counts`, in the order of their key.
    pub(super) fn count_rows(&self) -> Vec<SqlRow> {
        let mut rows = Vec::new();
        for (segment, types) in &self.counts {
            for (name, sides) in types {
                for (warning, side) in (0_i64..).zip(sides) {
                    if side.records > 0 {
                        rows.push(vec![
                            plain(*segment),
                            SqlValue::Text(name.clone()),
                            SqlValue::Integer(warning),
                            plain(side.records),
                            plain(side.bytes),
                        ]);
                    }
                }
            }
        }
        rows
    }

    /// The rows of `ledger_reclaimed_runs` without their time, in the order of their key: one for each
    /// class of a run that lost a record of it, `done`, for what was to go of it is gone, with how many
    /// were not written. Others of the class may be there still.
    pub(super) fn run_rows(&self) -> Vec<SqlRow> {
        let mut rows = Vec::new();
        for (run, classes) in &self.runs {
            for ((_, class), gone) in RUN_CLASSES.iter().zip(classes) {
                if *gone > 0 {
                    rows.push((run, *class, *gone));
                }
            }
        }
        rows.sort_unstable();
        rows.into_iter()
            .map(|(run, class, gone)| {
                vec![
                    SqlValue::Text(run.clone()),
                    SqlValue::Text(class.to_owned()),
                    SqlValue::Text("done".to_owned()),
                    plain(gone),
                ]
            })
            .collect()
    }
}

/// A count as the tables store it.
fn plain(value: u64) -> SqlValue {
    SqlValue::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Reads the records `from..=through` by their columns, none missing, adds each to `tally`, and returns
/// the stretches of those that stay.
pub(super) fn walk(
    statement: &mut Statement<'_>,
    (from, through): (u64, u64),
    removed: &Bits,
    known: &[(String, bool)],
    tally: &mut Tally,
) -> GlobalLedgerResult<Vec<(u64, u64)>> {
    let mut stretches = Vec::<(u64, u64)>::new();
    let mut expected = from;
    let mut rows = statement
        .query([encode(from.saturating_sub(1)), encode(through)])
        .map_err(sql_failed)?;
    while let Some(row) = rows.next().map_err(sql_failed)? {
        let sequence = ordered(row, 0)?;
        if sequence != expected {
            return Err(sequence_discontinuity());
        }
        expected += 1;
        let goes = removed.has(sequence);
        tally.add(row, sequence, goes, known)?;
        if goes {
            continue;
        }
        match stretches.last_mut() {
            Some((_, last)) if *last + 1 == sequence => *last = sequence,
            _ => stretches.push((sequence, sequence)),
        }
    }
    if expected != through + 1 {
        return Err(sequence_discontinuity());
    }
    Ok(stretches)
}

/// Writes the records that stay, with their link and artifact rows, in the ledger's order.
fn copy_records(
    database: &RuntimeDatabase,
    (source, target): (&Connection, &Connection),
    (removed, head): (&Bits, u64),
    watch: &LedgerReclaimWatch,
) -> GlobalLedgerResult<Tally> {
    let known = severities()?;
    let both = (source, target);
    let mut columns = source.prepare(WALK).map_err(sql_failed)?;
    let [event_rows, link_rows, artifact_rows] = RECORD_TABLES;
    let mut events = Transfer::of_records(both, event_rows, EVENT_COLUMNS, OF_STRETCH, BUILD)?;
    let mut links = Transfer::of_records(both, link_rows, LINK_COLUMNS, OF_STRETCH, BUILD)?;
    let mut artifacts = Transfer::of_records(
        both,
        artifact_rows,
        ARTIFACT_COLUMNS,
        ARTIFACTS_OF_STRETCH,
        BUILD,
    )?;

    let mut tally = Tally::default();
    let mut previous = None;
    watch.begin(LedgerReclaimPass::Copy, head);
    let mut from = 1;
    while from <= head {
        watch.go_on()?;
        let through = last_of(segment_of(from)).min(head);
        for (first, last) in walk(&mut columns, (from, through), removed, &known, &mut tally)? {
            let stretch = [first, last].map(|sequence| SqlValue::Integer(encode(sequence)));
            let mut expected = first;
            events.run(&stretch, |row| {
                let sequence = ordered(row, 0)?;
                if sequence != expected {
                    return Err(sequence_discontinuity());
                }
                expected += 1;
                watch.at(sequence);
                let hash = authenticated(database, source, row, sequence, previous.take())?;
                previous = Some((sequence, hash));
                Ok(true)
            })?;
            if expected != last + 1 {
                return Err(sequence_discontinuity());
            }
            links.run(&stretch, |_| Ok(true))?;
            artifacts.run(&stretch, |_| Ok(true))?;
        }
        watch.at(through);
        from = through + 1;
    }
    Ok(tally)
}

/// The hash of the record of `row`, whose bytes, tag and predecessor's hash are what the ledger wrote.
/// `previous` is the record written before it; where that is not its predecessor, which goes, that one's
/// hash is read.
pub(super) fn authenticated(
    database: &RuntimeDatabase,
    source: &Connection,
    row: &Row<'_>,
    sequence: u64,
    previous: Option<(u64, String)>,
) -> GlobalLedgerResult<String> {
    let damaged = || {
        failure(
            LedgerCode::LedgerRecordMismatch.code(),
            LedgerLocation::VerifySqliteRecord.location(),
        )
        .with_detail(format!("sequence={sequence}"))
    };
    let before = match sequence.saturating_sub(1) {
        0 => None,
        predecessor => Some(match previous {
            Some((read, hash)) if read == predecessor => hash,
            _ => stored_record_hash(source, predecessor, None, &mut 0)?,
        }),
    };
    let ValueRef::Blob(record) = row.get_ref(10).map_err(sql_failed)? else {
        return Err(damaged());
    };
    let hash = digest(record);
    let tag = record_tag(database, record, &hash, before.as_deref());
    let whole = text(row, 11)? == Some(hash.as_str())
        && text(row, 12)? == before.as_deref()
        && text(row, 13)? == Some(tag.as_str());
    if whole { Ok(hash) } else { Err(damaged()) }
}

/// Writes every other table whole, but of the frame index the rows of the records that stay.
fn copy_tables(
    (source, target): (&Connection, &Connection),
    schema: &[SchemaObject],
    (removed, tallied): (&Bits, bool),
    watch: &LedgerReclaimWatch,
) -> GlobalLedgerResult<()> {
    let tables = schema
        .iter()
        .filter(|object| object.has_the_same_rows(tallied))
        .collect::<Vec<_>>();
    watch.begin(LedgerReclaimPass::Tables, tables.len() as u64);
    for (written, table) in (1_u64..).zip(tables) {
        watch.go_on()?;
        let mut transfer = Transfer::of((source, target), &table.name, "NOT INDEXED", BUILD)
            .map_err(sql_failed)?;
        let of_record = if table.name == FRAME_REFS {
            Some(transfer.read.column_index("sequence").map_err(sql_failed)?)
        } else {
            None
        };
        transfer.run(&[], |row| match of_record {
            Some(column) => Ok(!removed.has(ordered(row, column)?)),
            None => Ok(true),
        })?;
        watch.at(written);
    }
    Ok(())
}

/// Writes the four tables of the reclaimed records.
fn record(
    database: &RuntimeDatabase,
    target: &Connection,
    inputs: &LedgerReclaimBuildInputs,
    (now, removed): (&LedgerReclaimPlan, &Bits),
    tally: &Tally,
) -> GlobalLedgerResult<()> {
    let (plan, at) = (&inputs.plan, inputs.at_unix_ms);
    let rule_version = u64::from(plan.rule_version);
    reclaimed::create(target)
        .and_then(|()| reclaimed::write_bits(database, target, &removed.0, (rule_version, at)))
        .map_err(sql_failed)?;
    let insert = |sql: &str, rows: Vec<SqlRow>| -> rusqlite::Result<()> {
        let mut statement = target.prepare(sql)?;
        for row in rows {
            statement.execute(params_from_iter(row))?;
        }
        Ok(())
    };
    insert(
        "INSERT INTO ledger_reclaimed_counts (segment,event_type,warning,records,bytes) VALUES (?1,?2,?3,?4,?5)",
        tally.count_rows(),
    )
    .map_err(sql_failed)?;
    let mut runs = tally.run_rows();
    for run in &mut runs {
        run.push(SqlValue::Integer(encode(at)));
    }
    insert(
        "INSERT INTO ledger_reclaimed_runs (run_id,class,state,records,at_unix_ms) VALUES (?1,?2,?3,?4,?5)",
        runs,
    )
    .map_err(sql_failed)?;
    let mut state = state_values(
        plan,
        &inputs.plan_sha256,
        (now.head_sequence, &now.head_sha256),
    );
    state.extend([
        words(&inputs.approval.approved_by),
        inputs
            .approval
            .approved_at_unix_ms
            .map_or(SqlValue::Null, |at| SqlValue::Integer(encode(at))),
    ]);
    insert(
        "INSERT INTO ledger_reclaim_state (singleton,generation,rule_version,steps_before_unix_ms,observations_before_unix_ms,evidence_before_unix_ms,facts_before_sequence,plan_sha256,source_head_sequence,source_head_sha256,approved_by,approved_at_unix_ms) VALUES (1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        vec![state],
    )
    .map_err(sql_failed)
}

fn words(value: &Option<String>) -> SqlValue {
    value.clone().map_or(SqlValue::Null, SqlValue::Text)
}

/// What the one row of `ledger_reclaim_state` has to say of a ledger that ends with the record
/// `head_sequence`, in the order of its columns but for who approved it. The facts' place is the plan's
/// fact watermark itself, which is the last one whose facts can be restored, as
/// `contracts/ledger-observer.md` §11.12 says it.
pub(super) fn state_values(
    plan: &LedgerReclaimPlan,
    plan_sha256: &str,
    (head_sequence, head_sha256): (u64, &Option<String>),
) -> SqlRow {
    let stored = |value: u64| SqlValue::Integer(encode(value));
    vec![
        plain(GENERATION),
        plain(u64::from(plan.rule_version)),
        stored(plan.cutoffs.steps_before_unix_ms),
        stored(plan.cutoffs.observations_before_unix_ms),
        stored(plan.cutoffs.evidence_before_unix_ms),
        stored(plan.fact_watermark),
        SqlValue::Text(plan_sha256.to_owned()),
        stored(head_sequence),
        words(head_sha256),
    ]
}
