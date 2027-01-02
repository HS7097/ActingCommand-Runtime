// SPDX-License-Identifier: AGPL-3.0-only

//! Ledger holds (Workflow #285, since 0.12.206; `runtime-client` 56; `contracts/ledger-store.md`,
//! "Ledger holds"): what a person marked to be left where it is. A hold keeps one run, or everything
//! recorded from one time to another, of one application or of all. What removes by age (the frame
//! cleaner today, the ledger's reclamation later) asks every hold first and leaves what one covers.
//!
//! - The holds are the rows of the runtime fact [`crate::LEDGER_HOLDS_FACT_KEY`], one row a hold
//!   ([`LedgerHold::to_row`]), at most [`MAX_LEDGER_HOLDS`]. A range is stored as it was given, in
//!   time, and as the sequences the ledger had then; it is never spelled out run by run.
//! - Whether a hold covers something is [`LedgerHeld::covers`], and [`LedgerHeld::touches_run`] for a
//!   whole run: pure, and what the asker does not know counts as covered.
//! - A row that does not read whole is never dropped in silence and never stops the others: it holds as
//!   far as it reads ([`LedgerHolds::of_rows`]).

use crate::codes::SharedCode;
use crate::{
    FactScalar, InstanceId, MAX_RUNTIME_FACT_RECORD_ROWS, RunId, RuntimeContractError,
    RuntimeContractResult,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The most holds there are: the rows one runtime fact carries.
pub const MAX_LEDGER_HOLDS: usize = MAX_RUNTIME_FACT_RECORD_ROWS;
/// The most bytes of a hold's name (`[a-z0-9_.-]`).
pub const MAX_LEDGER_HOLD_NAME_BYTES: usize = 48;
/// The most characters of a hold's reason.
pub const MAX_LEDGER_HOLD_REASON_CHARS: usize = 200;
/// The most bytes of who made a hold.
pub const MAX_LEDGER_HOLD_MARKED_BY_BYTES: usize = 64;
/// The schema of an exported list of holds ([`LedgerHoldsFile`]).
pub const LEDGER_HOLDS_SCHEMA_VERSION: &str = "actingcommand.ledger-holds.v1";

// The members of a hold's row.
const NAME: &str = "name";
const KIND: &str = "kind";
const RUN_ID: &str = "run_id";
const INSTANCE_ID: &str = "instance_id";
const FROM_SEQUENCE: &str = "from_sequence";
const TO_SEQUENCE: &str = "to_sequence";
const FROM_UNIX_MS: &str = "from_unix_ms";
const TO_UNIX_MS: &str = "to_unix_ms";
const REASON: &str = "reason";
const MARKED_BY: &str = "marked_by";
const MARKED_AT_UNIX_MS: &str = "marked_at_unix_ms";
// The two words of `kind`.
const KIND_RUN: &str = "run";
const KIND_RANGE: &str = "range";

fn invalid() -> RuntimeContractError {
    RuntimeContractError::new(SharedCode::InvalidArguments)
}

/// Whether `name` may name a hold: 1 to [`MAX_LEDGER_HOLD_NAME_BYTES`] of `a-z`, `0-9`, `_`, `.` and
/// `-`.
pub fn ledger_hold_name_valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_LEDGER_HOLD_NAME_BYTES
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-')
        })
}

/// Why a hold was made, in the words of the person who made it: 1 to
/// [`MAX_LEDGER_HOLD_REASON_CHARS`] characters, none a control character, not blank. It is built only
/// through [`LedgerHoldReason::new`] or by decoding, and both check it; anything else is
/// `invalid_arguments`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct LedgerHoldReason(String);

impl LedgerHoldReason {
    pub fn new(words: impl Into<String>) -> RuntimeContractResult<Self> {
        let words = words.into();
        if words.trim().is_empty()
            || words.chars().count() > MAX_LEDGER_HOLD_REASON_CHARS
            || words.chars().any(char::is_control)
        {
            return Err(invalid());
        }
        Ok(Self(words))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for LedgerHoldReason {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let words = String::deserialize(deserializer)?;
        Self::new(words).map_err(|error| serde::de::Error::custom(error.code()))
    }
}

/// What a hold keeps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LedgerHeld {
    /// One run, whole.
    Run { run_id: RunId },
    /// Everything recorded from `from_unix_ms` to `to_unix_ms`, both included, of the application
    /// `instance_id`, or of every application without one. `from_sequence` and `to_sequence` are the
    /// ledger's records of that time as the Runtime found them when the hold was made, some records
    /// wider at both ends, since the times of neighbouring records may step back a little.
    Range {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance_id: Option<InstanceId>,
        from_sequence: u64,
        to_sequence: u64,
        from_unix_ms: u64,
        to_unix_ms: u64,
    },
}

/// Whether a range of the application `held` (none: every application) is a range of something of
/// `instance_id`; something of no known application is anybody's.
fn of_instance(held: Option<&InstanceId>, instance_id: Option<&InstanceId>) -> bool {
    match (held, instance_id) {
        (Some(held), Some(instance_id)) => held == instance_id,
        _ => true,
    }
}

impl LedgerHeld {
    /// Whether this keeps something recorded at `sequence`, at `at_unix_ms`, of the application
    /// `instance_id` and of the run `run_id`, each given as far as the asker knows it.
    ///
    /// - A run keeps what is of that run, and nothing else.
    /// - A range keeps what lies in it by its sequence or by its time, one of the two being enough, if
    ///   it is of the range's application, or of no application the asker can name, or the range names
    ///   none. Where neither the sequence nor the time is known, it counts as lying in it.
    pub fn covers(
        &self,
        sequence: Option<u64>,
        at_unix_ms: Option<u64>,
        instance_id: Option<&InstanceId>,
        run_id: Option<&RunId>,
    ) -> bool {
        match self {
            Self::Run { run_id: held } => run_id == Some(held),
            Self::Range {
                instance_id: held,
                from_sequence,
                to_sequence,
                from_unix_ms,
                to_unix_ms,
            } => {
                let unknown = sequence.is_none() && at_unix_ms.is_none();
                let by_sequence = sequence
                    .is_some_and(|sequence| (*from_sequence..=*to_sequence).contains(&sequence));
                let by_time =
                    at_unix_ms.is_some_and(|at| (*from_unix_ms..=*to_unix_ms).contains(&at));
                (unknown || by_sequence || by_time) && of_instance(held.as_ref(), instance_id)
            }
        }
    }

    /// Whether this keeps the whole of the run `run_id`, whose records lie from `first_sequence` to
    /// `last_sequence`, of the application `instance_id` as far as it is known: a range that holds any
    /// part of a run holds all of it.
    pub fn touches_run(
        &self,
        run_id: &RunId,
        first_sequence: u64,
        last_sequence: u64,
        instance_id: Option<&InstanceId>,
    ) -> bool {
        match self {
            Self::Run { run_id: held } => held == run_id,
            Self::Range {
                instance_id: held,
                from_sequence,
                to_sequence,
                ..
            } => {
                first_sequence <= *to_sequence
                    && *from_sequence <= last_sequence
                    && of_instance(held.as_ref(), instance_id)
            }
        }
    }

    /// Both ends of a range in their order, its first sequence 1 at least and its last one a number the
    /// fact's row can carry.
    fn is_valid(&self) -> bool {
        match self {
            Self::Run { .. } => true,
            Self::Range {
                from_sequence,
                to_sequence,
                from_unix_ms,
                to_unix_ms,
                ..
            } => {
                *from_sequence >= 1
                    && from_sequence <= to_sequence
                    && i64::try_from(*to_sequence).is_ok()
                    && from_unix_ms <= to_unix_ms
            }
        }
    }
}

/// One hold: its name, what it keeps, why, and who made it (the word of the entry the request came
/// through) and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHold {
    pub name: String,
    pub held: LedgerHeld,
    pub reason: LedgerHoldReason,
    pub marked_by: String,
    pub marked_at_unix_ms: u64,
}

type Row = BTreeMap<String, FactScalar>;

fn text<'a>(row: &'a Row, member: &str) -> Option<&'a str> {
    match row.get(member) {
        Some(FactScalar::String(value)) => Some(value),
        _ => None,
    }
}

fn sequence(row: &Row, member: &str) -> Option<u64> {
    match row.get(member) {
        Some(FactScalar::Integer(value)) => u64::try_from(*value).ok(),
        _ => None,
    }
}

fn time(row: &Row, member: &str) -> Option<u64> {
    match row.get(member) {
        Some(FactScalar::TimestampMs(value)) => Some(*value),
        _ => None,
    }
}

/// An identifier from its text, and back.
fn identifier<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.to_owned())).ok()
}

fn identifier_text<T: Serialize>(id: &T) -> Option<String> {
    match serde_json::to_value(id) {
        Ok(serde_json::Value::String(text)) => Some(text),
        _ => None,
    }
}

impl LedgerHold {
    /// The name, who made it and the range's ends; anything else is checked by its type.
    /// `invalid_arguments`.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        let marked_by = &self.marked_by;
        if ledger_hold_name_valid(&self.name)
            && !marked_by.is_empty()
            && marked_by.len() <= MAX_LEDGER_HOLD_MARKED_BY_BYTES
            && !marked_by.chars().any(char::is_control)
            && self.held.is_valid()
        {
            Ok(())
        } else {
            Err(invalid())
        }
    }

    /// The hold's row of the fact: `name`, `kind` (`run` or `range`), `run_id` of a run;
    /// `instance_id` when the range names one, `from_sequence`, `to_sequence`, `from_unix_ms` and
    /// `to_unix_ms` of a range; `reason`, `marked_by`, `marked_at_unix_ms`. A hold that
    /// [`Self::validate`] refuses has none (`invalid_arguments`).
    pub fn to_row(&self) -> RuntimeContractResult<BTreeMap<String, FactScalar>> {
        self.validate()?;
        let text = |value: &str| FactScalar::String(value.to_owned());
        let sequence = |value: u64| {
            i64::try_from(value)
                .map(FactScalar::Integer)
                .map_err(|_| invalid())
        };
        let mut row = BTreeMap::from([
            (NAME.to_owned(), text(&self.name)),
            (REASON.to_owned(), text(self.reason.as_str())),
            (MARKED_BY.to_owned(), text(&self.marked_by)),
            (
                MARKED_AT_UNIX_MS.to_owned(),
                FactScalar::TimestampMs(self.marked_at_unix_ms),
            ),
        ]);
        match &self.held {
            LedgerHeld::Run { run_id } => {
                row.insert(KIND.to_owned(), text(KIND_RUN));
                let run_id = identifier_text(run_id).ok_or_else(invalid)?;
                row.insert(RUN_ID.to_owned(), FactScalar::String(run_id));
            }
            LedgerHeld::Range {
                instance_id,
                from_sequence,
                to_sequence,
                from_unix_ms,
                to_unix_ms,
            } => {
                row.insert(KIND.to_owned(), text(KIND_RANGE));
                if let Some(instance_id) = instance_id {
                    let instance_id = identifier_text(instance_id).ok_or_else(invalid)?;
                    row.insert(INSTANCE_ID.to_owned(), FactScalar::String(instance_id));
                }
                row.insert(FROM_SEQUENCE.to_owned(), sequence(*from_sequence)?);
                row.insert(TO_SEQUENCE.to_owned(), sequence(*to_sequence)?);
                row.insert(
                    FROM_UNIX_MS.to_owned(),
                    FactScalar::TimestampMs(*from_unix_ms),
                );
                row.insert(TO_UNIX_MS.to_owned(), FactScalar::TimestampMs(*to_unix_ms));
            }
        }
        Ok(row)
    }

    /// The hold a row of the fact says; `None` for a row [`Self::to_row`] does not write, one with
    /// another member among them.
    pub fn of_row(row: &BTreeMap<String, FactScalar>) -> Option<Self> {
        let held = match text(row, KIND)? {
            KIND_RUN => LedgerHeld::Run {
                run_id: identifier(text(row, RUN_ID)?)?,
            },
            KIND_RANGE => LedgerHeld::Range {
                instance_id: match row.get(INSTANCE_ID) {
                    None => None,
                    Some(_) => Some(identifier(text(row, INSTANCE_ID)?)?),
                },
                from_sequence: sequence(row, FROM_SEQUENCE)?,
                to_sequence: sequence(row, TO_SEQUENCE)?,
                from_unix_ms: time(row, FROM_UNIX_MS)?,
                to_unix_ms: time(row, TO_UNIX_MS)?,
            },
            _ => return None,
        };
        let hold = Self {
            name: text(row, NAME)?.to_owned(),
            held,
            reason: LedgerHoldReason::new(text(row, REASON)?).ok()?,
            marked_by: text(row, MARKED_BY)?.to_owned(),
            marked_at_unix_ms: time(row, MARKED_AT_UNIX_MS)?,
        };
        (hold.to_row().ok().as_ref() == Some(row)).then_some(hold)
    }
}

/// The name a row of the fact carries, whether or not the rest of it reads.
pub fn ledger_hold_row_name(row: &BTreeMap<String, FactScalar>) -> Option<&str> {
    text(row, NAME)
}

/// What a row that does not read whole still keeps, what is missing of it counting as covered: the run
/// it names; else the range whose two sequences, or two times, both read, of the application it names
/// if that reads, of every application otherwise; `None` when it says neither a run nor a range.
fn as_far_as_it_reads(row: &Row) -> Option<LedgerHeld> {
    if let Some(run_id) = text(row, RUN_ID).and_then(identifier) {
        return Some(LedgerHeld::Run { run_id });
    }
    let sequences = sequence(row, FROM_SEQUENCE).zip(sequence(row, TO_SEQUENCE));
    let times = time(row, FROM_UNIX_MS).zip(time(row, TO_UNIX_MS));
    if sequences.is_none() && times.is_none() {
        return None;
    }
    // Two ends that hold nothing, for the pair that does not read.
    let nothing = (1, 0);
    let (from_sequence, to_sequence) = sequences.unwrap_or(nothing);
    let (from_unix_ms, to_unix_ms) = times.unwrap_or(nothing);
    Some(LedgerHeld::Range {
        instance_id: text(row, INSTANCE_ID).and_then(identifier),
        from_sequence,
        to_sequence,
        from_unix_ms,
        to_unix_ms,
    })
}

/// The holds as the fact's rows say them: those that read whole, and, of every other row, what it still
/// keeps ([`LedgerHolds::of_rows`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LedgerHolds {
    pub holds: Vec<LedgerHold>,
    /// The rows that do not read whole, each with what it keeps as far as it reads; `None` keeps
    /// nothing, and only the row's count says so.
    pub unread: Vec<Option<LedgerHeld>>,
}

impl LedgerHolds {
    /// The holds of the fact's `rows`. A row that does not read whole neither stops the others nor is
    /// lost: it keeps the run, or the range, it names as far as it reads, whatever is missing of it
    /// counting as covered, and is counted in `unread`.
    pub fn of_rows(rows: &[BTreeMap<String, FactScalar>]) -> Self {
        let mut read = Self::default();
        for row in rows {
            match LedgerHold::of_row(row) {
                Some(hold) => read.holds.push(hold),
                None => read.unread.push(as_far_as_it_reads(row)),
            }
        }
        read
    }

    fn held(&self) -> impl Iterator<Item = &LedgerHeld> {
        self.holds
            .iter()
            .map(|hold| &hold.held)
            .chain(self.unread.iter().flatten())
    }

    /// Whether nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.held().next().is_none()
    }

    /// Whether a range is among them: only a range asks for more of something than its run.
    pub fn has_range(&self) -> bool {
        self.held()
            .any(|held| matches!(held, LedgerHeld::Range { .. }))
    }

    /// Whether every one of `before` is among them, so that whatever `before` kept these keep too: holds
    /// were added to it at most, none let go.
    pub fn keep_all_of(&self, before: &Self) -> bool {
        before.held().all(|held| self.held().any(|now| now == held))
    }

    /// Whether a range names its application: only then does it matter whose something is.
    pub fn names_instance(&self) -> bool {
        self.held().any(|held| {
            matches!(
                held,
                LedgerHeld::Range {
                    instance_id: Some(_),
                    ..
                }
            )
        })
    }

    /// Whether one of them covers it ([`LedgerHeld::covers`]).
    pub fn covers(
        &self,
        sequence: Option<u64>,
        at_unix_ms: Option<u64>,
        instance_id: Option<&InstanceId>,
        run_id: Option<&RunId>,
    ) -> bool {
        self.held()
            .any(|held| held.covers(sequence, at_unix_ms, instance_id, run_id))
    }

    /// Whether one of them keeps the whole run ([`LedgerHeld::touches_run`]).
    pub fn touches_run(
        &self,
        run_id: &RunId,
        first_sequence: u64,
        last_sequence: u64,
        instance_id: Option<&InstanceId>,
    ) -> bool {
        self.held()
            .any(|held| held.touches_run(run_id, first_sequence, last_sequence, instance_id))
    }
}

/// Holds written to a file and read back (`ledger hold export`, `ledger hold import`), each as the
/// Runtime holds it; a copy of the ledger that lacks them is given them so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHoldsFile {
    pub schema_version: String,
    pub holds: Vec<LedgerHold>,
}

impl LedgerHoldsFile {
    pub fn new(holds: Vec<LedgerHold>) -> Self {
        Self {
            schema_version: LEDGER_HOLDS_SCHEMA_VERSION.to_owned(),
            holds,
        }
    }

    /// Its schema, and its holds as an import takes them ([`LedgerHoldAction::validate`]).
    pub fn validate(&self) -> RuntimeContractResult<()> {
        if self.schema_version != LEDGER_HOLDS_SCHEMA_VERSION {
            return Err(invalid());
        }
        validate_import(&self.holds)
    }
}

/// At most [`MAX_LEDGER_HOLDS`] holds, each valid, no name twice.
fn validate_import(holds: &[LedgerHold]) -> RuntimeContractResult<()> {
    if holds.len() > MAX_LEDGER_HOLDS {
        return Err(invalid());
    }
    let mut names = BTreeSet::new();
    for hold in holds {
        hold.validate()?;
        if !names.insert(hold.name.as_str()) {
            return Err(invalid());
        }
    }
    Ok(())
}

/// What a new hold is to keep, as a person names it; the Runtime finds the range's sequences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LedgerHoldTarget {
    /// One run the ledger has a record of.
    Run { run_id: RunId },
    /// From one time to another, both included and neither later than now, of the application
    /// `instance_alias`, or of every application without one.
    Range {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        instance_alias: Option<String>,
        from_unix_ms: u64,
        to_unix_ms: u64,
    },
}

/// What a `LedgerHold` asks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum LedgerHoldAction {
    /// Makes one hold, under a name no hold has.
    Add {
        name: String,
        target: LedgerHoldTarget,
        reason: LedgerHoldReason,
    },
    /// Lets one go: what it kept goes by its age again.
    Release { name: String },
    /// Takes in exported holds, all of them or none. One that is there already with the same contents
    /// changes nothing; one of another content under a name in use refuses them all.
    Import { holds: Vec<LedgerHold> },
}

impl LedgerHoldAction {
    /// The application a new range names.
    pub fn instance_alias(&self) -> Option<&str> {
        match self {
            Self::Add {
                target: LedgerHoldTarget::Range { instance_alias, .. },
                ..
            } => instance_alias.as_deref(),
            _ => None,
        }
    }

    /// The names, a range's two times in their order, and an import's holds: at most
    /// [`MAX_LEDGER_HOLDS`], each valid, no name twice. `invalid_arguments`. What only the Runtime
    /// knows (the names in use, the run, the clock) is the host's.
    pub fn validate(&self) -> RuntimeContractResult<()> {
        match self {
            Self::Add { name, target, .. } => {
                let ordered = match target {
                    LedgerHoldTarget::Run { .. } => true,
                    LedgerHoldTarget::Range {
                        from_unix_ms,
                        to_unix_ms,
                        ..
                    } => from_unix_ms <= to_unix_ms,
                };
                if ordered && ledger_hold_name_valid(name) {
                    Ok(())
                } else {
                    Err(invalid())
                }
            }
            Self::Release { name } if ledger_hold_name_valid(name) => Ok(()),
            Self::Release { .. } => Err(invalid()),
            Self::Import { holds } => validate_import(holds),
        }
    }
}

/// What a `LedgerHold` answers (`RuntimeResult::LedgerHoldChanged`): the holds it made, let go or took
/// in, and how many there are now. None of them: every hold of the import was there already, and
/// nothing was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHoldChange {
    pub holds: Vec<LedgerHold>,
    /// The holds of an import that were there already.
    pub unchanged: u32,
    pub total: u32,
    pub limit: u32,
}

/// One hold as a `LedgerHoldView` answers it, with the alias its application has now; none for a hold
/// that names no application, or one the Runtime does not hold any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHoldRow {
    pub hold: LedgerHold,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance_alias: Option<String>,
}

/// What a `LedgerHoldView` answers (`RuntimeResult::LedgerHoldsRead`): every hold that reads, in the
/// order they were made, how many files they keep, and how many rows do not read whole. Those hold as
/// far as they read, and a release of their name lets them go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerHoldView {
    pub holds: Vec<LedgerHoldRow>,
    /// How many files past their age (frames, kept frames and diagnostics) the holds together keep from
    /// being removed, as the frame cleaner has found them since this start: 0 before its first pass.
    pub held_files: u64,
    pub unread_rows: u32,
    /// The names of the rows that do not read whole, of those that carry one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread_names: Vec<String>,
    pub limit: u32,
}

#[cfg(test)]
mod tests;
