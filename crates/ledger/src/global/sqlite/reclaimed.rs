// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #285 R2 (`contracts/ledger-observer.md` §11.12): the reclaimed records of a ledger. A
//! record whose look-back is over may one day be taken out of the ledger. Its sequence then stays
//! recorded as reclaimed, one bit of `ledger_reclaimed`, and a ledger with such records is one of
//! format 3 (`RECLAIMED_FORMAT_VERSION`), which has that table and the three beside it. Only
//! `ledger-maintenance reclaim-build` makes such a ledger (Workflow #285 R4), in a folder beside the
//! state root, and `reclaim-swap` puts it in the place of a Runtime's own (Workflow #285 R5); every
//! ledger a Runtime creates is of format 2.
//!
//! - **A sequence without its row** is one of two things to a reader that wants every sequence:
//!   recorded here, and the read goes on; or not recorded, and it is the damage it always was, with
//!   the code it always had ([`Reclaimed::require`], [`Reclaimed::cover`], [`Reclaimed::account`]).
//!   A sequence recorded here whose row is stored all the same is damage too
//!   ([`Reclaimed::refuse`]).
//! - **A ledger of format 2** has none of these tables. A reader that wants every sequence asks the
//!   format once, any other only when it misses a row; nothing else is read.
//! - **A row that cannot be trusted** (its shape, its tag or its count) leaves its segment unknown:
//!   a missing sequence there is not held against the ledger, for nothing tells the two kinds
//!   apart. It stops no start. Every read notes such a row: the background scrub says it, once a pass
//!   ([`Reclaimed::take_unreadable`]), and the receipt of a verification or of an evidence opening
//!   says of how many segments nothing is known ([`Reclaimed::unreadable_through`]).
//! - The bits are read in the read transaction of the rows they are held against, a segment at a
//!   time, and no longer kept than that.

// A ledger with reclaimed records, made by hand, for tests here and in other crates.
#[cfg(any(test, feature = "test-hooks"))]
pub(in crate::global) mod for_test;

use super::usage_tally::{SEGMENT_RECORDS, first_of, last_of, segment_of};
use super::{
    RECLAIMED_FORMAT_VERSION, ReadBudget, SqlRow, decode, encode, failure, format_version,
    read_rows_bound,
};
use crate::codes::{LedgerCode, LedgerLocation};
use crate::global::{GlobalLedgerError, GlobalLedgerResult};
use actingcommand_runtime_database::RuntimeDatabase;
use rusqlite::{Connection, types::Value as SqlValue};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The tables of format 3, which `schema.sql` leaves out: a new root is of format 2. Segments are
/// the usage tally's. Segments, records, bytes, versions and generations are plain counts; sequences
/// and times are `ordered-u64-v1`.
///
/// - `ledger_reclaimed`: by segment, one bit for each of its sequences (bit `n % 8`, the lowest
///   first, of byte `n / 8` for the segment's sequence `n`, from 0), set for a reclaimed one; how
///   many are set; the version of the rules that chose them, and when the row was last written.
/// - `ledger_reclaimed_counts`: what those records were and how many bytes they took, as the usage
///   tally counts them.
/// - `ledger_reclaimed_runs`: by run and class of its records, how far their reclaiming is.
/// - `ledger_reclaim_state`: what the reclaiming goes by; `generation` counts the changes, and
///   `facts_before_sequence` is the last sequence whose fact records may have been reclaimed
///   (Workflow #285 R3, `point_read::facts_kept_from`; NULL when none was): the plan's fact watermark
///   itself, as `contracts/ledger-observer.md` §11.12 says it. Of the fact records through it each
///   key's last `fact.published` and its last `fact.invalidated` are always there, and every one after
///   it is.
const SCHEMA: &str = "CREATE TABLE ledger_reclaimed (
    segment INTEGER PRIMARY KEY CHECK (segment >= 0),
    bits BLOB NOT NULL,
    records INTEGER NOT NULL,
    rule_version INTEGER NOT NULL,
    at_unix_ms INTEGER NOT NULL,
    integrity_tag TEXT NOT NULL
) STRICT;
CREATE TABLE ledger_reclaimed_counts (
    segment INTEGER NOT NULL CHECK (segment >= 0),
    event_type TEXT NOT NULL,
    warning INTEGER NOT NULL CHECK (warning IN (0, 1)),
    records INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    PRIMARY KEY (segment, event_type, warning)
) STRICT, WITHOUT ROWID;
CREATE TABLE ledger_reclaimed_runs (
    run_id TEXT NOT NULL,
    class TEXT NOT NULL CHECK (class IN ('steps', 'observations')),
    state TEXT NOT NULL CHECK (state IN ('marked', 'done', 'partial')),
    records INTEGER NOT NULL,
    at_unix_ms INTEGER NOT NULL,
    PRIMARY KEY (run_id, class)
) STRICT, WITHOUT ROWID;
CREATE TABLE ledger_reclaim_state (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    generation INTEGER NOT NULL,
    rule_version INTEGER NOT NULL,
    steps_before_unix_ms INTEGER,
    observations_before_unix_ms INTEGER,
    evidence_before_unix_ms INTEGER,
    facts_before_sequence INTEGER,
    plan_sha256 TEXT,
    approved_by TEXT,
    approved_at_unix_ms INTEGER,
    source_head_sequence INTEGER,
    source_head_sha256 TEXT
) STRICT;";

/// Their names.
pub(super) const TABLES: [&str; 4] = [
    "ledger_reclaimed",
    "ledger_reclaimed_counts",
    "ledger_reclaimed_runs",
    "ledger_reclaim_state",
];

/// The bytes of a segment's bits.
pub(super) const SEGMENT_BYTES: usize = (SEGMENT_RECORDS / 8) as usize;
const _: () = assert!(SEGMENT_BYTES as u64 * 8 == SEGMENT_RECORDS);

/// The domain of a row's tag.
const TAG_DOMAIN: &str = "ledger-reclaimed-v1";

const READ_SEGMENT: &str = "SELECT segment,bits,records,rule_version,at_unix_ms,integrity_tag FROM ledger_reclaimed WHERE segment=?1";
// Every row: one for each 65,536 sequences.
const READ_SEGMENTS: &str = "SELECT segment,bits,records,rule_version,at_unix_ms,integrity_tag FROM ledger_reclaimed ORDER BY segment";
// Of an unreadable row's segment; the gate holds it to the plan rule (`plan_check`).
pub(super) const COUNT_STORED: &str =
    "SELECT COUNT(*) FROM ledger_events NOT INDEXED WHERE sequence>=?1 AND sequence<=?2";

/// What the table holds of one segment.
pub(super) enum Stored {
    /// No row: none of its sequences is reclaimed.
    Nothing,
    Bits {
        bits: Vec<u8>,
        /// How many of them are set.
        records: u64,
    },
    /// A row that cannot be trusted, and the check it did not pass.
    Unreadable(&'static str),
}

impl Stored {
    fn of(database: &RuntimeDatabase, segment: u64, row: SqlRow) -> Self {
        let Ok(
            [
                _,
                SqlValue::Blob(bits),
                SqlValue::Integer(records),
                SqlValue::Integer(rule_version),
                SqlValue::Integer(at),
                SqlValue::Text(tag),
            ],
        ) = <[SqlValue; 6]>::try_from(row)
        else {
            return Self::Unreadable("shape");
        };
        let (Ok(records), Ok(rule_version)) = (u64::try_from(records), u64::try_from(rule_version))
        else {
            return Self::Unreadable("shape");
        };
        if bits.len() != SEGMENT_BYTES {
            return Self::Unreadable("length");
        }
        let meta = (records, rule_version, decode(at));
        if tag != integrity_tag(database, segment, &bits, meta) {
            return Self::Unreadable("integrity_tag");
        }
        if records != count_set(&bits) {
            return Self::Unreadable("records");
        }
        Self::Bits { bits, records }
    }
}

/// The keyed tag of a row, over all it holds.
fn integrity_tag(
    database: &RuntimeDatabase,
    segment: u64,
    bits: &[u8],
    (records, rule_version, at_unix_ms): (u64, u64, u64),
) -> String {
    database.integrity_tag(
        TAG_DOMAIN,
        &[
            &segment.to_be_bytes(),
            bits,
            &records.to_be_bytes(),
            &rule_version.to_be_bytes(),
            &at_unix_ms.to_be_bytes(),
        ],
    )
}

/// The four tables of format 3, empty, in the caller's transaction (Workflow #285 R4). Whoever makes
/// them writes the format's number too.
pub(super) fn create(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch(SCHEMA)
}

/// Writes the rows of `ledger_reclaimed` for `removed`, one bit for each sequence of the ledger as a
/// plan's bits have them: a segment none of whose sequences is set has no row (Workflow #285 R4).
pub(super) fn write_bits(
    database: &RuntimeDatabase,
    connection: &Connection,
    removed: &[u8],
    (rule_version, at_unix_ms): (u64, u64),
) -> rusqlite::Result<()> {
    let mut insert = connection.prepare(
        "INSERT INTO ledger_reclaimed (segment,bits,records,rule_version,at_unix_ms,integrity_tag) VALUES (?1,?2,?3,?4,?5,?6)",
    )?;
    for (segment, set) in (0_u64..).zip(removed.chunks(SEGMENT_BYTES)) {
        let records = count_set(set);
        if records == 0 {
            continue;
        }
        let mut bits = set.to_vec();
        bits.resize(SEGMENT_BYTES, 0);
        let meta = (records, rule_version, at_unix_ms);
        let tag = integrity_tag(database, segment, &bits, meta);
        insert.execute(rusqlite::params![
            segment as i64,
            bits,
            records as i64,
            rule_version as i64,
            encode(at_unix_ms),
            tag
        ])?;
    }
    Ok(())
}

/// What the table holds of `segment`, as `connection` reads it in its transaction (Workflow #285 R5).
pub(super) fn stored_segment(
    database: &RuntimeDatabase,
    connection: &Connection,
    segment: u64,
) -> GlobalLedgerResult<Stored> {
    let key = [SqlValue::Integer(
        i64::try_from(segment).unwrap_or(i64::MAX),
    )];
    let row = read_rows_bound(connection, READ_SEGMENT, &key, None, &mut 0, false)?.pop();
    Ok(row.map_or(Stored::Nothing, |row| Stored::of(database, segment, row)))
}

/// Writes the row of `segment` anew for `bits`, [`SEGMENT_BYTES`] of them, in the caller's transaction,
/// whatever the row held; a segment none of whose bits is set loses its row (Workflow #285 R5).
pub(super) fn put_segment(
    database: &RuntimeDatabase,
    connection: &Connection,
    segment: u64,
    bits: &[u8],
    (rule_version, at_unix_ms): (u64, u64),
) -> rusqlite::Result<()> {
    connection.execute(
        "DELETE FROM ledger_reclaimed WHERE segment=?1",
        [segment as i64],
    )?;
    let records = count_set(bits);
    if records == 0 {
        return Ok(());
    }
    let meta = (records, rule_version, at_unix_ms);
    let tag = integrity_tag(database, segment, bits, meta);
    connection.execute(
        "INSERT INTO ledger_reclaimed (segment,bits,records,rule_version,at_unix_ms,integrity_tag) VALUES (?1,?2,?3,?4,?5,?6)",
        rusqlite::params![
            segment as i64,
            bits,
            records as i64,
            rule_version as i64,
            encode(at_unix_ms),
            tag
        ],
    )?;
    Ok(())
}

/// Every reclaimed sequence through `head`, in the same shape (Workflow #285 R4). A row that cannot be
/// trusted is `ledger_index_mismatch`, and so is a bit past the head.
pub(super) fn read_bits(
    database: &RuntimeDatabase,
    connection: &Connection,
    head: u64,
) -> GlobalLedgerResult<Vec<u8>> {
    let overflow = || mismatch(format!("head_sequence={head}"));
    let mut all = vec![0_u8; usize::try_from(head.div_ceil(8)).map_err(|_| overflow())?];
    for row in read_rows_bound(connection, READ_SEGMENTS, &[], None, &mut 0, false)? {
        let segment = segment_number(&row)?;
        let bits = match Stored::of(database, segment, row) {
            Stored::Bits { bits, .. } => bits,
            Stored::Nothing => continue,
            Stored::Unreadable(check) => {
                return Err(mismatch(format!("segment={segment} check={check}")));
            }
        };
        let from = usize::try_from(segment)
            .ok()
            .and_then(|segment| segment.checked_mul(SEGMENT_BYTES))
            .ok_or_else(overflow)?;
        for (at, byte) in bits.into_iter().enumerate().filter(|(_, byte)| *byte != 0) {
            match all.get_mut(from.saturating_add(at)) {
                Some(slot) => *slot = byte,
                None => return Err(overflow()),
            }
        }
    }
    let past_the_head = head % 8 != 0
        && all
            .last()
            .is_some_and(|byte| u64::from(byte.leading_zeros()) < 8 - head % 8);
    if past_the_head {
        return Err(overflow());
    }
    Ok(all)
}

/// How many of `bits` are set.
fn count_set(bits: &[u8]) -> u64 {
    bits.iter().map(|byte| u64::from(byte.count_ones())).sum()
}

/// Whether every bit from `low` through `high` of a segment's is set.
fn all_set(bits: &[u8], low: u64, high: u64) -> bool {
    let (first, last) = ((low / 8) as usize, (high / 8) as usize);
    let from = 0xff_u8 << (low % 8);
    let to = 0xff_u8 >> (7 - high % 8);
    if first == last {
        return bits[first] & from & to == from & to;
    }
    bits[first] & from == from
        && bits[last] & to == to
        && bits[first + 1..last].iter().all(|byte| *byte == 0xff)
}

/// Whether any bit from `low` through `high` of a segment's is set.
fn any_set(bits: &[u8], low: u64, high: u64) -> bool {
    let (first, last) = ((low / 8) as usize, (high / 8) as usize);
    let from = 0xff_u8 << (low % 8);
    let to = 0xff_u8 >> (7 - high % 8);
    if first == last {
        return bits[first] & from & to != 0;
    }
    bits[first] & from != 0
        || bits[last] & to != 0
        || bits[first + 1..last].iter().any(|byte| *byte != 0)
}

/// The segment of a row of `READ_SEGMENTS`.
fn segment_number(row: &[SqlValue]) -> GlobalLedgerResult<u64> {
    let segment = match row.first() {
        Some(SqlValue::Integer(segment)) => u64::try_from(*segment).ok(),
        _ => None,
    };
    segment.ok_or_else(|| mismatch("segment=invalid".to_owned()))
}

/// `ledger_index_mismatch`: the table and the stored rows contradict each other.
fn mismatch(what: String) -> GlobalLedgerError {
    failure(
        LedgerCode::LedgerIndexMismatch.code(),
        LedgerLocation::RecoverSequence.location(),
    )
    .with_detail(format!("table=ledger_reclaimed {what}"))
}

/// A row of the table that a read could not trust.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct UnreadableSegment {
    pub(super) segment: u64,
    /// The check it did not pass: `shape`, `length`, `integrity_tag` or `records`.
    pub(super) check: &'static str,
}

impl UnreadableSegment {
    /// The first and the last sequence of the segment.
    pub(super) const fn sequences(self) -> (u64, u64) {
        (first_of(self.segment), last_of(self.segment))
    }
}

/// The reclaimed records of the ledger one read transaction sees.
pub(super) struct Reclaimed<'a> {
    /// Where the rows are read; `None` when all of them are held.
    source: Option<(&'a RuntimeDatabase, &'a Connection)>,
    /// Whether the ledger has the tables; `None` while nobody asked.
    kept: Option<bool>,
    /// The latest row read, by its segment; of a snapshot, every row.
    held: BTreeMap<u64, Stored>,
    /// The rows read that cannot be trusted, each segment once.
    unreadable: Vec<UnreadableSegment>,
}

impl<'a> Reclaimed<'a> {
    /// Those of the ledger `connection` reads in its transaction. Nothing is read before it is
    /// asked for.
    pub(super) fn of(database: &'a RuntimeDatabase, connection: &'a Connection) -> Self {
        Self {
            source: Some((database, connection)),
            kept: None,
            held: BTreeMap::new(),
            unreadable: Vec::new(),
        }
    }

    /// None, whatever the ledger has: to a reader that wants every row.
    pub(super) fn none() -> Self {
        Self {
            source: None,
            kept: Some(false),
            held: BTreeMap::new(),
            unreadable: Vec::new(),
        }
    }

    /// All of them, read at once, for a reader that checks its rows after its transaction ended.
    /// `format` is the ledger's; one of format 2 has none, and nothing is read.
    pub(super) fn snapshot(
        format: i64,
        database: &RuntimeDatabase,
        connection: &Connection,
        budget: ReadBudget,
        bytes: &mut u64,
    ) -> GlobalLedgerResult<Self> {
        let mut snapshot = Self::none();
        if format == RECLAIMED_FORMAT_VERSION {
            snapshot.kept = Some(true);
            for row in read_rows_bound(connection, READ_SEGMENTS, &[], budget, bytes, false)? {
                let segment = segment_number(&row)?;
                let stored = snapshot.stored(database, segment, row);
                snapshot.held.insert(segment, stored);
            }
        }
        Ok(snapshot)
    }

    /// What `row`, the one of `segment`, holds; one that cannot be trusted is noted.
    fn stored(&mut self, database: &RuntimeDatabase, segment: u64, row: SqlRow) -> Stored {
        let stored = Stored::of(database, segment, row);
        if let Stored::Unreadable(check) = stored
            && self.unreadable.iter().all(|noted| noted.segment != segment)
        {
            self.unreadable.push(UnreadableSegment { segment, check });
        }
        stored
    }

    fn kept(&mut self) -> GlobalLedgerResult<bool> {
        match (self.kept, self.source) {
            (Some(kept), _) => Ok(kept),
            (None, Some((_, connection))) => {
                let kept = format_version(connection)? == RECLAIMED_FORMAT_VERSION;
                self.kept = Some(kept);
                Ok(kept)
            }
            (None, None) => Ok(false),
        }
    }

    fn row(&mut self, segment: u64) -> GlobalLedgerResult<Option<&Stored>> {
        if let Some((database, connection)) = self.source
            && !self.held.contains_key(&segment)
        {
            let key = [SqlValue::Integer(
                i64::try_from(segment).unwrap_or(i64::MAX),
            )];
            let stored = read_rows_bound(connection, READ_SEGMENT, &key, None, &mut 0, false)?
                .pop()
                .map_or(Stored::Nothing, |row| self.stored(database, segment, row));
            self.held.clear();
            self.held.insert(segment, stored);
        }
        Ok(self.held.get(&segment))
    }

    /// Whether every sequence of `from..=through`, none of which has its row, is recorded as
    /// reclaimed or lies in a segment nothing is known of: in a ledger of format 2 none is.
    pub(super) fn recorded(&mut self, (from, through): (u64, u64)) -> GlobalLedgerResult<bool> {
        if from > through {
            return Ok(true);
        }
        if !self.kept()? {
            return Ok(false);
        }
        for segment in segment_of(from)..=segment_of(through) {
            let first = first_of(segment);
            let (low, high) = (
                from.max(first) - first,
                through.min(last_of(segment)) - first,
            );
            let recorded = match self.row(segment)? {
                Some(Stored::Bits { bits, .. }) => all_set(bits, low, high),
                Some(Stored::Unreadable(_)) => true,
                Some(Stored::Nothing) | None => false,
            };
            if !recorded {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Workflow #285 R3: whether a sequence of `from..=through` is recorded as reclaimed or lies in a
    /// segment nothing is known of, whatever rows the range has: in a ledger of format 2 none is.
    pub(super) fn any(&mut self, (from, through): (u64, u64)) -> GlobalLedgerResult<bool> {
        if from > through || !self.kept()? {
            return Ok(false);
        }
        for segment in segment_of(from)..=segment_of(through) {
            let first = first_of(segment);
            let (low, high) = (
                from.max(first) - first,
                through.min(last_of(segment)) - first,
            );
            let found = match self.row(segment)? {
                Some(Stored::Bits { bits, .. }) => any_set(bits, low, high),
                Some(Stored::Unreadable(_)) => true,
                Some(Stored::Nothing) | None => false,
            };
            if found {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Every sequence of `range`, none of which has its row, is [`Self::recorded`]; otherwise
    /// `missing`.
    pub(super) fn require(
        &mut self,
        range: (u64, u64),
        missing: impl Fn() -> GlobalLedgerError,
    ) -> GlobalLedgerResult<()> {
        if self.recorded(range)? {
            Ok(())
        } else {
            Err(missing())
        }
    }

    /// [`Self::require`] of every sequence of `after < sequence <= through` that is none of
    /// `stored`, the sequences in that range that have their row, ascending.
    pub(super) fn cover(
        &mut self,
        (after, through): (u64, u64),
        stored: impl IntoIterator<Item = u64>,
        missing: impl Fn() -> GlobalLedgerError,
    ) -> GlobalLedgerResult<()> {
        let mut read = after;
        for sequence in stored {
            self.require(
                (read.saturating_add(1), sequence.saturating_sub(1)),
                &missing,
            )?;
            self.refuse(sequence)?;
            read = sequence;
        }
        self.require((read.saturating_add(1), through), missing)
    }

    /// `sequence` has its row, so it is not recorded as reclaimed; otherwise
    /// `ledger_index_mismatch`.
    pub(super) fn refuse(&mut self, sequence: u64) -> GlobalLedgerResult<()> {
        if !self.kept()? {
            return Ok(());
        }
        let segment = segment_of(sequence);
        let index = sequence.saturating_sub(first_of(segment));
        if let Some(Stored::Bits { bits, .. }) = self.row(segment)?
            && all_set(bits, index, index)
        {
            return Err(mismatch(format!("sequence={sequence} row=stored")));
        }
        Ok(())
    }

    /// The `stored` rows of the ledger and the sequences recorded as reclaimed are together all of
    /// `1..=head`. The rows' own counts are added up, not their bits; what is missing in a segment
    /// nothing is known of is taken for reclaimed. Fewer are `missing`, more
    /// `ledger_index_mismatch`.
    pub(super) fn account(
        &mut self,
        head: u64,
        stored: u64,
        budget: ReadBudget,
        bytes: &mut u64,
        missing: impl Fn() -> GlobalLedgerError,
    ) -> GlobalLedgerResult<()> {
        if !self.kept()? {
            return Err(missing());
        }
        let Some((database, connection)) = self.source else {
            return Err(missing());
        };
        let mut accounted = stored;
        for row in read_rows_bound(connection, READ_SEGMENTS, &[], budget, bytes, false)? {
            let segment = segment_number(&row)?;
            let reclaimed = match self.stored(database, segment, row) {
                Stored::Nothing => 0,
                Stored::Bits { records, .. } => records,
                Stored::Unreadable(_) => {
                    let (from, through) = (first_of(segment), last_of(segment).min(head));
                    let span = through.saturating_add(1).saturating_sub(from);
                    span.saturating_sub(count_stored(connection, (from, through), budget, bytes)?)
                }
            };
            accounted = accounted.saturating_add(reclaimed);
        }
        match accounted.cmp(&head) {
            Ordering::Equal => Ok(()),
            Ordering::Less => Err(missing()),
            Ordering::Greater => Err(mismatch(format!(
                "stored_and_reclaimed={accounted} head_sequence={head}"
            ))),
        }
    }

    /// The rows read since the previous call that cannot be trusted.
    pub(super) fn take_unreadable(&mut self) -> Vec<UnreadableSegment> {
        std::mem::take(&mut self.unreadable)
    }

    /// Of how many of the segments that begin at or before `sequence` a row was read that cannot be
    /// trusted: a record missing there is not told from a lost one.
    pub(super) fn unreadable_through(&self, sequence: u64) -> u64 {
        self.unreadable
            .iter()
            .filter(|noted| noted.sequences().0 <= sequence)
            .count() as u64
    }
}

/// How many records `from..=through` have their row.
fn count_stored(
    connection: &Connection,
    (from, through): (u64, u64),
    budget: ReadBudget,
    bytes: &mut u64,
) -> GlobalLedgerResult<u64> {
    let range = [
        SqlValue::Integer(encode(from)),
        SqlValue::Integer(encode(through)),
    ];
    let rows = read_rows_bound(connection, COUNT_STORED, &range, budget, bytes, false)?;
    let count = match rows.first().map(Vec::as_slice) {
        Some([SqlValue::Integer(count)]) => u64::try_from(*count).ok(),
        _ => None,
    };
    count.ok_or_else(|| mismatch("stored=invalid".to_owned()))
}
