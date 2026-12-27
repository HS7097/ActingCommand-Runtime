// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #522 BOOK-B1 (the owner's plan for v1.0.0: book what a run that succeeded gained and
//! spent, so that fewer readings are needed; the coordinator's rulings of 12-20;
//! `contracts/instance-fact-store.md`, "Resource book facts"): the format of an instance's resource
//! book, the instance store record `session.book` that only the Runtime writes.
//!
//! The book never writes a reading's own record. Per booked key it holds the real reading it rests
//! on (its base), what the key regenerated since as far as it was booked, the sums of the gains and
//! of the losses the runs booked since, apart, how many runs booked, the first and the latest of
//! them, the booked value, when it was set, and the row's state. One `record_list`: a header row
//! first, then one row per key, in key order:
//!
//! - `{row: "header", schema_version: "actingcommand.resource-book.v2", instance}`;
//! - `{row: "key", fact_key, state, base_event, base_value, base_observed_at, regenerated, gains,
//!   losses, value, runs, as_of}`, with `first_run` and `last_run` on a row that booked at least one
//!   run, and `end_reason`, with `end_by` when it names what did it, on an `ended` or `held` row.
//!
//! The version is the header's, and a row holds exactly its version's members. Version 2 (Workflow
//! #522 BOOK-B4b-1) is the one written; a version 1 record is still read, its rows as ones that
//! booked nothing regenerated (version 1 has no `regenerated`). A record that cannot be read whole
//! (another version, a member missing, unknown or of another type, members that contradict each
//! other, two rows of one key) is unreadable as a whole ([`ResourceBookDefect`]): no row of it is
//! taken. No declared number (an amount, a bound on runs) is stored: a row holds only what was
//! booked.

use super::{FactContent, FactScalar, FactValue, is_list_reading_key, validate_fact_key};
use std::collections::BTreeMap;

/// The `schema_version` of a book as it is written, version 2, in its header row.
pub const RESOURCE_BOOK_SCHEMA_VERSION: &str = "actingcommand.resource-book.v2";
/// Workflow #522 BOOK-B4b-1: the `schema_version` of a version 1 book, which is still read.
const SCHEMA_VERSION_1: &str = "actingcommand.resource-book.v1";
/// The `source_detector` of a book's record.
pub const RESOURCE_BOOK_DETECTOR: &str = "runtime.resource-book";
/// The prefix of a book record's `source_snapshot_id`, `resource_book:<write>:<subject>`
/// ([`resource_book_snapshot_id`]).
pub const RESOURCE_BOOK_SNAPSHOT_PREFIX: &str = "resource_book:";
/// The most key rows one book holds: the format's bound, as a run-duration record's 256 rows, a
/// contract constant and not a setting.
pub const MAX_RESOURCE_BOOK_KEYS: usize = 256;

const ROW: &str = "row";
const ROW_HEADER: &str = "header";
const ROW_KEY: &str = "key";
const SCHEMA_VERSION: &str = "schema_version";
const INSTANCE: &str = "instance";
const FACT_KEY: &str = "fact_key";
const STATE: &str = "state";
const BASE_EVENT: &str = "base_event";
const BASE_VALUE: &str = "base_value";
const BASE_OBSERVED_AT: &str = "base_observed_at";
const REGENERATED: &str = "regenerated";
const GAINS: &str = "gains";
const LOSSES: &str = "losses";
const VALUE: &str = "value";
const RUNS: &str = "runs";
const FIRST_RUN: &str = "first_run";
const LAST_RUN: &str = "last_run";
const AS_OF: &str = "as_of";
const END_REASON: &str = "end_reason";
const END_BY: &str = "end_by";

/// The members of a header row, of either version.
const HEADER_MEMBERS: [&str; 3] = [ROW, SCHEMA_VERSION, INSTANCE];
/// The members a key row may hold in both versions; a version 2 row holds `regenerated` besides.
const KEY_MEMBERS: [&str; 15] = [
    ROW,
    FACT_KEY,
    STATE,
    BASE_EVENT,
    BASE_VALUE,
    BASE_OBSERVED_AT,
    GAINS,
    LOSSES,
    VALUE,
    RUNS,
    FIRST_RUN,
    LAST_RUN,
    AS_OF,
    END_REASON,
    END_BY,
];

crate::outcome_vocabulary! {
    /// Workflow #522 BOOK-B1: why a stored resource book cannot be read whole, or a row cannot be
    /// written into one (vocabulary `resource_book_problem`; `resource_book_record_unreadable`
    /// carries it).
    pub enum ResourceBookProblem: "resource_book_problem" {
        /// The record holds no inline `record_list`: another value, or an artifact.
        NotRecordList => "not_record_list",
        /// The record's first row is no header row, or it holds no row.
        HeaderMissing => "header_missing",
        /// The header names a `schema_version` that is not one this build reads.
        VersionUnknown => "version_unknown",
        /// The header names another instance than the one whose record it is.
        InstanceMismatch => "instance_mismatch",
        /// A row after the header is no key row.
        RowUnknown => "row_unknown",
        /// A row lacks a member its kind holds.
        MemberMissing => "member_missing",
        /// A row holds a member its kind does not have.
        MemberUnknown => "member_unknown",
        /// A member holds another type of value than its own.
        MemberTypeWrong => "member_type_wrong",
        /// A member holds a value of its type outside its range: an unknown word, a negative
        /// integer, an empty or overlong text, a key that cannot be booked.
        MemberValueInvalid => "member_value_invalid",
        /// A row's members contradict each other.
        RowInconsistent => "row_inconsistent",
        /// Two rows name one key.
        KeyDuplicate => "key_duplicate",
        /// More key rows than the format's bound.
        KeysExceeded => "keys_exceeded",
    }
}

/// The state of one key's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceBookState {
    /// The row books on its base: its value is the key's booked value.
    InForce,
    /// The row stopped booking (`end_reason` says why).
    Ended,
    /// The row holds booking back on its base (`end_reason` says why) until a newer reading.
    Held,
}

impl ResourceBookState {
    /// Every state, in declaration order.
    pub const ALL: [Self; 3] = [Self::InForce, Self::Ended, Self::Held];

    /// The state's word in a row.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InForce => "in_force",
            Self::Ended => "ended",
            Self::Held => "held",
        }
    }

    /// The state a row's word names; `None` for any other word.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == word)
    }
}

/// Why a row stopped (`ended`) or holds booking back (`held`): a row's `end_reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceBookEndReason {
    /// A run that may have changed the key booked nothing on it.
    RunUnbooked,
    /// Booking a run would have taken the booked value out of range at one of its steps: below
    /// zero, or past the largest integer (Workflow #522 BOOK-B2, the coordinator's rulings of 12-20,
    /// ruling 4: one word for either side).
    Underflow,
    /// A run would have booked past the declared number of runs on one base.
    MaxRuns,
    /// A real reading of the key did not match the booked value.
    Drift,
    /// A person took the instance over.
    Takeover,
    /// A client's own input on the instance, outside a run.
    OutsideInput,
    /// The Runtime started.
    Restart,
    /// Workflow #522 BOOK-B4b-1: a run that books the key succeeded, and how many turns it made
    /// cannot be counted.
    TurnsUncounted,
}

impl ResourceBookEndReason {
    /// Every reason, in declaration order.
    pub const ALL: [Self; 8] = [
        Self::RunUnbooked,
        Self::Underflow,
        Self::MaxRuns,
        Self::Drift,
        Self::Takeover,
        Self::OutsideInput,
        Self::Restart,
        Self::TurnsUncounted,
    ];

    /// The reason's word in a row.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RunUnbooked => "run_unbooked",
            Self::Underflow => "underflow",
            Self::MaxRuns => "max_runs",
            Self::Drift => "drift",
            Self::Takeover => "takeover",
            Self::OutsideInput => "outside_input",
            Self::Restart => "restart",
            Self::TurnsUncounted => "turns_uncounted",
        }
    }

    /// The reason a row's word names; `None` for any other word.
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.as_str() == word)
    }
}

/// How a row stopped or holds booking back: why, and what did it when that is named (a run, a
/// request or a reading's event, as its identifier's text): `end_reason` and `end_by`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBookRowEnd {
    pub reason: ResourceBookEndReason,
    pub by: Option<String>,
}

/// One booked key's row: every member but `row` and `fact_key`, which is the book's key of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBookRow {
    pub state: ResourceBookState,
    /// The `fact.published` event of the record the row rests on, its identifier's text: the real
    /// reading it opened on, or (Workflow #522 BOOK-B2) the latest adjustment write of the key whose
    /// change the row booked, or (BOOK-B4a-1) on a stopped row the latest one that replaced the
    /// record it rested on; `base_value` and `base_observed_at_unix_ms` stay the reading's.
    pub base_event: String,
    /// What that reading read, 0 or more.
    pub base_value: i64,
    /// When that reading was observed.
    pub base_observed_at_unix_ms: u64,
    /// Workflow #522 BOOK-B4b-1: what the key regenerated since that reading, as far as it was
    /// booked, 0 or more: the whole periods between two bookings (BOOK-B4b-2), 0 for a key that does
    /// not regenerate by one rule of the instance's own.
    pub regenerated: i64,
    /// The sum of the gains booked on the base, 0 or more.
    pub gains: i64,
    /// The sum of the losses booked on the base, 0 or more, apart from the gains.
    pub losses: i64,
    /// The booked value, `base_value + regenerated + gains - losses`, 0 or more.
    pub value: i64,
    /// How many runs booked on the base.
    pub runs: u32,
    /// The first run that booked on the base, its identifier's text; present exactly when `runs`
    /// is 1 or more.
    pub first_run: Option<String>,
    /// The latest run that booked on the base, its identifier's text; present exactly when
    /// `runs` is 1 or more.
    pub last_run: Option<String>,
    /// When the value was last set, on the Runtime clock.
    pub as_of_unix_ms: u64,
    /// Why and by what the row stopped or holds booking back: present exactly on an `ended` or a
    /// `held` row.
    pub end: Option<ResourceBookRowEnd>,
}

/// Why a stored book cannot be read whole, or a row cannot be written into a book: the problem
/// and, where it names them, the member at fault, the row's key and the version the header
/// declares. Each text is kept only when it fits the outcome value it is reported as (`member`
/// and `schema_version` names, `fact_key` a token), so a stored text of another form is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceBookDefect {
    pub problem: ResourceBookProblem,
    pub member: Option<String>,
    pub fact_key: Option<String>,
    pub schema_version: Option<String>,
}

impl ResourceBookDefect {
    fn of(problem: ResourceBookProblem) -> Self {
        Self {
            problem,
            member: None,
            fact_key: None,
            schema_version: None,
        }
    }

    fn with_member(mut self, member: &str) -> Self {
        self.member = outcome_name(member);
        self
    }

    fn with_fact_key(mut self, fact_key: &str) -> Self {
        self.fact_key = outcome_token(fact_key);
        self
    }

    fn with_schema_version(mut self, schema_version: &str) -> Self {
        self.schema_version = outcome_name(schema_version);
        self
    }
}

/// One instance's book: its rows by key, in key order. Every row it holds is one the format
/// holds, so its record ([`ResourceBook::value`]) always reads back as the same book.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceBook {
    rows: BTreeMap<String, ResourceBookRow>,
}

impl ResourceBook {
    /// The book a stored record's content holds, the record of the instance `instance`: an
    /// artifact holds none it can read.
    pub fn read_content(content: &FactContent, instance: &str) -> Result<Self, ResourceBookDefect> {
        match content {
            FactContent::Inline { value } => Self::read(value, instance),
            FactContent::Artifact { .. } => {
                Err(ResourceBookDefect::of(ResourceBookProblem::NotRecordList))
            }
        }
    }

    /// The book a stored value holds, the record of the instance `instance`. Either every row is
    /// read or none is: the first problem met is the answer.
    pub fn read(value: &FactValue, instance: &str) -> Result<Self, ResourceBookDefect> {
        let FactValue::RecordList(rows) = value else {
            return Err(ResourceBookDefect::of(ResourceBookProblem::NotRecordList));
        };
        let Some((header, rows)) = rows.split_first() else {
            return Err(ResourceBookDefect::of(ResourceBookProblem::HeaderMissing));
        };
        let version = read_header(header, instance)?;
        let mut book = Self::default();
        for row in rows {
            let (fact_key, read) = read_key_row(row, version)?;
            if book.rows.contains_key(&fact_key) {
                return Err(ResourceBookDefect::of(ResourceBookProblem::KeyDuplicate)
                    .with_fact_key(&fact_key));
            }
            if book.rows.len() == MAX_RESOURCE_BOOK_KEYS {
                return Err(ResourceBookDefect::of(ResourceBookProblem::KeysExceeded)
                    .with_fact_key(&fact_key));
            }
            book.rows.insert(fact_key, read);
        }
        Ok(book)
    }

    /// The row of `fact_key`, if the book holds one.
    pub fn row(&self, fact_key: &str) -> Option<&ResourceBookRow> {
        self.rows.get(fact_key)
    }

    /// Every row with its key, in key order.
    pub fn rows(&self) -> impl Iterator<Item = (&str, &ResourceBookRow)> {
        self.rows
            .iter()
            .map(|(fact_key, row)| (fact_key.as_str(), row))
    }

    /// How many keys the book holds.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether the book holds no key.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Sets the row of `fact_key`, a new one or in place of the one it holds. A key that cannot be
    /// booked, a row the format does not hold, and a new key past [`MAX_RESOURCE_BOOK_KEYS`] are
    /// refused and nothing changes.
    pub fn set_row(
        &mut self,
        fact_key: &str,
        row: ResourceBookRow,
    ) -> Result<(), ResourceBookDefect> {
        if !bookable_fact_key(fact_key) {
            return Err(
                ResourceBookDefect::of(ResourceBookProblem::MemberValueInvalid)
                    .with_member(FACT_KEY)
                    .with_fact_key(fact_key),
            );
        }
        check_row(&row).map_err(|defect| defect.with_fact_key(fact_key))?;
        if !self.rows.contains_key(fact_key) && self.rows.len() == MAX_RESOURCE_BOOK_KEYS {
            return Err(
                ResourceBookDefect::of(ResourceBookProblem::KeysExceeded).with_fact_key(fact_key)
            );
        }
        self.rows.insert(fact_key.to_owned(), row);
        Ok(())
    }

    /// The book's record value for the instance `instance`: the header row, then one row per key
    /// in key order.
    pub fn value(&self, instance: &str) -> FactValue {
        let mut rows = Vec::with_capacity(self.rows.len() + 1);
        rows.push(BTreeMap::from([
            (ROW.to_owned(), FactScalar::String(ROW_HEADER.to_owned())),
            (
                SCHEMA_VERSION.to_owned(),
                FactScalar::String(RESOURCE_BOOK_SCHEMA_VERSION.to_owned()),
            ),
            (INSTANCE.to_owned(), FactScalar::String(instance.to_owned())),
        ]));
        rows.extend(
            self.rows
                .iter()
                .map(|(fact_key, row)| key_row(fact_key, row)),
        );
        FactValue::RecordList(rows)
    }
}

/// What one write of a book is: the first part of its record's `source_snapshot_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResourceBookWrite {
    /// A run booked on it.
    Booked,
    /// Workflow #522 BOOK-B4b, the chain's head: a run that only hands a key on to the steps after it
    /// opened its row, and booked nothing on it.
    Opened,
    /// A row stopped or holds booking back, for this reason.
    Stopped(ResourceBookEndReason),
}

impl ResourceBookWrite {
    /// The write's word: `booked`, `opened`, or the reason's word.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Booked => "booked",
            Self::Opened => "opened",
            Self::Stopped(reason) => reason.as_str(),
        }
    }
}

/// The `source_snapshot_id` of one write of a book, `resource_book:<write>:<subject>`: what the
/// write is and what made it (a run, a request or a reading's event, as its identifier's text).
/// Each write names its own: the store refuses one snapshot id that names two records.
pub fn resource_book_snapshot_id(write: ResourceBookWrite, subject: &str) -> String {
    format!(
        "{RESOURCE_BOOK_SNAPSHOT_PREFIX}{}:{subject}",
        write.as_str()
    )
}

type Row = BTreeMap<String, FactScalar>;

/// The defect of `problem` at `member`.
fn flaw(problem: ResourceBookProblem, member: &str) -> ResourceBookDefect {
    ResourceBookDefect::of(problem).with_member(member)
}

/// A key the book may book: a reading key (`resource.` or `inventory.`), never under
/// `inventory.list.`, and a valid instance fact key.
fn bookable_fact_key(fact_key: &str) -> bool {
    (fact_key.starts_with("resource.") || fact_key.starts_with("inventory."))
        && !is_list_reading_key(fact_key)
        && validate_fact_key(fact_key).is_ok()
}

/// Workflow #522 BOOK-B4b-1: the version a stored book's header names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BookVersion {
    One,
    Two,
}

/// The header row: a version this build reads, exactly its members, the record's own instance.
/// The version is read first, so a later version's header is that version's, whatever members it
/// holds.
fn read_header(row: &Row, instance: &str) -> Result<BookVersion, ResourceBookDefect> {
    if !matches!(row.get(ROW), Some(FactScalar::String(kind)) if kind == ROW_HEADER) {
        return Err(ResourceBookDefect::of(ResourceBookProblem::HeaderMissing));
    }
    let version = match member_text(row, SCHEMA_VERSION)? {
        RESOURCE_BOOK_SCHEMA_VERSION => BookVersion::Two,
        SCHEMA_VERSION_1 => BookVersion::One,
        other => {
            return Err(ResourceBookDefect::of(ResourceBookProblem::VersionUnknown)
                .with_schema_version(other));
        }
    };
    unknown_member(row, &HEADER_MEMBERS)?;
    if member_text(row, INSTANCE)? != instance {
        return Err(flaw(ResourceBookProblem::InstanceMismatch, INSTANCE));
    }
    Ok(version)
}

/// One key row of a book of `version` and its key; a defect of its members names the key when it
/// could be read.
fn read_key_row(
    row: &Row,
    version: BookVersion,
) -> Result<(String, ResourceBookRow), ResourceBookDefect> {
    match row.get(ROW) {
        Some(FactScalar::String(kind)) if kind == ROW_KEY => {}
        Some(FactScalar::String(_)) => {
            return Err(ResourceBookDefect::of(ResourceBookProblem::RowUnknown));
        }
        Some(_) => return Err(flaw(ResourceBookProblem::MemberTypeWrong, ROW)),
        None => return Err(flaw(ResourceBookProblem::MemberMissing, ROW)),
    }
    let fact_key = member_text(row, FACT_KEY)?.to_owned();
    if !bookable_fact_key(&fact_key) {
        return Err(
            flaw(ResourceBookProblem::MemberValueInvalid, FACT_KEY).with_fact_key(&fact_key)
        );
    }
    let read = read_row_members(row, version).map_err(|defect| defect.with_fact_key(&fact_key))?;
    Ok((fact_key, read))
}

/// A key row's members but `row` and `fact_key`, checked whole as a written row is. A version 1 row
/// has no `regenerated` and is read as one that booked none.
fn read_row_members(
    row: &Row,
    version: BookVersion,
) -> Result<ResourceBookRow, ResourceBookDefect> {
    let regenerated = match version {
        BookVersion::One => {
            unknown_member(row, &KEY_MEMBERS)?;
            0
        }
        BookVersion::Two => {
            let mut members = KEY_MEMBERS.to_vec();
            members.push(REGENERATED);
            unknown_member(row, &members)?;
            member_count(row, REGENERATED)?
        }
    };
    let state = member_text(row, STATE)?;
    let state = ResourceBookState::from_word(state)
        .ok_or_else(|| flaw(ResourceBookProblem::MemberValueInvalid, STATE))?;
    let runs = u32::try_from(member_count(row, RUNS)?)
        .map_err(|_| flaw(ResourceBookProblem::MemberValueInvalid, RUNS))?;
    let end = match member_optional_text(row, END_REASON)? {
        Some(word) => Some(ResourceBookRowEnd {
            reason: ResourceBookEndReason::from_word(word)
                .ok_or_else(|| flaw(ResourceBookProblem::MemberValueInvalid, END_REASON))?,
            by: member_optional_text(row, END_BY)?.map(str::to_owned),
        }),
        None if row.contains_key(END_BY) => {
            return Err(flaw(ResourceBookProblem::RowInconsistent, END_BY));
        }
        None => None,
    };
    let read = ResourceBookRow {
        state,
        base_event: member_text(row, BASE_EVENT)?.to_owned(),
        base_value: member_count(row, BASE_VALUE)?,
        base_observed_at_unix_ms: member_time(row, BASE_OBSERVED_AT)?,
        regenerated,
        gains: member_count(row, GAINS)?,
        losses: member_count(row, LOSSES)?,
        value: member_count(row, VALUE)?,
        runs,
        first_run: member_optional_text(row, FIRST_RUN)?.map(str::to_owned),
        last_run: member_optional_text(row, LAST_RUN)?.map(str::to_owned),
        as_of_unix_ms: member_time(row, AS_OF)?,
        end,
    };
    check_row(&read)?;
    Ok(read)
}

/// The rules of a row the format holds, for a row read and a row written alike: its texts are
/// not empty and fit a fact's text, its integers are 0 or more, `value` is
/// `base_value + regenerated + gains - losses`, `first_run` and `last_run` are there exactly when `runs` is 1
/// or more, and an end exactly on an `ended` or `held` row.
fn check_row(row: &ResourceBookRow) -> Result<(), ResourceBookDefect> {
    let texts = [
        (BASE_EVENT, Some(row.base_event.as_str())),
        (FIRST_RUN, row.first_run.as_deref()),
        (LAST_RUN, row.last_run.as_deref()),
        (END_BY, row.end.as_ref().and_then(|end| end.by.as_deref())),
    ];
    for (member, text) in texts {
        if text.is_some_and(|text| {
            text.is_empty() || super::validate_text(text, "fact_field_value").is_err()
        }) {
            return Err(flaw(ResourceBookProblem::MemberValueInvalid, member));
        }
    }
    let integers = [
        (BASE_VALUE, row.base_value),
        (REGENERATED, row.regenerated),
        (GAINS, row.gains),
        (LOSSES, row.losses),
        (VALUE, row.value),
    ];
    for (member, integer) in integers {
        if integer < 0 {
            return Err(flaw(ResourceBookProblem::MemberValueInvalid, member));
        }
    }
    let booked = i128::from(row.base_value) + i128::from(row.regenerated) + i128::from(row.gains)
        - i128::from(row.losses);
    if booked != i128::from(row.value) {
        return Err(flaw(ResourceBookProblem::RowInconsistent, VALUE));
    }
    if (row.runs > 0) != row.first_run.is_some() {
        return Err(flaw(ResourceBookProblem::RowInconsistent, FIRST_RUN));
    }
    if (row.runs > 0) != row.last_run.is_some() {
        return Err(flaw(ResourceBookProblem::RowInconsistent, LAST_RUN));
    }
    if (row.state == ResourceBookState::InForce) == row.end.is_some() {
        return Err(flaw(ResourceBookProblem::RowInconsistent, END_REASON));
    }
    Ok(())
}

/// The first member of `row` that is none of `members`.
fn unknown_member(row: &Row, members: &[&str]) -> Result<(), ResourceBookDefect> {
    match row
        .keys()
        .find(|member| !members.contains(&member.as_str()))
    {
        Some(member) => Err(flaw(ResourceBookProblem::MemberUnknown, member)),
        None => Ok(()),
    }
}

/// The member `member` of `row`, which must be there.
fn member_value<'a>(row: &'a Row, member: &str) -> Result<&'a FactScalar, ResourceBookDefect> {
    row.get(member)
        .ok_or_else(|| flaw(ResourceBookProblem::MemberMissing, member))
}

/// A text member that must be there.
fn member_text<'a>(row: &'a Row, member: &str) -> Result<&'a str, ResourceBookDefect> {
    match member_value(row, member)? {
        FactScalar::String(text) => Ok(text),
        _ => Err(flaw(ResourceBookProblem::MemberTypeWrong, member)),
    }
}

/// A text member that may be absent.
fn member_optional_text<'a>(
    row: &'a Row,
    member: &str,
) -> Result<Option<&'a str>, ResourceBookDefect> {
    if row.contains_key(member) {
        member_text(row, member).map(Some)
    } else {
        Ok(None)
    }
}

/// An integer member that must be there, 0 or more.
fn member_count(row: &Row, member: &str) -> Result<i64, ResourceBookDefect> {
    match member_value(row, member)? {
        FactScalar::Integer(count) if *count >= 0 => Ok(*count),
        FactScalar::Integer(_) => Err(flaw(ResourceBookProblem::MemberValueInvalid, member)),
        _ => Err(flaw(ResourceBookProblem::MemberTypeWrong, member)),
    }
}

/// A timestamp member that must be there.
fn member_time(row: &Row, member: &str) -> Result<u64, ResourceBookDefect> {
    match member_value(row, member)? {
        FactScalar::TimestampMs(at) => Ok(*at),
        _ => Err(flaw(ResourceBookProblem::MemberTypeWrong, member)),
    }
}

/// One key row of the record.
fn key_row(fact_key: &str, row: &ResourceBookRow) -> Row {
    let mut members = BTreeMap::from([
        (ROW.to_owned(), FactScalar::String(ROW_KEY.to_owned())),
        (FACT_KEY.to_owned(), FactScalar::String(fact_key.to_owned())),
        (
            STATE.to_owned(),
            FactScalar::String(row.state.as_str().to_owned()),
        ),
        (
            BASE_EVENT.to_owned(),
            FactScalar::String(row.base_event.clone()),
        ),
        (BASE_VALUE.to_owned(), FactScalar::Integer(row.base_value)),
        (
            BASE_OBSERVED_AT.to_owned(),
            FactScalar::TimestampMs(row.base_observed_at_unix_ms),
        ),
        (REGENERATED.to_owned(), FactScalar::Integer(row.regenerated)),
        (GAINS.to_owned(), FactScalar::Integer(row.gains)),
        (LOSSES.to_owned(), FactScalar::Integer(row.losses)),
        (VALUE.to_owned(), FactScalar::Integer(row.value)),
        (RUNS.to_owned(), FactScalar::Integer(i64::from(row.runs))),
        (AS_OF.to_owned(), FactScalar::TimestampMs(row.as_of_unix_ms)),
    ]);
    for (member, run) in [(FIRST_RUN, &row.first_run), (LAST_RUN, &row.last_run)] {
        if let Some(run) = run {
            members.insert(member.to_owned(), FactScalar::String(run.clone()));
        }
    }
    if let Some(end) = &row.end {
        members.insert(
            END_REASON.to_owned(),
            FactScalar::String(end.reason.as_str().to_owned()),
        );
        if let Some(by) = &end.by {
            members.insert(END_BY.to_owned(), FactScalar::String(by.clone()));
        }
    }
    members
}

/// `text` when an outcome value of the kind `name` takes it (at most 256 bytes, no control
/// character).
fn outcome_name(text: &str) -> Option<String> {
    (text.len() <= crate::outcome::NAME_MAX_BYTES && !text.chars().any(char::is_control))
        .then(|| text.to_owned())
}

/// `text` when an outcome value of the kind `token` takes it (1 to 256 bytes of lowercase ASCII
/// letters, digits, `_`, `.`, `:` and `-`).
fn outcome_token(text: &str) -> Option<String> {
    (!text.is_empty()
        && text.len() <= crate::outcome::NAME_MAX_BYTES
        && text.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'.' | b':' | b'-')
        }))
    .then(|| text.to_owned())
}
