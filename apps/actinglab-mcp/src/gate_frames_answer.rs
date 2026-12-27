// SPDX-License-Identifier: AGPL-3.0-only

//! The answer of `frames` (since 0.12.197): the frames without the request's ledger records, on the
//! command line and through this server, whose limit two frames were past before. The row is served
//! by its own code (`lab_ops::core_ops::answer`) on a connection to the runtime client's scripted
//! Runtime in a temporary state root: without a budget, as the command line serves it, and within
//! this server's budget, its exports in a temporary folder. The frames and the records are made up;
//! no device, no clock, no sleep; the era 2025-11-25, with `structuredContent`.
//!
//! - `frames_a1_two_frames_answer_whole_with_their_records_counted`: two frames of eighteen records
//!   each, whose line with the records in it is refused `output_budget_exceeded`: both fronts
//!   answer every frame, the count of the records, `/events` as what is left out and the call that
//!   reads it, a tool this server offers; the server's result is within the limit and no file is
//!   written.
//! - `frames_a2_the_most_frames_are_written_whole_and_counted`: the most frames one call takes: the
//!   command line answers them all; the server writes the whole answer to its export directory and
//!   answers `answer_exported`, the receipt with its frames counted in their place, and the same
//!   `rest`, within the limit and no error.
//! - `frames_a3_a_file_that_cannot_be_written_refuses_no_frames`: the same call with a file where
//!   the export directory would be: no error, `material_export_failed` as the one warning, no
//!   `export`, the frames counted and `rest` naming the call that reads their records.

use crate::budget;
use crate::calls::{self, Service};
use crate::protocol::{self, Era, LegacyVersion};
use crate::tools::Catalog;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CaptureSequence, EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin,
    EventPayloadDraft, EventSeverity, EventSource, IdentifierIssuer,
    MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES, MAX_RUNTIME_EVENT_QUERY_EVENTS, OriginModule, OwnerEpoch,
    ProjectedArtifactReference, ProjectedEvent, ProjectionPayload, RuntimeControlPlaneStatus,
    RuntimeEventQueryCursor, RuntimeEventQueryPage, RuntimeInstanceStatus, RuntimeOperation,
    RuntimePayloadDraft, RuntimeRequest, RuntimeResult, SanitizationError, SecretField,
    SecretFingerprinter, Sha256Fingerprint,
};
use actingcommand_lab_ops::budget::Budget;
use actingcommand_lab_ops::cli_line::{self, Exit};
use actingcommand_lab_ops::codes::ActingctlCode;
use actingcommand_lab_ops::core_ops::{self, Caller, Place};
use actingcommand_lab_ops::events::CursorBinding;
use actingcommand_lab_ops::front::{self, Connection};
use actingcommand_lab_ops::table;
use actingcommand_runtime_client::RuntimeClient;
use actingcommand_runtime_client::test_support::{
    ScriptedAnswer, ScriptedConnection, ScriptedRuntime,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

/// The era these calls are answered in: 2025-11-25, with `structuredContent`.
const ERA: Era = Era::Legacy(LegacyVersion::V20251125);
/// The one instance the scripted status lists.
const ALIAS: &str = "neutral.instance";
/// The records of one frame, as a frame of a device of several applications writes them: its
/// capture, its artifact, its opened backends, and the close of its session under a lease.
const RECORDS_PER_FRAME: usize = 18;
/// When the first frame was taken.
const FIRST_FRAME_UNIX_MS: u64 = 1_752_147_200_000;
/// What an answer whose frames are in the file leaves out.
const FRAMES_POINTER: &str = "/receipt/result/sequence/observations";

/// The stored picture of the made-up frame `index`, as the receipt and its records name it.
fn artifact(index: u16) -> Value {
    json!({
        "artifact_id": format!("artifact_{index:032x}"),
        "kind": "capture.frame",
        "frame_id": format!("frame_{index:032x}"),
        "object_key": format!("artifacts/00/artifact_{index:032x}.png"),
        "media_type": "image/png",
        "byte_count": 1_000_000,
        "sha256": format!("sha256:{index:064x}"),
        "created_at_unix_ms": FIRST_FRAME_UNIX_MS + u64::from(index) * 1_000,
        "producer": "capture_store",
        "retention_class": "debug_full",
        "redaction_state": "not_required",
    })
}

/// The first `count` made-up frames, as the receipt holds them.
fn observations(count: u16) -> Value {
    (1..=count)
        .map(|index| {
            json!({
                "width": 2_800,
                "height": 1_272,
                "verdict": "frame_decoded",
                "capture_backend": "acipb",
                "artifact": artifact(index),
            })
        })
        .collect()
}

struct NoSecrets;

impl SecretFingerprinter for NoSecrets {
    fn fingerprint(
        &self,
        _field: SecretField,
        _original: &str,
    ) -> Result<Sha256Fingerprint, SanitizationError> {
        panic!("the made-up records hold no secret")
    }
}

/// The ledger records of `count` frames, [`RECORDS_PER_FRAME`] each, every one naming its frame's
/// picture, as a forensic read projects them.
fn records(count: u16) -> Vec<ProjectedEvent> {
    let issuer = IdentifierIssuer::new().expect("identifier issuer");
    let mut records = Vec::new();
    for index in 1..=count {
        let picture = serde_json::from_value::<ProjectedArtifactReference>(artifact(index))
            .expect("the made-up picture reads");
        for _ in 0..RECORDS_PER_FRAME {
            let payload: EventPayloadDraft =
                RuntimePayloadDraft::started(EventAction::RuntimeStart, AuditInput::new()).into();
            let sanitized = EventDraft::new(
                issuer.mint_event_id().expect("event id"),
                FIRST_FRAME_UNIX_MS + u64::from(index) * 1_000,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default(),
                payload,
            )
            .sanitize(&NoSecrets)
            .expect("sanitize a made-up record");
            records.push(ProjectedEvent {
                views: Vec::new(),
                artifact_evictions: Vec::new(),
                schema_version: sanitized.schema_version().to_owned(),
                sequence: u64::try_from(records.len() + 1).expect("a small sequence"),
                event_id: *sanitized.event_id(),
                timestamp_unix_ms: sanitized.timestamp_unix_ms(),
                event_type: sanitized.event_type(),
                severity: sanitized.severity(),
                sensitivity: sanitized.sensitivity(),
                origin: sanitized.origin().clone(),
                links: sanitized.links().clone(),
                payload_schema: sanitized.payload_schema().to_owned(),
                payload: ProjectionPayload::Full(Box::new(sanitized.payload().clone())),
                artifacts: vec![picture.clone()],
            });
        }
    }
    records
}

/// The Runtime's status in `owner_epoch`, listing [`ALIAS`] alone.
fn status_of_one(owner_epoch: OwnerEpoch, request: &RuntimeRequest) -> ScriptedAnswer {
    assert!(
        matches!(request.operation(), RuntimeOperation::Status { .. }),
        "a status read, not {:?}",
        request.operation()
    );
    let instance_id = *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_instance_id()
        .expect("an instance id")
        .transport();
    let instance = RuntimeInstanceStatus::new(ALIAS, instance_id, false, 0, false, false, false)
        .expect("an instance's status");
    let status =
        RuntimeControlPlaneStatus::new(owner_epoch, vec![instance]).expect("the scripted status");
    ScriptedAnswer::completed(request, RuntimeResult::Status { status })
}

/// The frames `request` asks for, all taken.
fn captured(request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::CaptureSequence {
        instance_alias,
        spec,
    } = request.operation()
    else {
        panic!("the capture, not {:?}", request.operation());
    };
    assert_eq!(instance_alias.as_str(), ALIAS);
    let sequence = serde_json::from_value::<CaptureSequence>(json!({
        "spec": spec,
        "observations": observations(spec.frame_count()),
    }))
    .expect("the made-up sequence reads");
    ScriptedAnswer::completed(
        request,
        RuntimeResult::CaptureSequenceCompleted { sequence },
    )
}

/// One page of `records` for the event query `request` sends: those after its cursor, at the
/// snapshot of the last one, with the cursor after the page while more remain.
fn page_of(records: &[ProjectedEvent], request: &RuntimeRequest) -> ScriptedAnswer {
    let RuntimeOperation::QueryEvents {
        query,
        profile,
        page,
    } = request.operation()
    else {
        panic!("the request's records, not {:?}", request.operation());
    };
    assert!(
        query.correlation_id.is_some(),
        "the records of the one request: {query:?}"
    );
    let snapshot = records.last().map_or(0, |record| record.sequence);
    let after = page
        .cursor()
        .map_or(0, RuntimeEventQueryCursor::after_sequence);
    let mut matching = records.iter().filter(|record| record.sequence > after);
    let rows = matching
        .by_ref()
        .take(usize::from(page.limit()))
        .cloned()
        .collect::<Vec<_>>();
    let has_more = matching.next().is_some();
    let next = rows.last().filter(|_| has_more).map(|last| {
        RuntimeEventQueryCursor::new(snapshot, last.sequence, query, *profile)
            .expect("the page's next cursor")
    });
    let page = RuntimeEventQueryPage::new(rows, snapshot, page.limit(), has_more, next)
        .expect("an event page");
    ScriptedAnswer::completed(request, RuntimeResult::EventPage { page })
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(members) => members,
        other => panic!("not a JSON object: {other}"),
    }
}

/// The exit of `frames` of `count` frames on a scripted Runtime that takes them all: as `server`
/// serves the row, within its budget; without one, as the command line serves it.
fn called(count: u16, server: Option<&Service>) -> Exit {
    let state = TempDir::new().expect("tempdir");
    let records = records(count);
    let pages = records
        .len()
        .div_ceil(usize::from(MAX_RUNTIME_EVENT_QUERY_EVENTS));
    let runtime = ScriptedRuntime::start(state.path(), |owner_epoch| {
        let connection = ScriptedConnection::new()
            .request(move |request| status_of_one(owner_epoch, request))
            .request(captured);
        vec![(0..pages).fold(connection, |connection, _| {
            let records = records.clone();
            connection.request(move |request| page_of(&records, request))
        })]
    });
    let client = RuntimeClient::connect(front::client_config(state.path()))
        .expect("connect to the scripted Runtime");
    let exit = match server {
        Some(server) => server.within_budget(ERA, |answer_budget| {
            line_of(&client, state.path(), count, Some(answer_budget))
        }),
        None => line_of(&client, state.path(), count, None),
    };
    drop(client);
    let record = runtime.finish();
    assert!(record.unscripted.is_empty(), "a connection beyond the one");
    assert_eq!(
        record.connections[0]
            .count(|operation| matches!(operation, RuntimeOperation::CaptureSequence { .. })),
        1,
        "the frames taken once"
    );
    exit
}

/// The exit of the row `frames` for `count` frames of [`ALIAS`], served on `client` within
/// `answer_budget`.
fn line_of(
    client: &RuntimeClient,
    state_root: &Path,
    count: u16,
    answer_budget: Option<&Budget<'_>>,
) -> Exit {
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let operation = table
        .operation("frames")
        .expect("the table has the row frames");
    let place = || Place {
        state_root: Ok(state_root.to_path_buf()),
        root: None,
    };
    let caller = Caller {
        place: &place,
        unlocated: "the state root is not located",
        connection: Connection::Kept(client),
        budget: answer_budget,
        cursor: CursorBinding::fresh(),
    };
    let params = object(json!({"instance": ALIAS, "count": count}));
    core_ops::answer(operation, &params, &caller)
}

/// The line of `exit`, which exits 0 with `instance_frames_captured`.
#[track_caller]
fn succeeded(exit: &Exit) -> &Value {
    let line = exit.line.as_ref().expect("the line encodes");
    assert_eq!(exit.code, 0, "{line}");
    assert_eq!(
        line["outcome"]["code"], "instance_frames_captured",
        "{line}"
    );
    line
}

/// What this server sends for `exit`: no error, within the limit; its line.
#[track_caller]
fn sent(exit: &Exit) -> Value {
    let result = calls::call_result(exit, ERA);
    assert_eq!(result["isError"], json!(false), "{result}");
    assert!(
        protocol::complete(ERA, result.clone()).to_string().len() <= budget::RESULT_LIMIT,
        "within the limit"
    );
    result["structuredContent"].clone()
}

/// The names of `line`'s members.
fn members(line: &Value) -> BTreeSet<&str> {
    line.as_object()
        .map(|members| members.keys().map(String::as_str).collect())
        .unwrap_or_default()
}

/// `line` counts the records of `count` frames, names what it leaves out (`left_out`) and the one
/// call that reads the records: a tool this server offers, given the receipt's correlation id.
#[track_caller]
fn assert_records_counted(line: &Value, count: u16, left_out: &[&str]) {
    assert_eq!(
        line["events_total"],
        json!(usize::from(count) * RECORDS_PER_FRAME),
        "{line}"
    );
    assert!(line.get("events").is_none(), "the records are left out");
    assert_eq!(line["truncated"], json!(left_out), "{line}");
    let correlation_id = &line["receipt"]["correlation_id"];
    assert!(correlation_id.is_string(), "{line}");
    assert_eq!(
        line["rest"],
        json!([{
            "tool": "ac_events",
            "arguments": {"correlation_id": correlation_id, "detail": "payload"},
        }]),
        "{line}"
    );
    let table = table::operation_table().expect("the operation table this build embeds reads");
    let catalog = Catalog::of(&table).expect("the table's tools are generated");
    assert!(catalog.offers("ac_events"), "a tool of this server");
}

/// How many files `directory` holds.
fn files_in(directory: &Path) -> usize {
    fs::read_dir(directory)
        .expect("the export directory")
        .count()
}

#[test]
fn frames_a1_two_frames_answer_whole_with_their_records_counted() {
    let count = 2;
    let before = cli_line::success(
        object(json!({"events": records(count)})),
        &Outcome::new(ActingctlCode::InstanceFramesCaptured),
    );
    let refused = calls::call_result(&before, ERA);
    assert_eq!(
        refused["structuredContent"]["outcome"]["code"], "output_budget_exceeded",
        "setup: the records of two frames alone are past the limit"
    );

    let exports = TempDir::new().expect("tempdir");
    let server = Service::new(exports.path().to_path_buf());
    let command_line = called(count, None);
    let through_the_server = called(count, Some(&server));
    for (front, exit) in [
        ("the command line", &command_line),
        ("the server", &through_the_server),
    ] {
        let line = succeeded(exit);
        assert_eq!(
            members(line),
            BTreeSet::from(["events_total", "outcome", "receipt", "rest", "truncated"]),
            "{front}"
        );
        assert_eq!(line["receipt"]["state"], "completed", "{front}: {line}");
        assert_eq!(
            line.pointer(FRAMES_POINTER),
            Some(&observations(count)),
            "{front}: every frame, its file, its time and its verdict"
        );
        assert_records_counted(line, count, &["/events"]);
    }
    assert_eq!(
        &sent(&through_the_server),
        succeeded(&through_the_server),
        "the server sends the line whole"
    );
    assert_eq!(files_in(exports.path()), 0, "no file is written");
}

#[test]
fn frames_a2_the_most_frames_are_written_whole_and_counted() {
    let count = MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES;
    // The command line has no limit: every frame.
    let command_line = called(count, None);
    let line = succeeded(&command_line);
    assert_eq!(line.pointer(FRAMES_POINTER), Some(&observations(count)));
    assert_records_counted(line, count, &["/events"]);
    assert!(line.get("warnings").is_none() && line.get("export").is_none());

    let exports = TempDir::new().expect("tempdir");
    let server = Service::new(exports.path().to_path_buf());
    let exit = called(count, Some(&server));
    succeeded(&exit);
    let line = sent(&exit);
    assert_eq!(
        members(&line),
        BTreeSet::from([
            "events_total",
            "export",
            "outcome",
            "receipt",
            "rest",
            "truncated",
            "warnings"
        ])
    );
    assert_eq!(
        line["receipt"]["result"]["sequence"],
        json!({"spec": {"frame_count": count, "interval_ms": 250}, "observations_total": count}),
        "the frames counted in their place"
    );
    assert_records_counted(&line, count, &["/events", FRAMES_POINTER]);
    let warnings = line["warnings"].as_array().expect("a list of warnings");
    assert_eq!(warnings.len(), 1, "{line}");
    assert_eq!(warnings[0]["outcome"]["code"], "answer_exported", "{line}");
    let path = line["export"]["path"].as_str().expect("the export's path");
    assert_eq!(warnings[0]["outcome"]["values"]["path"], json!(path));
    assert!(
        Path::new(path).starts_with(exports.path()),
        "in the export directory: {path}"
    );

    // The file: the whole answer, its receipt the header's with every frame.
    let written = serde_json::from_slice::<Value>(&fs::read(path).expect("read the export"))
        .expect("the export is JSON");
    assert_eq!(written.pointer(FRAMES_POINTER), Some(&observations(count)));
    assert_eq!(
        written["receipt"]["request_id"],
        line["receipt"]["request_id"]
    );
    assert_records_counted(&written, count, &["/events"]);
}

#[test]
fn frames_a3_a_file_that_cannot_be_written_refuses_no_frames() {
    let count = MAX_RUNTIME_CAPTURE_SEQUENCE_FRAMES;
    let folder = TempDir::new().expect("tempdir");
    let blocked = folder.path().join("exports");
    fs::write(&blocked, b"").expect("a file where the export directory would be");
    let server = Service::new(blocked);
    let exit = called(count, Some(&server));
    succeeded(&exit);
    let line = sent(&exit);
    let warnings = line["warnings"].as_array().expect("a list of warnings");
    assert_eq!(warnings.len(), 1, "{line}");
    assert_eq!(
        warnings[0]["outcome"]["code"], "material_export_failed",
        "{line}"
    );
    assert!(line.get("export").is_none(), "no file is named: {line}");
    assert_eq!(
        line["receipt"]["result"]["sequence"]["observations_total"],
        json!(count)
    );
    assert_records_counted(&line, count, &["/events", FRAMES_POINTER]);
}
