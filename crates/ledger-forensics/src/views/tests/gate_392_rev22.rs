// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 (the coordinator's rulings of 12-05; Runtime 0.12.137; `runtime-client` 22): a view
// page asked `with_sampling` gives each effect intent's public payload the input sampling evidence
// its record keeps, and the Runtime's page and the offline one (`query_view_page` on an opened
// snapshot) answer it alike. The fixture is one run's records: a command received, an effect intent
// sampled uniformly in its box, an effect intent recorded without evidence, an effect intent sampled
// around its box's centre and a command rejected. On both readers:
// - a page request without the member serializes without it, and its `ui` page is the page as
//   before: every row's public payload is its record's `public_projection`, none carries `sampling`;
// - with the member every row is that row but the two sampled intents', whose public payload is
//   their record's `public_projection_with_sampling`, carrying the record's evidence exactly; the
//   page's snapshot, count, cursor and read scope are the same;
// - with the `lab` profile the member changes nothing: its rows carry the whole payload, the
//   evidence in it.
// Fixed timestamps, no clock; nothing sleeps.

use crate::query_view_page;
use actingcommand_contract::{
    AuditInput, CommandPayloadDraft, DiagnosticCode, EffectDisposition, EventAction, EventActor,
    EventDraft, EventLinksDraft, EventOrigin, EventPayload, EventPayloadDraft, EventQuery,
    EventSeverity, EventSource, IdentifierIssuer, InputAction, InputSamplingEvidence,
    InputSamplingRegion, OriginModule, ProjectedEvent, ProjectionPayload, ProjectionProfile, RunId,
    RuntimeEventQueryPage, RuntimeEventQueryPageRequest, TaskPayload, TaskPayloadDraft,
    TaskSemanticFact,
};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerError, GlobalLedgerEvidenceConfig, LedgerMaintenance, PersistedEvent,
    Sha256SecretFingerprinter,
};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

const AT_MS: u64 = 1_752_147_200_000;
const SALT: &[u8] = b"neutral-sampling-salt";
/// More rows than the fixture has: every page here is the whole run.
const LIMIT: u16 = 16;

/// What one fixture step appends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    /// `command.received`.
    Received,
    /// An effect intent sampled uniformly in its box.
    Uniform,
    /// An effect intent recorded without evidence.
    Unsampled,
    /// An effect intent sampled around its box's centre.
    Centred,
    /// `command.rejected`.
    Rejected,
}

const STEPS: [Step; 5] = [
    Step::Received,
    Step::Uniform,
    Step::Unsampled,
    Step::Centred,
    Step::Rejected,
];

/// The effect intent of step `step_index`, a tap at (`x`, `y`).
fn intent(step_index: u32, x: i32, y: i32) -> TaskSemanticFact {
    TaskSemanticFact::EffectIntent {
        step_index,
        operation_label: "neutral-press".to_owned(),
        action: InputAction::Tap { x, y },
        frame_extent: None,
    }
}

/// The uniform draw of the tap (110, 310) in the box (100, 300, 40, 40).
fn uniform() -> InputSamplingEvidence {
    InputSamplingEvidence::new(
        77,
        vec![InputSamplingRegion::new(100, 300, 40, 40).expect("a sampling region")],
    )
    .expect("uniform sampling evidence")
}

/// The centre-hotspot draw of the tap (640, 230) in the box (600, 200, 80, 60).
fn centred() -> InputSamplingEvidence {
    InputSamplingEvidence::center_hotspot(
        78,
        vec![InputSamplingRegion::new(600, 200, 80, 60).expect("a sampling region")],
        250,
        4,
    )
    .expect("centre-hotspot sampling evidence")
}

/// Appends the fixture's records to `ledger`, in order: the records as written and their run.
fn append(ledger: &GlobalLedger) -> (Vec<PersistedEvent>, RunId) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let fingerprinter = Sha256SecretFingerprinter::new(SALT).expect("fingerprinter");
    let instance = ids.mint_instance_id().expect("instance id");
    let request = ids.mint_request_id().expect("request id");
    let correlation = ids.mint_correlation_id().expect("correlation id");
    let task = ids.mint_task_id().expect("task id");
    let run = ids.mint_run_id().expect("run id");
    let links = || {
        EventLinksDraft::default()
            .with_instance_id(instance)
            .with_request_id(request)
            .with_correlation_id(correlation)
            .with_task_id(task)
            .with_run_id(run)
    };
    let written = STEPS
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let (origin, payload): (EventOrigin, EventPayloadDraft) = match step {
                Step::Received => (
                    EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
                    CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new())
                        .into(),
                ),
                Step::Uniform => (
                    runtime_origin(),
                    TaskPayloadDraft::semantic_with_sampling(
                        intent(1, 110, 310),
                        uniform(),
                        AuditInput::new(),
                    )
                    .into(),
                ),
                Step::Unsampled => (
                    runtime_origin(),
                    TaskPayloadDraft::semantic(intent(2, 300, 300), AuditInput::new()).into(),
                ),
                Step::Centred => (
                    runtime_origin(),
                    TaskPayloadDraft::semantic_with_sampling(
                        intent(3, 640, 230),
                        centred(),
                        AuditInput::new(),
                    )
                    .into(),
                ),
                Step::Rejected => (
                    runtime_origin(),
                    CommandPayloadDraft::rejected(
                        EventAction::RuntimeStart,
                        DiagnosticCode::CommandRejected,
                        EffectDisposition::NotPerformed,
                        AuditInput::new(),
                    )
                    .into(),
                ),
            };
            let record = EventDraft::new(
                ids.mint_event_id().expect("event id"),
                AT_MS + index as u64,
                EventSeverity::Info,
                origin,
                links(),
                payload,
            )
            .sanitize(&fingerprinter)
            .expect("a sanitized record");
            ledger.append(record).expect("the record is appended")
        })
        .collect();
    (written, *run.transport())
}

fn runtime_origin() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

/// A formal root as acsetup leaves it, its writer open.
fn formal_root(root: &Path) -> GlobalLedger {
    let database = Arc::new(
        RuntimeDatabase::open_with_initializer::<GlobalLedgerError>(
            root,
            b"neutral-sampling-seed",
            |_| Ok(()),
            |_| Ok(()),
        )
        .expect("runtime database"),
    );
    let limits = MaintenanceLimits::default();
    let maintenance =
        LedgerMaintenance::acquire(root, true, limits, limits.deadline().expect("deadline"))
            .expect("maintenance owner");
    maintenance
        .initialize_empty(&database)
        .expect("formal ledger");
    maintenance
        .open_writer(database, "neutral-sampling".into())
        .expect("formal writer")
}

/// The first page's request, asking for the sampling evidence when `with_sampling`.
fn request(with_sampling: bool) -> RuntimeEventQueryPageRequest {
    let request = RuntimeEventQueryPageRequest::new(LIMIT, None).expect("a page request");
    if with_sampling {
        request.with_sampling()
    } else {
        request
    }
}

/// The JSON of `row`'s public payload (its family's payload), `Value::Null` for any other.
fn public_json(row: &ProjectedEvent) -> Value {
    serde_json::to_value(row).expect("a row's JSON")["payload"]["payload"]["payload"].clone()
}

/// The sampling evidence `record`, an effect intent, keeps.
fn record_sampling(record: &PersistedEvent) -> Option<&InputSamplingEvidence> {
    match record.payload() {
        EventPayload::Task(TaskPayload::Semantic(semantic)) => semantic.sampling(),
        _ => None,
    }
}

/// What one reader answers: `read(profile, with_sampling)`.
type Read<'a> = &'a dyn Fn(ProjectionProfile, bool) -> RuntimeEventQueryPage;

/// The assertions of the module header on one reader, `name`, of the records `written`.
fn assert_pages(name: &str, written: &[PersistedEvent], read: Read<'_>) {
    let without = read(ProjectionProfile::Ui, false);
    let with = read(ProjectionProfile::Ui, true);
    assert_eq!(
        without
            .events()
            .iter()
            .map(|row| row.sequence)
            .collect::<Vec<_>>(),
        written
            .iter()
            .map(PersistedEvent::sequence)
            .collect::<Vec<_>>(),
        "{name}: the run's records"
    );
    for (row, record) in without.events().iter().zip(written) {
        assert_eq!(
            row.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection())),
            "{name}: row {} is projected as before",
            row.sequence
        );
        assert!(
            public_json(row).get("sampling").is_none(),
            "{name}: row {} carries no sampling",
            row.sequence
        );
    }
    assert_eq!(with.events().len(), without.events().len(), "{name}");
    for ((step, record), (plain, sampled)) in STEPS
        .iter()
        .zip(written)
        .zip(without.events().iter().zip(with.events()))
    {
        if matches!(step, Step::Uniform | Step::Centred) {
            let evidence = record_sampling(record).expect("the record keeps its evidence");
            assert_eq!(
                sampled.payload,
                ProjectionPayload::Public(Box::new(
                    record.payload().public_projection_with_sampling()
                )),
                "{name}: row {}",
                sampled.sequence
            );
            assert_eq!(
                public_json(sampled)["sampling"],
                serde_json::to_value(evidence).expect("the evidence's JSON"),
                "{name}: row {} carries its record's evidence as recorded",
                sampled.sequence
            );
            assert_ne!(sampled, plain, "{name}: row {}", sampled.sequence);
            assert_eq!(
                &ProjectedEvent {
                    payload: plain.payload.clone(),
                    ..sampled.clone()
                },
                plain,
                "{name}: row {} differs in its payload alone",
                sampled.sequence
            );
        } else {
            assert_eq!(sampled, plain, "{name}: row {}", sampled.sequence);
            assert!(
                public_json(sampled).get("sampling").is_none(),
                "{name}: row {}",
                sampled.sequence
            );
        }
    }
    assert_eq!(
        (
            with.snapshot_ledger_position(),
            with.returned_count(),
            with.has_more(),
            with.next_cursor(),
            with.read_scope(),
        ),
        (
            without.snapshot_ledger_position(),
            without.returned_count(),
            without.has_more(),
            without.next_cursor(),
            without.read_scope(),
        ),
        "{name}: the page around the rows"
    );
    // The `lab` profile carries the whole payload, the evidence in it: the member changes nothing.
    let lab = read(ProjectionProfile::Lab, false);
    assert_eq!(read(ProjectionProfile::Lab, true), lab, "{name}: lab");
    let uniform_row = &lab.events()[1];
    let ProjectionPayload::Full(full) = &uniform_row.payload else {
        panic!("{name}: a lab row carries the whole payload: {uniform_row:?}");
    };
    let EventPayload::Task(TaskPayload::Semantic(semantic)) = full.as_ref() else {
        panic!("{name}: the uniform intent: {full:?}");
    };
    assert_eq!(semantic.sampling(), Some(&uniform()), "{name}: lab");
}

#[test]
fn rev22_a_page_with_sampling_carries_each_effect_intents_evidence_online_and_offline() {
    // The request: absent when false, `true` when asked; a request without it reads back as one.
    let plain = serde_json::to_value(request(false)).expect("the request's JSON");
    assert!(plain.get("with_sampling").is_none(), "{plain}");
    assert_eq!(
        serde_json::from_value::<RuntimeEventQueryPageRequest>(json!({"limit": LIMIT}))
            .expect("a request without the member"),
        request(false)
    );
    assert_eq!(
        serde_json::to_value(request(true)).expect("the request's JSON")["with_sampling"],
        json!(true)
    );
    assert!(request(true).carries_sampling() && !request(false).carries_sampling());

    let root = tempfile::tempdir().expect("state root");
    let ledger = formal_root(root.path());
    let (written, run) = append(&ledger);
    let query = EventQuery {
        run_id: Some(run),
        ..EventQuery::default()
    };
    let online = |profile: ProjectionProfile, with_sampling: bool| {
        ledger
            .project_view_page(query.clone(), profile, request(with_sampling))
            .expect("the Runtime's page")
    };
    assert_pages("online", &written, &online);
    let online_rows = [false, true].map(|with_sampling| {
        online(ProjectionProfile::Ui, with_sampling)
            .events()
            .to_vec()
    });
    ledger.close().expect("close the writer");

    let snapshot = GlobalLedger::open_metadata(GlobalLedgerEvidenceConfig::new(root.path()))
        .expect("the offline snapshot");
    let offline = |profile: ProjectionProfile, with_sampling: bool| {
        query_view_page(&snapshot, &query, profile, &request(with_sampling))
            .expect("the offline page")
    };
    assert_pages("offline", &written, &offline);
    for (with_sampling, rows) in [false, true].into_iter().zip(&online_rows) {
        assert_eq!(
            offline(ProjectionProfile::Ui, with_sampling).events(),
            rows.as_slice(),
            "offline as online, with_sampling {with_sampling}"
        );
    }
}
