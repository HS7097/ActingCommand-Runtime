// SPDX-License-Identifier: AGPL-3.0-only

//! Workflow #482 6a (`contracts/resource-readings.md`, "What the Lab shows of a miss";
//! `contracts/standard-pack-trial.md`, "The end"): the readings an ended run left unresolved, as
//! `run show` and `standard-pack trial` answer them. A reading mark or a list that gave no
//! reading is no failure of its run: the Host writes it at once as one task diagnostic row, an
//! `error` row whose outcome is the warning `contained_task_resource_reading_unresolved`, and the
//! run settles as it would without it. Those rows live in the run's task diagnostic stream alone,
//! so they are read where the Lab reads that stream already: the stream's `artifact.verified` among
//! the run's own records, found as `run evidence` finds its `overlay`
//! ([`run_evidence::is_task_stream`]), then the stream itself, whole and verified, through
//! `ReadMaterial` ([`material::read_whole`]), at most as large as `report export` reads one
//! ([`report::MAX_STREAM_BYTES`]).
//!
//! Read only, shown only: nothing here changes how the run ended, counts a failure or writes
//! anything. Each row says the step the run was in when it wrote the row (`step_index`, from the
//! stream's `step_started` row of the row's step action; absent for a row written outside a
//! step) and the warning's own values: `reading_id`, `fact_key`, `reading_problem` and, for a
//! list, `count` (and `frame_indices` where the kernel gives them). An answer carries them as
//! [`MEMBER`] only when there is one; a stream that could not be read, or a line of it that names
//! one of these rows and is no JSON record, is [`UNREAD_MEMBER`] with the read's own outcome, never
//! an empty list. Without either the answer is the one it was before, byte for byte.
//!
//! Workflow #482 K1-V: the same read lists what the run's steps passed over, from the stream's
//! `info` rows of a step that declares `others: pass_over`: a `read_list` step's
//! `contained_task_resource_reading_passed_over` and a select step's `selection_passed_over`. Each
//! such row whose `count` is not 0 is one row of [`PASSED_OVER_MEMBER`]: its `step_index` as
//! above, its `step_kind` ([`PassedOverBy::word`]: `list` or `select`), then the note's values
//! (`reading_id` and `fact_key`, or `pack_operation_id`; `count`; `passed_over_positions`, and a
//! select step's `passed_over_slots`, as the row holds them). A note that passed over nothing is
//! not listed. A stream that could not be read, or a line of it that names a step's start or such
//! a note and is no JSON record, is [`PASSED_OVER_UNREAD_MEMBER`], as [`UNREAD_MEMBER`] is for the
//! misses. Without either the answer is the one it was before, byte for byte.

use crate::cli_line;
use crate::codes::{ActingctlCode, ArgumentProblem};
use crate::material::{self, Material};
use crate::{report, run_evidence};
use actingcommand_contract::outcome::{Detail, Outcome};
use actingcommand_contract::{
    EventQuery, EventType, LedgerEventPosition, ProjectionProfile, RequestId,
};
use actingcommand_runtime_client::{ContainedRunStatus, RuntimeClient};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};

/// The member of an answer that lists the run's unresolved readings.
pub const MEMBER: &str = "unresolved_readings";
/// The member of an answer whose run's stream, or a part of it, could not be read: the read's
/// outcome.
pub const UNREAD_MEMBER: &str = "unresolved_readings_unread";
/// Workflow #482 K1-V: the member of an answer that lists what the run's steps passed over.
pub const PASSED_OVER_MEMBER: &str = "passed_over";
/// Workflow #482 K1-V: the member of an answer whose run's stream, or a part of it that names what
/// a step passed over, could not be read: the read's outcome.
pub const PASSED_OVER_UNREAD_MEMBER: &str = "passed_over_unread";
/// The longest one read of a run's stream takes, its record search and its material together:
/// within the time the Lab's MCP server keeps back from a call for a run's last read (5 s).
pub const READ_BUDGET: Duration = Duration::from_secs(4);
/// The largest stream read: the bound `report export` reads a stream within.
pub const MAX_STREAM_BYTES: u64 = report::MAX_STREAM_BYTES;
/// The row kinds read: a step's start, and the row of an error.
const STEP_STARTED: &str = "step_started";
const ERROR: &str = "error";
/// How a `step_started` row names its kind in a stream line: a line holding neither this, nor the
/// warning ([`names_unresolved`]), nor a note of what a step passed over ([`names_passed_over`]) is
/// no row this reads, and is not decoded.
const STEP_STARTED_TEXT: &str = "\"step_started\"";

/// Whether `text` names the warning a reading that gave no reading is written with: `wholly`, as
/// an outcome names its code, or somewhere in it, as a stream line holds it. The warning is a
/// code of the execution kernel, which this crate does not depend on, so this one function spells
/// it (the outcome guard's standing entry of it).
fn names_unresolved(text: &str, wholly: bool) -> bool {
    if wholly {
        text == "contained_task_resource_reading_unresolved"
    } else {
        text.contains("contained_task_resource_reading_unresolved")
    }
}

/// Workflow #482 K1-V: the kind of step that wrote a note of what it passed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassedOverBy {
    /// A `read_list` step's list (`contained_task_resource_reading_passed_over`).
    List,
    /// A select step (`selection_passed_over`).
    Select,
}

impl PassedOverBy {
    /// The word a row of [`PASSED_OVER_MEMBER`] names it by, as its `step_kind`.
    fn word(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Select => "select",
        }
    }
}

/// Which note of what a step passed over `text` names: `wholly`, as an outcome names its code, or
/// somewhere in it, as a stream line holds it; `None` for neither. The notes are codes of the
/// execution kernel, which this crate does not depend on, so this one function spells them (the
/// outcome guard's standing entry of it).
fn names_passed_over(text: &str, wholly: bool) -> Option<PassedOverBy> {
    let names = |note: &str| {
        if wholly {
            text == note
        } else {
            text.contains(note)
        }
    };
    if names("contained_task_resource_reading_passed_over") {
        Some(PassedOverBy::List)
    } else if names("selection_passed_over") {
        Some(PassedOverBy::Select)
    } else {
        None
    }
}

/// What an ended run's stream says of its readings.
#[derive(Debug, Clone, Default)]
pub struct Readings {
    /// One row per reading the run left unresolved, in the order the run wrote them.
    pub rows: Vec<Value>,
    /// Why the stream, or a line of it that names such a row, was not read; `None` when it was
    /// read whole, or when the run has no stream to read.
    pub unread: Option<Outcome>,
    /// Workflow #482 K1-V: one row per note of a step that passed over something (its `count` not
    /// 0), in the order the run wrote them.
    pub passed_over: Vec<Value>,
    /// Workflow #482 K1-V: why the stream, or a line of it that names a step's start or such a
    /// note, was not read; `None` when it was read whole, or when the run has no stream to read.
    pub passed_over_unread: Option<Outcome>,
}

impl Readings {
    fn not_read(outcome: Outcome) -> Self {
        Self {
            rows: Vec::new(),
            unread: Some(outcome.clone()),
            passed_over: Vec::new(),
            passed_over_unread: Some(outcome),
        }
    }
}

/// The unresolved readings of the run `run` as `run show` read it: none for a run without a
/// terminal (one not ended, or interrupted), whose stream is not sealed; else
/// [`read_ended`].
pub fn read(client: &RuntimeClient, run: &ContainedRunStatus) -> Readings {
    match (run.request_id, run.terminal.as_ref()) {
        (Some(request_id), Some(terminal)) => read_ended(client, request_id, terminal.sequence),
        _ => Readings::default(),
    }
}

/// The unresolved readings of the ended run of `request_id`, whose terminal is the ledger's record
/// at `terminal_sequence`, read within [`READ_BUDGET`]: its stream's `artifact.verified` among its
/// records up to its terminal (one `QueryEvents` read by its request, of that type alone, its pages
/// without payloads), then the stream whole through `ReadMaterial` ([`from_stream`]). A run without
/// a stream (one that ended before its admission opened one) has none to list. A search or a read
/// that failed, or a stream larger than [`MAX_STREAM_BYTES`] (`material_too_large`), is
/// [`Readings::unread`] with its outcome, and (Workflow #482 K1-V) [`Readings::passed_over_unread`]
/// with the same.
pub fn read_ended(
    client: &RuntimeClient,
    request_id: RequestId,
    terminal_sequence: u64,
) -> Readings {
    let deadline = Instant::now() + READ_BUDGET;
    let query = EventQuery {
        request_id: Some(request_id),
        event_type: Some(EventType::ArtifactVerified),
        to_sequence: Some(terminal_sequence),
        ..EventQuery::default()
    };
    let mut found = None;
    let visited = client.visit_events(query, ProjectionProfile::Concise, deadline, |event| {
        for artifact in &event.artifacts {
            if run_evidence::is_task_stream(event, artifact) {
                found = Some((
                    LedgerEventPosition {
                        event_id: event.event_id,
                        sequence: event.sequence,
                    },
                    artifact.clone(),
                ));
            }
        }
    });
    let snapshot = match visited {
        Ok(snapshot) => snapshot,
        Err(error) => return Readings::not_read(error.outcome()),
    };
    let Some((position, artifact)) = found else {
        return Readings::default();
    };
    if artifact.byte_count > MAX_STREAM_BYTES {
        return Readings::not_read(
            Outcome::new(ActingctlCode::MaterialTooLarge)
                .actual_bytes(artifact.byte_count)
                .limit_bytes(MAX_STREAM_BYTES),
        );
    }
    let stream = Material {
        position,
        artifact,
        snapshot,
    };
    match material::read_whole(client, &stream, deadline, &|| true) {
        Ok(bytes) => from_stream(&bytes),
        Err(failure) => Readings::not_read(material_outcome(failure)),
    }
}

/// The outcome of a material read that answered nothing, as `report export` names it.
fn material_outcome(failure: material::Failure) -> Outcome {
    match failure {
        material::Failure::Usage(outcome)
        | material::Failure::NotText(outcome)
        | material::Failure::Unavailable(outcome) => outcome,
        material::Failure::OutOfRange {
            argument,
            minimum,
            maximum,
        } => cli_line::usage_invalid(Some(argument), ArgumentProblem::OutOfRange)
            .range_min(minimum)
            .range_max(maximum),
        material::Failure::Runtime(error) => error.outcome(),
        material::Failure::RuntimeNoted { error, reached } => error.outcome().caused_by(reached),
    }
}

/// The unresolved readings of the diagnostic stream `bytes` (`contracts/task-diagnostic-stream.md`,
/// "JSON framing and record bounds": the header's line, then one record a line, each after the
/// first led by a comma, then the footer). Only the lines that name a step's start, the warning or
/// a note of what a step passed over are decoded. Each `error` row whose outcome is the warning is
/// one row: the step whose `step_started` row carries its step action, then the outcome's values as
/// the row holds them. Such a line that is no JSON object is counted, and the count is
/// `foreign_data_error` in [`Readings::unread`]; the rows read are listed all the same. Workflow
/// #482 K1-V: each `error` row whose outcome is such a note, and whose `count` is not 0, is one row
/// of [`Readings::passed_over`]: its step, its `step_kind`, then the note's values; a line that
/// names a step's start or such a note and is no JSON object is counted apart, as
/// `foreign_data_error` in [`Readings::passed_over_unread`].
pub fn from_stream(bytes: &[u8]) -> Readings {
    let text = String::from_utf8_lossy(bytes);
    // Each step action with the index of the step it started, in the stream's order.
    let mut steps: Vec<(String, u64)> = Vec::new();
    let mut rows = Vec::new();
    let mut passed_over = Vec::new();
    // The lines not read that name a step's start or a miss, and those that name a step's start
    // or a note of what a step passed over.
    let mut unreadable = 0_usize;
    let mut passed_over_unreadable = 0_usize;
    for line in text.lines().skip(1) {
        let trimmed = line.trim();
        let line = trimmed.strip_prefix(',').unwrap_or(trimmed);
        let names_step = line.contains(STEP_STARTED_TEXT);
        let names_miss = names_unresolved(line, false);
        let names_note = names_passed_over(line, false).is_some();
        if !names_step && !names_miss && !names_note {
            continue;
        }
        let record = match serde_json::from_str::<Value>(line) {
            Ok(record) if record.is_object() => record,
            _ => {
                if names_step || names_miss {
                    unreadable += 1;
                }
                if names_step || names_note {
                    passed_over_unreadable += 1;
                }
                continue;
            }
        };
        match record["kind"].as_str() {
            Some(STEP_STARTED) => {
                if let (Some(action), Some(index)) = (
                    record["step_action_id"].as_str(),
                    record["data"]["step_index"].as_u64(),
                ) {
                    steps.push((action.to_owned(), index));
                }
            }
            Some(ERROR) => {
                let outcome = &record["data"]["error"]["outcome"];
                let Some(code) = outcome["code"].as_str() else {
                    continue;
                };
                if names_unresolved(code, true) {
                    rows.push(row_of(&record, &steps, None));
                } else if let Some(by) = names_passed_over(code, true) {
                    // A note that passed over nothing is not listed.
                    if outcome["values"]["count"].as_u64() != Some(0) {
                        passed_over.push(row_of(&record, &steps, Some(by)));
                    }
                }
            }
            _ => {}
        }
    }
    let unread = (unreadable > 0).then(|| {
        crate::foreign_data_error(&format!(
            "{unreadable} lines of the run's diagnostic stream that name a step's start or an \
             unresolved reading are no JSON record"
        ))
    });
    let passed_over_unread = (passed_over_unreadable > 0).then(|| {
        crate::foreign_data_error(&format!(
            "{passed_over_unreadable} lines of the run's diagnostic stream that name a step's \
             start or what a step passed over are no JSON record"
        ))
    });
    Readings {
        rows,
        unread,
        passed_over,
        passed_over_unread,
    }
}

/// One listed row of the `error` row `record`: the index of the step whose `step_started` row (the
/// last of `steps` before it) carries its step action, absent outside a step; Workflow #482 K1-V:
/// for a note of what a step passed over, the kind of that step `by` as `step_kind`; then the
/// values of the row's outcome, as the row holds them.
fn row_of(record: &Value, steps: &[(String, u64)], by: Option<PassedOverBy>) -> Value {
    let mut row = Map::new();
    let step = record["step_action_id"].as_str().and_then(|action| {
        steps
            .iter()
            .rev()
            .find(|(started, _)| started == action)
            .map(|(_, index)| *index)
    });
    if let Some(index) = step {
        row.insert("step_index".to_owned(), json!(index));
    }
    if let Some(by) = by {
        row.insert("step_kind".to_owned(), json!(by.word()));
    }
    if let Some(values) = record["data"]["error"]["outcome"]["values"].as_object() {
        for (key, value) in values {
            row.entry(key.as_str()).or_insert_with(|| value.clone());
        }
    }
    Value::Object(row)
}

/// `readings` as members of an answer: [`MEMBER`] when the run left a reading unresolved,
/// [`UNREAD_MEMBER`] (the outcome, in the process's detail) when its stream was not read whole;
/// Workflow #482 K1-V: [`PASSED_OVER_MEMBER`] when a step of it passed over something, and
/// [`PASSED_OVER_UNREAD_MEMBER`] as [`UNREAD_MEMBER`] is; nothing otherwise, so that the answer is
/// the one it was before.
pub fn insert(members: &mut Map<String, Value>, readings: &Readings) {
    if !readings.rows.is_empty() {
        members.insert(MEMBER.to_owned(), Value::Array(readings.rows.clone()));
    }
    if let Some(outcome) = &readings.unread {
        members.insert(
            UNREAD_MEMBER.to_owned(),
            cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full)),
        );
    }
    if !readings.passed_over.is_empty() {
        members.insert(
            PASSED_OVER_MEMBER.to_owned(),
            Value::Array(readings.passed_over.clone()),
        );
    }
    if let Some(outcome) = &readings.passed_over_unread {
        members.insert(
            PASSED_OVER_UNREAD_MEMBER.to_owned(),
            cli_line::outcome_value(outcome, cli_line::detail().unwrap_or(Detail::Full)),
        );
    }
}
