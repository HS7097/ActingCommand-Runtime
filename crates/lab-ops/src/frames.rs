// SPDX-License-Identifier: AGPL-3.0-only

//! `frames` (Workflow #434 LAB-1b; register §1.287), moved from actingctl's `stream`: a sequence
//! of frames of one instance captured by the Runtime, `CaptureSequence`.
//!
//! Since 0.12.197 its answer ([`answer`]) is the Runtime's receipt without the request's ledger
//! records, the same on the command line and through the Lab's MCP server. The receipt holds every
//! frame, in order: its file, its time, its size and its verdict. The records, which every frame
//! adds to (some fifteen on a device of several applications, whose session is closed after each),
//! are counted, and the answer names the call that reads them. Two such frames were an answer past
//! the MCP server's limit before: the frames were taken and stored and the answer refused. What the
//! most frames a call takes still make too large is written whole to the caller's export
//! ([`line_members`]).

use crate::budget::{self, Budget, Fitted};
use crate::cli_line;
use crate::codes::ActingctlCode;
use actingcommand_contract::CaptureSequenceSpec;
use actingcommand_contract::outcome::Outcome;
use actingcommand_runtime_client::{RuntimeClient, RuntimeClientError, RuntimeFlowOutput};
use serde_json::{Map, Value, json};

/// `frames` defaults: how many frames, and the interval between two.
const DEFAULT_FRAME_COUNT: u16 = 1;
const DEFAULT_INTERVAL_MS: u64 = 250;

/// The members of the answer. `truncated` names what the answer left out as JSON pointers, `rest`
/// the calls that read it, as the MCP server's answer of a run does.
const RECEIPT: &str = "receipt";
const EVENTS_TOTAL: &str = "events_total";
const TRUNCATED: &str = "truncated";
const REST: &str = "rest";
/// The tool of the row `events` (`ac_` and the row's words).
const EVENTS_TOOL: &str = "ac_events";
/// The sequence in the answer, its frames, and what counts them in their place.
const SEQUENCE: &str = "/receipt/result/sequence";
const OBSERVATIONS: &str = "observations";
const OBSERVATIONS_TOTAL: &str = "observations_total";

/// The capture of `count` frames (default `DEFAULT_FRAME_COUNT`) `interval_ms` apart (default
/// `DEFAULT_INTERVAL_MS`); `None` for a capture the contract refuses.
pub fn spec(count: Option<u16>, interval_ms: Option<u64>) -> Option<CaptureSequenceSpec> {
    CaptureSequenceSpec::new(
        count.unwrap_or(DEFAULT_FRAME_COUNT),
        interval_ms.unwrap_or(DEFAULT_INTERVAL_MS),
    )
    .ok()
}

/// `frames`: the capture `spec` of the instance `alias`.
pub fn capture(
    client: &RuntimeClient,
    alias: &str,
    spec: CaptureSequenceSpec,
) -> Result<RuntimeFlowOutput, RuntimeClientError> {
    client.capture_sequence(alias, spec)
}

/// The answer of `frames` for `captured`: `{receipt, events_total, truncated, rest}`, the receipt
/// whole, the request's ledger records counted and left out (`/events`), and the call that reads
/// them, `events` with the receipt's correlation id and the detail `payload`.
pub fn answer(captured: &RuntimeFlowOutput) -> Result<Value, serde_json::Error> {
    let receipt = serde_json::to_value(captured.receipt())?;
    let correlation_id = receipt["correlation_id"].clone();
    let mut answer = Map::new();
    answer.insert(RECEIPT.to_owned(), receipt);
    answer.insert(EVENTS_TOTAL.to_owned(), json!(captured.events().len()));
    answer.insert(TRUNCATED.to_owned(), json!(["/events"]));
    answer.insert(
        REST.to_owned(),
        json!([{
            "tool": EVENTS_TOOL,
            "arguments": {"correlation_id": correlation_id, "detail": "payload"},
        }]),
    );
    Ok(Value::Object(answer))
}

/// `answer` ([`answer`]) as the members of the row's line within the caller's `budget`: whole
/// without one, when it fits, or for a caller with no export; else written whole through the
/// caller's export and answered without its frames (`header`), counted, beside `export`, with
/// `answer_exported` naming the file. The frames were taken, so a file that cannot be written
/// refuses nothing: the line carries the writer's failure as its warning and no `export`, and the
/// records `rest` reads name each frame.
pub fn line_members(answer: Value, budget: Option<&Budget<'_>>) -> Map<String, Value> {
    let Some(export) = budget::export_for(budget, &answer) else {
        return cli_line::members(answer, RECEIPT);
    };
    let written = budget::write_json(export, &answer);
    let header = header(answer);
    let (fitted, warnings) = match written {
        Ok(reference) => (
            budget::exported_header(
                &header,
                &[RECEIPT, EVENTS_TOTAL, TRUNCATED, REST],
                reference,
                Outcome::new(ActingctlCode::AnswerExported),
            ),
            Vec::new(),
        ),
        Err(failure) => (Fitted::whole(header), vec![cli_line::warning(&failure)]),
    };
    budget::line_members(fitted, RECEIPT, warnings)
}

/// `answer` without its frames: counted in their place (`observations_total`) and named in
/// `truncated`, every other member as it is.
fn header(mut answer: Value) -> Value {
    let counted = answer
        .pointer_mut(SEQUENCE)
        .and_then(Value::as_object_mut)
        .is_some_and(|sequence| {
            let Some(frames) = sequence.remove(OBSERVATIONS) else {
                return false;
            };
            let total = frames.as_array().map_or(0, Vec::len);
            sequence.insert(OBSERVATIONS_TOTAL.to_owned(), json!(total));
            true
        });
    if counted && let Some(left_out) = answer.get_mut(TRUNCATED).and_then(Value::as_array_mut) {
        left_out.push(json!(format!("{SEQUENCE}/{OBSERVATIONS}")));
    }
    answer
}
