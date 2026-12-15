// SPDX-License-Identifier: AGPL-3.0-only

// LIFECYCLE-PHASE (the coordinator's rulings of 12-15; `runtime-client` 26;
// contracts/global-ledger-query.md, the paragraph of `with_lifecycle_phase`): a view page asked
// `with_lifecycle_phase` gives each runtime lifecycle record's public payload its phase, and the
// Runtime's page and the offline one (`query_view_page` on an opened snapshot) answer it alike.
// The fixture is one correlation's records: a shutdown request accepted, one refused busy, a
// drill's own ladder end, a device self-check (the lifecycle event type, no phase) and an effect
// intent sampled uniformly in its box. On both readers:
// - a `ui` page without the member is the page as before: every row's public payload is its
//   record's `public_projection`, none carries `lifecycle_phase`;
// - with it the three lifecycle rows carry `{kind: shutdown_request, decision: accepted}`,
//   `{kind: shutdown_request, decision: busy}` and `{kind: recovery_ladder_finished, drill: true}`
//   and differ in their payload alone; the self-check's and the intent's rows are as without it;
//   the page's snapshot, count, cursor and read scope are the same;
// - a `lab` page carries the same phases on its lifecycle rows, every other row as without it;
// - asked for both members, the lifecycle rows carry their phase and the intent its sampling.
// The offline rows are the online rows. Fixed timestamps, no clock; nothing sleeps.

use crate::query_view_page;
use actingcommand_contract::{
    AuditInput, DeviceSelfCheck, DeviceSelfCheckEntry, DeviceSelfCheckStatus, EventActor,
    EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft, EventQuery, EventSeverity,
    EventSource, IdentifierIssuer, InputAction, InputSamplingEvidence, InputSamplingRegion,
    OriginModule, ProjectedEvent, ProjectionPayload, ProjectionProfile, PublicEventPayload,
    PublicProjectionAsked, RecoveryLadderOutcome, RuntimeEventQueryPage,
    RuntimeEventQueryPageRequest, RuntimeLifecyclePhase, RuntimePayloadDraft,
    RuntimeShutdownDecision, RuntimeShutdownTarget, TaskPayloadDraft, TaskSemanticFact,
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
const SALT: &[u8] = b"neutral-lifecycle-salt";
/// More rows than the fixture has: every page here is the whole correlation.
const LIMIT: u16 = 16;
const PID: u32 = 48_213;
const STARTED_AT_MS: u64 = 1_752_140_000_123;
const PHASE: PublicProjectionAsked = PublicProjectionAsked {
    sampling: false,
    lifecycle_phase: true,
};
const BOTH: PublicProjectionAsked = PublicProjectionAsked {
    sampling: true,
    lifecycle_phase: true,
};

/// The effect intent's sampling evidence: the uniform draw of the tap (110, 310) in the box
/// (100, 300, 40, 40).
fn uniform() -> InputSamplingEvidence {
    InputSamplingEvidence::new(
        77,
        vec![InputSamplingRegion::new(100, 300, 40, 40).expect("a sampling region")],
    )
    .expect("uniform sampling evidence")
}

/// The phase each fixture row carries when asked, in the fixture's order.
fn phases() -> [Option<Value>; 5] {
    [
        Some(json!({"kind": "shutdown_request", "decision": "accepted"})),
        Some(json!({"kind": "shutdown_request", "decision": "busy"})),
        Some(json!({"kind": "recovery_ladder_finished", "drill": true})),
        None,
        None,
    ]
}

/// Appends the fixture's records to `ledger`, in order: the records as written and their
/// correlation's query.
fn append(ledger: &GlobalLedger) -> (Vec<PersistedEvent>, EventQuery) {
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let fingerprinter = Sha256SecretFingerprinter::new(SALT).expect("fingerprinter");
    let owner = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let instance = ids.mint_instance_id().expect("instance id");
    let request = ids.mint_request_id().expect("request id");
    let correlation = ids.mint_correlation_id().expect("correlation id");
    let task = ids.mint_task_id().expect("task id");
    let run = ids.mint_run_id().expect("run id");
    let shutdown = |decision: RuntimeShutdownDecision| -> EventPayloadDraft {
        RuntimePayloadDraft::lifecycle_observed(
            owner,
            RuntimeLifecyclePhase::ShutdownRequest {
                target: RuntimeShutdownTarget {
                    owner_epoch: owner,
                    pid: PID,
                    started_at_unix_ms: STARTED_AT_MS,
                },
                decision,
            },
            AuditInput::new(),
        )
        .into()
    };
    // Each record's payload, and whether it is a task's (linked to the task and its run).
    let payloads: [(EventPayloadDraft, bool); 5] = [
        (shutdown(RuntimeShutdownDecision::Accepted), false),
        (shutdown(RuntimeShutdownDecision::Busy), false),
        (
            RuntimePayloadDraft::recovery_drill_observed(
                owner,
                RuntimeLifecyclePhase::RecoveryLadderFinished {
                    ladder_result: RecoveryLadderOutcome::Planned,
                    rungs_tried: 0,
                    outcome: None,
                },
                AuditInput::new(),
            )
            .into(),
            false,
        ),
        (
            RuntimePayloadDraft::device_self_check(DeviceSelfCheck {
                instance_alias: "neutral-one".to_owned(),
                entry: DeviceSelfCheckEntry::Capture,
                status: DeviceSelfCheckStatus::Passed,
                selected: None,
                capture: None,
                touch: None,
                failure_code: None,
                generation: 1,
            })
            .into(),
            false,
        ),
        (
            TaskPayloadDraft::semantic_with_sampling(
                TaskSemanticFact::EffectIntent {
                    step_index: 1,
                    operation_label: "neutral-press".to_owned(),
                    action: InputAction::Tap { x: 110, y: 310 },
                    frame_extent: None,
                },
                uniform(),
                AuditInput::new(),
            )
            .into(),
            true,
        ),
    ];
    let written = payloads
        .into_iter()
        .enumerate()
        .map(|(index, (payload, of_task))| {
            let links = EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(request)
                .with_correlation_id(correlation);
            let links = if of_task {
                links.with_task_id(task).with_run_id(run)
            } else {
                links
            };
            let record = EventDraft::new(
                ids.mint_event_id().expect("event id"),
                AT_MS + index as u64,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                links,
                payload,
            )
            .sanitize(&fingerprinter)
            .expect("a sanitized record");
            ledger.append(record).expect("the record is appended")
        })
        .collect();
    let query = EventQuery {
        correlation_id: Some(*correlation.transport()),
        ..EventQuery::default()
    };
    (written, query)
}

/// A formal root as acsetup leaves it, its writer open.
fn formal_root(root: &Path) -> GlobalLedger {
    let database = Arc::new(
        RuntimeDatabase::open_with_initializer::<GlobalLedgerError>(
            root,
            b"neutral-lifecycle-seed",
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
        .open_writer(database, "neutral-lifecycle".into())
        .expect("formal writer")
}

/// The first page's request, asking for the sampling evidence and the lifecycle phases as told.
fn request(with_sampling: bool, with_lifecycle_phase: bool) -> RuntimeEventQueryPageRequest {
    let mut request = RuntimeEventQueryPageRequest::new(LIMIT, None).expect("a page request");
    if with_sampling {
        request = request.with_sampling();
    }
    if with_lifecycle_phase {
        request = request.with_lifecycle_phase();
    }
    request
}

/// The JSON of `row`'s public payload (its family's payload), `Value::Null` for any other.
fn public_json(row: &ProjectedEvent) -> Value {
    serde_json::to_value(row).expect("a row's JSON")["payload"]["payload"]["payload"].clone()
}

/// What one reader answers: `read(profile, with_sampling, with_lifecycle_phase)`.
type Read<'a> = &'a dyn Fn(ProjectionProfile, bool, bool) -> RuntimeEventQueryPage;

/// The assertions of the module header on one reader, `name`, of the records `written`.
fn assert_pages(name: &str, written: &[PersistedEvent], read: Read<'_>) {
    let phases = phases();
    let without = read(ProjectionProfile::Ui, false, false);
    let with = read(ProjectionProfile::Ui, false, true);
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
        "{name}: the correlation's records"
    );
    assert_eq!(with.events().len(), without.events().len(), "{name}");
    for ((record, phase), (plain, asked)) in written
        .iter()
        .zip(&phases)
        .zip(without.events().iter().zip(with.events()))
    {
        let sequence = plain.sequence;
        assert_eq!(
            plain.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection())),
            "{name}: row {sequence} is projected as before"
        );
        assert!(
            public_json(plain).get("lifecycle_phase").is_none(),
            "{name}: row {sequence} carries no phase"
        );
        assert_eq!(
            public_json(asked).get("lifecycle_phase"),
            phase.as_ref(),
            "{name}: row {sequence}"
        );
        if phase.is_some() {
            assert_eq!(
                asked.payload,
                ProjectionPayload::Public(Box::new(
                    record.payload().public_projection_asked(PHASE)
                )),
                "{name}: row {sequence}"
            );
            assert_eq!(
                &ProjectedEvent {
                    payload: plain.payload.clone(),
                    ..asked.clone()
                },
                plain,
                "{name}: row {sequence} differs in its payload alone"
            );
        } else {
            assert_eq!(asked, plain, "{name}: row {sequence}");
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

    // `lab`: the lifecycle rows carry a public payload there, and the phase when asked.
    let lab = read(ProjectionProfile::Lab, false, false);
    let lab_asked = read(ProjectionProfile::Lab, false, true);
    assert_eq!(lab_asked.events().len(), lab.events().len(), "{name}: lab");
    for (phase, (plain, asked)) in phases
        .iter()
        .zip(lab.events().iter().zip(lab_asked.events()))
    {
        let sequence = plain.sequence;
        assert_eq!(
            public_json(asked).get("lifecycle_phase"),
            phase.as_ref(),
            "{name}: lab row {sequence}"
        );
        if phase.is_some() {
            assert!(
                matches!(plain.payload, ProjectionPayload::Public(_)),
                "{name}: lab row {sequence} carries a public payload"
            );
            assert_eq!(
                &ProjectedEvent {
                    payload: plain.payload.clone(),
                    ..asked.clone()
                },
                plain,
                "{name}: lab row {sequence} differs in its payload alone"
            );
        } else {
            assert_eq!(asked, plain, "{name}: lab row {sequence}");
        }
    }

    // Both members: the phases and the intent's sampling evidence.
    let both = read(ProjectionProfile::Ui, true, true);
    assert_eq!(both.events().len(), written.len(), "{name}: both");
    for ((record, phase), row) in written.iter().zip(&phases).zip(both.events()) {
        let sequence = row.sequence;
        assert_eq!(
            row.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection_asked(BOTH))),
            "{name}: row {sequence}"
        );
        assert_eq!(
            public_json(row).get("lifecycle_phase"),
            phase.as_ref(),
            "{name}: row {sequence}"
        );
    }
    let intent = &both.events()[4];
    assert_eq!(
        public_json(intent)["sampling"],
        serde_json::to_value(uniform()).expect("the evidence's JSON"),
        "{name}: the intent carries its evidence as recorded"
    );
    let ProjectionPayload::Public(public) = &intent.payload else {
        panic!("{name}: the intent's public payload: {intent:?}");
    };
    let PublicEventPayload::Task(public) = public.as_ref() else {
        panic!("{name}: the intent's task payload: {public:?}");
    };
    assert_eq!(public.lifecycle_phase(), None, "{name}");
    assert_eq!(both.next_cursor(), without.next_cursor(), "{name}: both");
}

#[test]
fn rc26_t7_a_page_with_lifecycle_phase_carries_each_phase_online_and_offline() {
    let root = tempfile::tempdir().expect("state root");
    let ledger = formal_root(root.path());
    let (written, query) = append(&ledger);
    let online = |profile: ProjectionProfile, with_sampling: bool, with_lifecycle_phase: bool| {
        ledger
            .project_view_page(
                query.clone(),
                profile,
                request(with_sampling, with_lifecycle_phase),
            )
            .expect("the Runtime's page")
    };
    assert_pages("online", &written, &online);
    let online_rows = [(false, false), (false, true), (true, true)].map(|(sampling, phase)| {
        online(ProjectionProfile::Ui, sampling, phase)
            .events()
            .to_vec()
    });
    ledger.close().expect("close the writer");

    let snapshot = GlobalLedger::open_metadata(GlobalLedgerEvidenceConfig::new(root.path()))
        .expect("the offline snapshot");
    let offline = |profile: ProjectionProfile, with_sampling: bool, with_lifecycle_phase: bool| {
        query_view_page(
            &snapshot,
            &query,
            profile,
            &request(with_sampling, with_lifecycle_phase),
        )
        .expect("the offline page")
    };
    assert_pages("offline", &written, &offline);
    for ((sampling, phase), rows) in [(false, false), (false, true), (true, true)]
        .into_iter()
        .zip(&online_rows)
    {
        assert_eq!(
            offline(ProjectionProfile::Ui, sampling, phase).events(),
            rows.as_slice(),
            "offline as online, with_sampling {sampling}, with_lifecycle_phase {phase}"
        );
    }
}
