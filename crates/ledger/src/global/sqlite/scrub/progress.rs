// SPDX-License-Identifier: AGPL-3.0-only

//! What the background scrub knows of itself from one open of the ledger to the next (since
//! 0.12.196, `contracts/ledger-observer.md` §15). Before it, a restart began a pass at the first
//! record and counted the whole-file check's interval from the open, so a ledger whose pass takes
//! longer than its Runtime runs never had its last records read, and nobody could see it.
//!
//! - **A round** is a pass over every record and the check of the whole database file at its end
//!   that finds the ledger sound. Since 0.12.200 that check reads the file table by table, and a table
//!   found sound is not read again in its round: `check_tables_left` names the others, over the end of
//!   a pass and a restart too.
//! - **What is kept** ([`Kept`]) lies in the ledger, in the scrub's own records
//!   `ledger.health_observed`: a stretch of a pass read (`ledger_check_progress`), a round ended
//!   (`ledger_check_round_ended`), a whole-file check that gave its snapshot back
//!   (`ledger_whole_file_check_stopped`), since 0.12.205 a table it did not begin
//!   (`ledger_check_table_not_begun`), and a round missing for too long
//!   (`ledger_check_overdue`). Each carries all of it, so an open reads the newest one alone, by the
//!   type index.
//! - **An open goes on** where that record says: the last record the pass had authenticated is read
//!   and authenticated again, and the pass goes on after it, chained to its hash. A record that does
//!   not authenticate there is the scrub's finding, as it is anywhere in a pass. Progress that does
//!   not hold together starts the pass at the first record, and that is recorded at once
//!   (`ledger_check_progress` naming the record it could not use).
//! - **An open looks for that record** among the ledger's health records, newest first, at the pace
//!   of a pass and in at most [`SEARCH_STATEMENTS`] statements. Meanwhile the status says so
//!   ([`LedgerCheckPhase::Searching`]) and the daemon's log has a line, and another once the search
//!   has ended.
//! - **The first open** is one that finds no such record. It counts from itself: nothing is overdue
//!   yet, and its pass starts at the first record. It writes its own first record at once when it
//!   read other health records on the way, so that the next open has it in its first statement; a
//!   ledger without any gives the next open nothing to read past, and its first record comes once it
//!   has been open for the record interval, or with the end of a pass that a whole-file check follows.
//! - **A pass reads every record once**, over as many opens as it takes. One that a restart left after
//!   its last record, before its whole-file check had ended, still reads what was written since; that
//!   is not another reading of the records before, and the time of the latest one stays as it was.
//! - **The whole-file check stays away from an open**: a pass that ends within
//!   [`WHOLE_FILE_CHECK_AFTER_OPEN_MS`] of it keeps its place and waits for the rest of that time
//!   before a check that is due.

use super::{ScrubShared, in_read, in_scrub, lock};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::fact::LedgerEventRead;
use crate::global::GlobalLedgerResult;
use crate::global::sqlite::wal_checkpoint::LedgerStorageReport;
use crate::global::sqlite::{
    NEWEST_CHUNK_ROWS, RowReader, authenticated_head, check_row_relations, encode,
    newest_statement, read_rows_bound, views,
};
use actingcommand_contract::outcome::{LedgerCheckPart, Outcome, VocabularyToken};
use actingcommand_contract::{
    EventType, LedgerCheckInterrupted, LedgerCheckInterruption, LedgerCheckPhase, LedgerCheckStatus,
};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, types::Value as SqlValue};

/// A day: how often a missing round is said, and the unit of
/// `ledger_observer.scrub_overdue_days`.
const DAY_MS: u64 = 86_400_000;

/// How long the ledger is open before a whole-file check begins: ten minutes, the default of
/// `ledger_observer.scrub_progress_interval_ms`. After a restart that cut a check off only the
/// newest records stand before it, so without this it would run beside the Runtime's start.
const WHOLE_FILE_CHECK_AFTER_OPEN_MS: u64 = 600_000;

/// How many statements of [`NEWEST_CHUNK_ROWS`] health records an open reads at most to find the
/// scrub's newest record of itself: 4 096 records, about six seconds at the default rate. An open
/// that has not found it by then takes it that there is none and starts at the first record: the pass
/// reads records again, it leaves none out. Without a limit a ledger with many others was read to its
/// oldest at every open, and a Runtime that ran for less than that took never began a pass.
const SEARCH_STATEMENTS: usize = 16;

/// That the scrub records its progress (`ledger_observer.scrub_progress_interval_ms`) and says that
/// no round has ended for too long (`ledger_observer.scrub_overdue_days`). A scrub without it keeps
/// nothing from one open to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerScrubProgressPolicy {
    interval_ms: u64,
    overdue_ms: u64,
}

impl LedgerScrubProgressPolicy {
    /// `interval_ms` and `overdue_days` at least 1; any other value is `invalid_ledger_config`.
    pub fn new(interval_ms: u64, overdue_days: u64) -> GlobalLedgerResult<Self> {
        match overdue_days.checked_mul(DAY_MS) {
            Some(overdue_ms) if overdue_ms > 0 && interval_ms > 0 => Ok(Self {
                interval_ms,
                overdue_ms,
            }),
            _ => Err(super::invalid_config()),
        }
    }
}

/// How far a table that is put off had come in its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    /// It was not begun for its estimate.
    NotBegun,
    /// The log or a resource kept it from being begun.
    Kept,
    /// It was begun, and did not come to its end.
    Begun,
}

/// A table that was put off since it was last found sound.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Deferred {
    table: String,
    /// How often in a row, for whatever cause.
    times: u64,
    /// How often in a row for its estimate, since it was last begun.
    not_begun: u64,
}

/// Since 0.12.205: how often in a row each table was put off or not begun since it was last found
/// sound; one that is not named was not. It is kept beside the tables the round has left, in their
/// order (`check_deferrals`, `check_not_begun`), so a restart goes on counting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Deferrals(Vec<Deferred>);

impl Deferrals {
    fn find(&self, table: &str) -> Option<&Deferred> {
        self.0.iter().find(|deferred| deferred.table == table)
    }

    /// How often in a row `table` was not begun for its estimate, since it was last begun.
    pub(super) fn not_begun(&self, table: &str) -> u64 {
        self.find(table).map_or(0, |deferred| deferred.not_begun)
    }

    /// Once more for `table`, whose `turn` came so far: how often it is now, for whatever cause.
    pub(super) fn put_off(&mut self, table: &str, turn: Turn) -> u64 {
        let known = self.0.iter().position(|deferred| deferred.table == table);
        let at = known.unwrap_or_else(|| {
            self.0.push(Deferred {
                table: table.to_owned(),
                times: 0,
                not_begun: 0,
            });
            self.0.len() - 1
        });
        let deferred = &mut self.0[at];
        deferred.times = deferred.times.saturating_add(1);
        match turn {
            Turn::NotBegun => deferred.not_begun = deferred.not_begun.saturating_add(1),
            Turn::Kept => {}
            Turn::Begun => deferred.not_begun = 0,
        }
        deferred.times
    }

    pub(super) fn found_sound(&mut self, table: &str) {
        self.0.retain(|deferred| deferred.table != table);
    }

    /// Without the tables that are none of `tables`.
    pub(super) fn keep(&mut self, tables: &[String]) {
        self.0.retain(|deferred| tables.contains(&deferred.table));
    }

    /// One of the two counts for each of `tables`, in their order; `None` while all of them are 0.
    fn of(&self, tables: &[String], count: fn(&Deferred) -> u64) -> Option<Vec<u64>> {
        let counts: Vec<u64> = tables
            .iter()
            .map(|table| self.find(table).map_or(0, count))
            .collect();
        counts.iter().any(|count| *count > 0).then_some(counts)
    }

    /// What [`Self::of`] gave for `tables`, both counts; `None` when one is not as long as they are.
    fn read(
        tables: &[String],
        times: Option<Vec<u64>>,
        not_begun: Option<Vec<u64>>,
    ) -> Option<Self> {
        let times = times.unwrap_or_else(|| vec![0; tables.len()]);
        let not_begun = not_begun.unwrap_or_else(|| vec![0; tables.len()]);
        (times.len() == tables.len() && not_begun.len() == tables.len()).then(|| {
            Self(
                tables
                    .iter()
                    .zip(times.into_iter().zip(not_begun))
                    .filter(|(_, counts)| *counts != (0, 0))
                    .map(|(table, (times, not_begun))| Deferred {
                        table: table.clone(),
                        times,
                        not_begun,
                    })
                    .collect(),
            )
        })
    }
}

/// The latest round.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LastRound {
    EndedAt(u64),
    /// None has ended since this first open.
    NoneSince(u64),
}

impl LastRound {
    /// From when the next round is counted.
    const fn since(self) -> u64 {
        match self {
            Self::EndedAt(at) | Self::NoneSince(at) => at,
        }
    }
}

/// What the next open needs, whole in every record the scrub writes of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    /// The last record the pass authenticated; 0 before its first and between two passes.
    position: u64,
    phase: LedgerCheckPhase,
    round: LastRound,
    /// When a pass last ended: every record was read and authenticated, whatever became of the
    /// whole-file check after it.
    rows_checked_at: Option<u64>,
    /// The pass under way is the one that ended at `rows_checked_at`: a restart left it between its
    /// last record and the end of its whole-file check, so all it still reads is what was written
    /// since, and its end is no new `rows_checked_at`.
    tail_only: bool,
    /// Since 0.12.200: the tables the round's whole-file check has not found sound yet, the next to be
    /// read first and those the log stopped last. Empty before the first of a round and after the
    /// last: a check that begins then reads them all.
    tables_left: Vec<String>,
    /// Since 0.12.205: how often in a row each of them was put off, and how often for its estimate.
    deferrals: Deferrals,
    /// When the round that is missing was last said.
    overdue_said_at: Option<u64>,
    interrupted: Option<LedgerCheckInterrupted>,
}

impl Kept {
    /// A first open at `now`.
    const fn first(now: u64) -> Self {
        Self {
            position: 0,
            phase: LedgerCheckPhase::Rows,
            round: LastRound::NoneSince(now),
            rows_checked_at: None,
            tail_only: false,
            tables_left: Vec::new(),
            deferrals: Deferrals(Vec::new()),
            overdue_said_at: None,
            interrupted: None,
        }
    }

    /// The times of a clock that has been put back since read as `now`: a round is never waited for
    /// from a time to come.
    fn no_later_than(mut self, now: u64) -> Self {
        self.round = match self.round {
            LastRound::EndedAt(at) => LastRound::EndedAt(at.min(now)),
            LastRound::NoneSince(at) => LastRound::NoneSince(at.min(now)),
        };
        self.rows_checked_at = self.rows_checked_at.map(|at| at.min(now));
        self.overdue_said_at = self.overdue_said_at.map(|at| at.min(now));
        self
    }

    fn stamp(&self, outcome: Outcome) -> Outcome {
        let mut outcome = outcome
            .operation(LedgerLocation::LedgerScrub)
            .check_position(self.position)
            .check_phase(self.phase);
        outcome = match self.round {
            LastRound::EndedAt(at) => outcome.checked_at_unix_ms(at),
            LastRound::NoneSince(at) => outcome.unchecked_since_unix_ms(at),
        };
        if let Some(at) = self.rows_checked_at {
            outcome = outcome.rows_checked_at_unix_ms(at);
        }
        if self.tail_only {
            outcome = outcome.check_tail_only(true);
        }
        if !self.tables_left.is_empty() {
            outcome = outcome.check_tables_left(self.tables_left.iter().map(String::as_str));
        }
        let (left, deferrals) = (&self.tables_left, &self.deferrals);
        if let Some(times) = deferrals.of(left, |deferred| deferred.times) {
            outcome = outcome.check_deferrals(times);
        }
        if let Some(times) = deferrals.of(left, |deferred| deferred.not_begun) {
            outcome = outcome.check_not_begun(times);
        }
        if let Some(at) = self.overdue_said_at {
            outcome = outcome.overdue_said_unix_ms(at);
        }
        if let Some(interrupted) = self.interrupted {
            outcome = outcome
                .interrupted_at_unix_ms(interrupted.at_unix_ms)
                .interrupted_by(interrupted.by);
        }
        outcome
    }

    /// What `outcome`, the record at `sequence`, carries; `None` when it does not hold together: a
    /// value is missing or of another shape, or the position is no earlier record.
    fn read(outcome: &Outcome, sequence: u64) -> Option<Self> {
        let round = match (
            time(outcome, "checked_at_unix_ms")?,
            time(outcome, "unchecked_since_unix_ms")?,
        ) {
            (Some(at), None) => LastRound::EndedAt(at),
            (None, Some(at)) => LastRound::NoneSince(at),
            _ => return None,
        };
        let interrupted = match (
            time(outcome, "interrupted_at_unix_ms")?,
            outcome.value("interrupted_by"),
        ) {
            (None, None) => None,
            (Some(at_unix_ms), Some(by)) => Some(LedgerCheckInterrupted {
                at_unix_ms,
                by: serde_json::from_value(by.clone()).ok()?,
            }),
            _ => return None,
        };
        let position = outcome.value("check_position")?.as_u64()?;
        let phase: LedgerCheckPhase =
            serde_json::from_value(outcome.value("check_phase")?.clone()).ok()?;
        let tail_only = match outcome.value("check_tail_only") {
            None => false,
            Some(value) => value.as_bool()?,
        };
        let tables_left: Vec<String> = match outcome.value("check_tables_left") {
            // A list cut at the length a value may have does not name every table that is left, so
            // the check reads them all again.
            Some(_) if outcome.value("check_tables_left_total").is_some() => Vec::new(),
            Some(tables) => serde_json::from_value(tables.clone()).ok()?,
            None => Vec::new(),
        };
        let deferrals = if outcome.value("check_tables_left_total").is_some() {
            // Without the list of the tables their counts say nothing.
            Deferrals::default()
        } else {
            let times = counts(outcome, "check_deferrals")?;
            Deferrals::read(&tables_left, times, counts(outcome, "check_not_begun")?)?
        };
        // An open that still searches knows nothing to keep, so no record says it.
        (position < sequence && phase != LedgerCheckPhase::Searching).then_some(Self {
            position,
            phase,
            round,
            rows_checked_at: time(outcome, "rows_checked_at_unix_ms")?,
            tail_only,
            tables_left,
            deferrals,
            overdue_said_at: time(outcome, "overdue_said_unix_ms")?,
            interrupted,
        })
    }
}

/// The time under `key`, `Some(None)` when it is absent; `None` when it is no time.
fn time(outcome: &Outcome, key: &str) -> Option<Option<u64>> {
    match outcome.value(key) {
        None => Some(None),
        Some(value) => value.as_u64().map(Some),
    }
}

/// The counts under `key`, `Some(None)` when they are absent; `None` when they are no counts.
fn counts(outcome: &Outcome, key: &str) -> Option<Option<Vec<u64>>> {
    match outcome.value(key) {
        None => Some(None),
        Some(value) => serde_json::from_value(value.clone()).ok().map(Some),
    }
}

/// The scrub's newest record of itself: its sequence, and what it carries (`None`: it does not hold
/// together).
type NewestRecord = Option<(u64, Option<Kept>)>;

/// An open's search for the scrub's newest record of itself, ended.
struct Search {
    /// `None`: it found none, or the stop was raised.
    newest: NewestRecord,
    /// The health records it read, the one it found included.
    records: u64,
    elapsed_ms: u64,
    /// It read as many as an open does, and the ledger has older ones.
    at_limit: bool,
}

impl Search {
    /// The developer text of a line about it.
    fn describe(&self) -> String {
        let ended = if self.newest.is_some() {
            "found"
        } else if self.at_limit {
            "limit"
        } else {
            "none"
        };
        format!(
            "search={ended} searched_records={} search_ms={}",
            self.records, self.elapsed_ms
        )
    }
}

/// Says that the open looks for the scrub's newest record of itself in a ledger of `rows` records, in
/// the status and in the daemon's log. Until it has ended nothing else is known.
fn say_searching(shared: &ScrubShared, rows: u64) {
    let phase = LedgerCheckPhase::Searching;
    *lock(&shared.status) = Some(LedgerCheckStatus {
        checked_at_unix_ms: None,
        unchecked_since_unix_ms: None,
        phase,
        rows_checked: 0,
        rows_total: rows,
        interrupted: None,
    });
    let outcome = Outcome::new(LedgerCode::LedgerCheckProgress)
        .operation(LedgerLocation::LedgerScrub)
        .check_position(0_u64)
        .check_phase(phase);
    say(
        shared,
        outcome,
        format!(
            "at=search phase={} rows_total={rows} limit_records={}",
            phase.token(),
            SEARCH_STATEMENTS * NEWEST_CHUNK_ROWS
        ),
    );
}

/// Looks for the scrub's newest record of itself at or below `head`, newest first by the type index,
/// each record read authenticated on its own. It passes over the ledger's other health records, what
/// its own watches found. Few lie after the newest of the scrub's, so its first statement has it;
/// nothing bounds how many a ledger has, so an open that finds none reads [`SEARCH_STATEMENTS`]
/// statements at most. Each has a read transaction of its own, as a pass's chunks have, and starts no
/// earlier than the one before plus its rows at the scrub's rate. It ends early once the stop is
/// raised.
fn search(
    shared: &ScrubShared,
    database: &RuntimeDatabase,
    connection: &mut Connection,
    head: u64,
) -> GlobalLedgerResult<Search> {
    let clock = &*shared.clock;
    let search_started = clock.now_ms();
    let sql = newest_statement();
    let event_type = SqlValue::Text(views::key(EventType::LedgerHealthObserved)?);
    let mut newest = None;
    let mut records = 0_u64;
    let mut statements = 0_usize;
    let mut at_limit = false;
    let mut through = head;
    while through > 0 {
        let started = clock.now_ms();
        let mut read = 0_usize;
        newest = in_read(connection, |connection| {
            let mut reader = RowReader::new(database, connection, None);
            reader.noted = false;
            let rows = read_rows_bound(
                connection,
                &sql,
                &[event_type.clone(), SqlValue::Integer(encode(through))],
                None,
                &mut reader.bytes,
                false,
            )?;
            read = rows.len();
            for row in rows {
                records += 1;
                let (event, links, artifacts) = reader.authenticate(row, 1)?;
                let sequence = event.sequence();
                if let Some(outcome) = event.payload().outcome()
                    && carries_progress(outcome)
                {
                    check_row_relations(&mut reader, sequence, links, artifacts)?;
                    return Ok(Some((sequence, Kept::read(outcome, sequence))));
                }
                through = sequence.saturating_sub(1);
            }
            Ok(None)
        })?;
        // A statement that is not full was the last one.
        if newest.is_some() || read < NEWEST_CHUNK_ROWS {
            break;
        }
        statements += 1;
        if statements == SEARCH_STATEMENTS {
            at_limit = through > 0;
            break;
        }
        let due = shared.next_rows_due(started, u64::try_from(read).unwrap_or(u64::MAX));
        clock.wait_until(due, &shared.stop);
        if shared.stop.is_raised() {
            break;
        }
    }
    Ok(Search {
        newest,
        records,
        elapsed_ms: clock.now_ms().saturating_sub(search_started),
        at_limit,
    })
}

fn carries_progress(outcome: &Outcome) -> bool {
    [
        LedgerCode::LedgerCheckOverdue,
        LedgerCode::LedgerCheckProgress,
        LedgerCode::LedgerCheckRoundEnded,
        LedgerCode::LedgerCheckTableNotBegun,
        LedgerCode::LedgerWholeFileCheckStopped,
    ]
    .into_iter()
    .any(|code| outcome.is(code))
}

/// The scrub's progress while its thread runs.
pub(super) struct Progress {
    policy: LedgerScrubProgressPolicy,
    kept: Kept,
    /// What the ledger's newest record of the scrub carries; `None` before the first.
    recorded: Option<Kept>,
    /// When that was written, or the open, on the scrub's clock.
    recorded_ms: u64,
    /// The records of the pass under way, or of the latest, and how many of them are read.
    rows: u64,
    rows_read: u64,
}

impl Progress {
    /// Reads where the scrub before this open stood, and says it. `None` once the stop is raised.
    pub(super) fn open(
        shared: &ScrubShared,
        database: &RuntimeDatabase,
        policy: LedgerScrubProgressPolicy,
    ) -> GlobalLedgerResult<Option<Self>> {
        let now = shared.clock.now_unix_ms();
        let mut connection = database
            .read_snapshot_connection(LedgerLocation::LedgerScrub.location())
            .map_err(|error| in_scrub(error.into()))?;
        *lock(&shared.interrupt) = Some(connection.get_interrupt_handle());
        let found = in_read(&mut connection, |read| authenticated_head(database, read)).and_then(
            |(head, _)| {
                say_searching(shared, head);
                let search = search(shared, database, &mut connection, head)?;
                Ok((head, search))
            },
        );
        *lock(&shared.interrupt) = None;
        let (rows, search) = found.map_err(in_scrub)?;
        if shared.stop.is_raised() {
            return Ok(None);
        }
        let (recorded, unusable) = match &search.newest {
            None => (None, None),
            Some((_, Some(kept))) => (Some(kept.clone()), None),
            Some((sequence, None)) => (None, Some(*sequence)),
        };
        let mut kept = recorded
            .clone()
            .map_or_else(|| Kept::first(now), |kept| kept.no_later_than(now));
        // The pass had read every record and its whole-file check had begun: neither its end nor its
        // stop is recorded, so the Runtime ended while it ran.
        let cut_off = kept.phase == LedgerCheckPhase::WholeFile;
        if cut_off {
            kept.phase = LedgerCheckPhase::Rows;
            kept.interrupted = Some(LedgerCheckInterrupted {
                at_unix_ms: now,
                by: LedgerCheckInterruption::RuntimeEnded,
            });
        }
        let mut progress = Self {
            policy,
            rows_read: kept.position,
            kept,
            recorded,
            recorded_ms: shared.clock.now_ms(),
            rows,
        };
        progress.publish(shared);
        let mut outcome = Outcome::new(LedgerCode::LedgerCheckProgress);
        let mut developer = format!("at=open {} {}", progress.describe(), search.describe());
        if let Some(sequence) = unusable {
            outcome = outcome.ledger_sequence(sequence);
            developer = format!("{developer} unusable_record={sequence}");
        }
        // An open that read other health records and found none of the scrub's writes one at once: the
        // next one finds it in its first statement, and counts the days from this one.
        let read_past_others = search.newest.is_none() && search.records > 0;
        let outcome = if cut_off || unusable.is_some() || read_past_others {
            progress.record(shared, outcome)
        } else {
            progress.kept.stamp(outcome)
        };
        say(shared, outcome, developer);
        Ok(Some(progress))
    }

    /// When the first whole-file check of this open is due, on the scrub's clock: its interval after
    /// the latest round ended, or after the first open of all while none has.
    pub(super) fn whole_file_check_due(&self, shared: &ScrubShared) -> u64 {
        let at = self
            .kept
            .round
            .since()
            .saturating_add(shared.whole_file_check_interval_ms);
        on_scrub_clock(shared, at)
    }

    /// A pass starts over `rows` records: the record after which it reads. After an open that found a
    /// pass under way that is the one before the last it had authenticated, which is so read and
    /// authenticated again before the pass goes on after it.
    pub(super) fn pass_started(&mut self, shared: &ScrubShared, rows: u64) -> u64 {
        self.kept.phase = LedgerCheckPhase::Rows;
        self.rows = rows;
        self.rows_read = self.kept.position;
        self.publish(shared);
        self.kept.position.saturating_sub(1)
    }

    /// The pass has authenticated every record through `position`, and goes on.
    pub(super) fn rows_read(&mut self, shared: &ScrubShared, position: u64) {
        self.kept.position = position;
        self.rows_read = position;
        self.publish(shared);
        self.on_the_way(shared);
    }

    /// The pass has authenticated every record. Before a whole-file check that is recorded, so that
    /// an open finds the check cut off; otherwise the pass's end is recorded when the ledger says
    /// that one is under way, or when a record is due. A whole-file check waits here until the
    /// ledger, open since `opened_ms`, has been so for [`WHOLE_FILE_CHECK_AFTER_OPEN_MS`].
    /// Meanwhile the pass keeps its place at its last record, in its phase `rows`: an open after a
    /// restart finds no check cut off, for none had begun, and does not start over.
    pub(super) fn pass_ended(
        &mut self,
        shared: &ScrubShared,
        opened_ms: u64,
        whole_file_check_next: bool,
    ) {
        self.rows_read = self.rows;
        self.kept.position = self.rows;
        if !self.kept.tail_only {
            self.kept.rows_checked_at = Some(shared.clock.now_unix_ms());
            self.kept.tail_only = true;
        }
        if whole_file_check_next {
            let from = opened_ms.saturating_add(WHOLE_FILE_CHECK_AFTER_OPEN_MS);
            if shared.clock.now_ms() < from {
                self.publish(shared);
                self.on_the_way(shared);
                shared.clock.wait_until(from, &shared.stop);
                if shared.stop.is_raised() {
                    return;
                }
            }
            self.kept.phase = LedgerCheckPhase::WholeFile;
        } else {
            self.wait_for_next_pass();
        }
        self.publish(shared);
        self.say_overdue_when_due(shared);
        let under_way = self
            .recorded
            .as_ref()
            .is_some_and(|recorded| recorded.phase != LedgerCheckPhase::Waiting);
        if !self.is_recorded() && (whole_file_check_next || under_way) {
            self.record(shared, Outcome::new(LedgerCode::LedgerCheckProgress));
        } else {
            self.record_when_due(shared);
        }
    }

    /// The tables the round's whole-file check has left, as the scrub before this open recorded them.
    pub(super) fn tables_left(&self) -> Vec<String> {
        self.kept.tables_left.clone()
    }

    /// How often in a row each of them was put off, and for its estimate, as it recorded that.
    pub(super) fn deferrals(&self) -> Deferrals {
        self.kept.deferrals.clone()
    }

    /// The same as it is now, for the next record.
    pub(super) fn keep_deferrals(&mut self, deferrals: &Deferrals) {
        self.kept.deferrals = deferrals.clone();
    }

    /// The whole-file check goes on with the first of the tables `left`.
    pub(super) fn table_begins(&mut self, shared: &ScrubShared, left: &[String]) {
        self.kept.tables_left = left.to_vec();
        self.on_the_way(shared);
    }

    /// `table` is found sound, in `elapsed_ms`, and `left` are the tables of the round that are not
    /// yet. A line for the daemon's log says so; the record is written when one is due, as for the
    /// rows of a pass, so a restart reads no more again than that. Without `goes_on` the check has
    /// read every table it reads after this pass: while any is left the pass is over without a round,
    /// which is recorded at once.
    pub(super) fn table_ended(
        &mut self,
        shared: &ScrubShared,
        table: &str,
        left: &[String],
        goes_on: bool,
        elapsed_ms: u64,
    ) {
        self.kept.tables_left = left.to_vec();
        say(
            shared,
            self.outcome(),
            format!(
                "at=table table={table} elapsed_ms={elapsed_ms} {}",
                self.describe()
            ),
        );
        if goes_on {
            self.on_the_way(shared);
        } else if !left.is_empty() {
            self.tables_waiting(shared);
        }
    }

    /// The next pass resumes precisely these tables. A resource warning is separate from
    /// this ordinary progress record: it invents neither a restart nor a log interruption.
    pub(super) fn tables_waiting(&mut self, shared: &ScrubShared) {
        self.wait_for_next_pass();
        self.publish(shared);
        self.record(shared, Outcome::new(LedgerCode::LedgerCheckProgress));
    }

    /// `ledger_check_progress` with what is kept now.
    pub(super) fn outcome(&self) -> Outcome {
        self.kept
            .stamp(Outcome::new(LedgerCode::LedgerCheckProgress))
    }

    /// The whole-file check found every table of the file sound, its last part, since the latest
    /// pass, begun at `started_ms`: the round has ended.
    pub(super) fn round_ended(&mut self, shared: &ScrubShared, started_ms: u64) {
        let elapsed_ms = shared.clock.now_ms().saturating_sub(started_ms);
        self.wait_for_next_pass();
        self.kept.tables_left = Vec::new();
        self.kept.round = LastRound::EndedAt(shared.clock.now_unix_ms());
        self.kept.overdue_said_at = None;
        self.publish(shared);
        let outcome = Outcome::new(LedgerCode::LedgerCheckRoundEnded).elapsed_ms(elapsed_ms);
        let outcome = self.record(shared, outcome);
        say(
            shared,
            outcome,
            format!("{} elapsed_ms={elapsed_ms}", self.describe()),
        );
    }

    /// The whole-file check put a table off because of the log, which `outcome` says: the log
    /// `interrupted` it, or it was not begun for what the log was expected to become. The next open
    /// goes on with the tables `left` in their order, as the next pass's end does. Without `goes_on` it
    /// reads no other of them now: the pass is over without a round. `outcome` with what is kept, as
    /// it is recorded.
    pub(super) fn table_put_off(
        &mut self,
        shared: &ScrubShared,
        left: &[String],
        goes_on: bool,
        interrupted: bool,
        outcome: Outcome,
    ) -> Outcome {
        self.kept.tables_left = left.to_vec();
        if !goes_on {
            self.wait_for_next_pass();
        }
        if interrupted {
            self.kept.interrupted = Some(LedgerCheckInterrupted {
                at_unix_ms: shared.clock.now_unix_ms(),
                by: LedgerCheckInterruption::LogOverLimit,
            });
        }
        self.publish(shared);
        self.record(shared, outcome)
    }

    /// When a wait for the next pass has something to do before that pass, on the scrub's clock.
    pub(super) fn wakes_at(&self, shared: &ScrubShared) -> u64 {
        let overdue = on_scrub_clock(shared, self.overdue_at(shared));
        if self.is_recorded() {
            overdue
        } else {
            overdue.min(self.record_due())
        }
    }

    /// Says a missing round and records the progress, each when it is due.
    pub(super) fn on_the_way(&mut self, shared: &ScrubShared) {
        self.say_overdue_when_due(shared);
        self.record_when_due(shared);
    }

    fn wait_for_next_pass(&mut self) {
        self.kept.phase = LedgerCheckPhase::Waiting;
        self.kept.position = 0;
        self.kept.tail_only = false;
    }

    fn record_due(&self) -> u64 {
        self.recorded_ms.saturating_add(self.policy.interval_ms)
    }

    /// Whether the ledger's newest record of the scrub carries what is kept now.
    fn is_recorded(&self) -> bool {
        self.recorded.as_ref() == Some(&self.kept)
    }

    fn record_when_due(&mut self, shared: &ScrubShared) {
        if !self.is_recorded() && shared.clock.now_ms() >= self.record_due() {
            self.record(shared, Outcome::new(LedgerCode::LedgerCheckProgress));
        }
    }

    /// How long a round may be missing. A whole-file check that is not even due yet is not missing,
    /// nor is one that has just become due: it has a day to find the end of a pass.
    fn overdue_after_ms(&self, shared: &ScrubShared) -> u64 {
        self.policy
            .overdue_ms
            .max(shared.whole_file_check_interval_ms.saturating_add(DAY_MS))
    }

    /// When the missing round is said next: once it is missing for too long, then once a day.
    fn overdue_at(&self, shared: &ScrubShared) -> u64 {
        let first = self
            .kept
            .round
            .since()
            .saturating_add(self.overdue_after_ms(shared));
        self.kept
            .overdue_said_at
            .map_or(first, |said| said.saturating_add(DAY_MS).max(first))
    }

    fn say_overdue_when_due(&mut self, shared: &ScrubShared) {
        let now = shared.clock.now_unix_ms();
        if now < self.overdue_at(shared) {
            return;
        }
        let missing_ms = now.saturating_sub(self.kept.round.since());
        let limit_ms = self.overdue_after_ms(shared);
        // A pass that ended within the limit read every record, so only the check after it is.
        let missing = match self.kept.rows_checked_at {
            Some(at) if now.saturating_sub(at) < limit_ms => LedgerCheckPart::WholeFile,
            _ => LedgerCheckPart::Rows,
        };
        let rows_checked_at = self
            .kept
            .rows_checked_at
            .map_or_else(|| "never".to_owned(), |at| at.to_string());
        self.kept.overdue_said_at = Some(now);
        let outcome = Outcome::new(LedgerCode::LedgerCheckOverdue)
            .elapsed_ms(missing_ms)
            .limit_ms(limit_ms)
            .check_missing(missing);
        let outcome = self.record(shared, outcome);
        say(
            shared,
            outcome,
            format!(
                "missing={missing} {} rows_checked_at_unix_ms={rows_checked_at} elapsed_ms={missing_ms} limit_ms={limit_ms}",
                self.describe()
            ),
        );
    }

    /// Writes `outcome` with what is kept as a record of the ledger, without waiting for it.
    fn record(&mut self, shared: &ScrubShared, outcome: Outcome) -> Outcome {
        let outcome = self.kept.stamp(outcome);
        shared.queue.capture_finding(outcome.clone());
        self.recorded = Some(self.kept.clone());
        self.recorded_ms = shared.clock.now_ms();
        outcome
    }

    fn publish(&self, shared: &ScrubShared) {
        let (checked_at_unix_ms, unchecked_since_unix_ms) = match self.kept.round {
            LastRound::EndedAt(at) => (Some(at), None),
            LastRound::NoneSince(at) => (None, Some(at)),
        };
        *lock(&shared.status) = Some(LedgerCheckStatus {
            checked_at_unix_ms,
            unchecked_since_unix_ms,
            phase: self.kept.phase,
            rows_checked: self.rows_read,
            rows_total: self.rows,
            interrupted: self.kept.interrupted,
        });
    }

    /// The developer text of a line about it: the latest round, the pass, the latest interruption and
    /// the tables the round has left.
    fn describe(&self) -> String {
        let round = match self.kept.round {
            LastRound::EndedAt(at) => format!("checked_at_unix_ms={at}"),
            LastRound::NoneSince(at) => {
                format!("checked_at_unix_ms=never unchecked_since_unix_ms={at}")
            }
        };
        let interrupted = self.kept.interrupted.map_or_else(String::new, |last| {
            format!(
                " interrupted_at_unix_ms={} interrupted_by={}",
                last.at_unix_ms,
                last.by.token()
            )
        });
        let tables_left = if self.kept.tables_left.is_empty() {
            String::new()
        } else {
            format!(" tables_left={}", self.kept.tables_left.join(","))
        };
        format!(
            "{round} phase={} rows_checked={} rows_total={}{interrupted}{tables_left}",
            self.kept.phase.token(),
            self.rows_read,
            self.rows
        )
    }
}

/// `at_unix_ms` on the scrub's clock; now for a time that has passed.
fn on_scrub_clock(shared: &ScrubShared, at_unix_ms: u64) -> u64 {
    let clock = &*shared.clock;
    clock
        .now_ms()
        .saturating_add(at_unix_ms.saturating_sub(clock.now_unix_ms()))
}

/// Hands a line to actingd.
fn say(shared: &ScrubShared, outcome: Outcome, developer: String) {
    lock(&shared.reports).push(LedgerStorageReport { outcome, developer });
}
