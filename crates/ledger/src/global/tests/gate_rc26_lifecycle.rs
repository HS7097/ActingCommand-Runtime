// SPDX-License-Identifier: AGPL-3.0-only

// LIFECYCLE-PHASE (the coordinator's rulings of 12-15; `runtime-client` 26;
// contracts/global-ledger-query.md, the paragraph of `with_lifecycle_phase`): a view page asked
// `with_lifecycle_phase` on the segment store, whose rows the in-memory indexes select, gives each
// runtime lifecycle record's public payload its phase and leaves every other row as the page
// without the member has it. The fixture is one correlation's records: a shutdown request refused
// for another owner, a drill's own ladder end, a device self-check (the lifecycle event type, no
// phase) and an effect intent sampled uniformly in its box.
// - `ui`: without the member every row is its record's `public_projection`, as before; with it the
//   two lifecycle rows carry `{kind: shutdown_request, decision: owner_mismatch}` and
//   `{kind: recovery_ladder_finished, drill: true}` and differ in their payload alone, the other
//   two rows are as without it, and the cursor is the same.
// - `lab`: the lifecycle rows, which carry a public payload there, carry the phase too; the
//   self-check's row and the intent's whole payload are as without the member.
// - Both members: the lifecycle rows carry their phase and the intent its sampling evidence.
// The SQLite view pages, the Runtime's and the offline one, are the forensics crate's gate
// (`views::gate_rc26_lifecycle`). Fixed timestamps, no clock.

use super::*;
use actingcommand_contract::{
    DeviceSelfCheck, DeviceSelfCheckEntry, DeviceSelfCheckStatus, InputSamplingEvidence,
    InputSamplingRegion, ProjectedEvent, PublicEventPayload, PublicProjectionAsked,
    RecoveryLadderOutcome, RuntimeEventQueryPageRequest, RuntimeLifecyclePhase,
    RuntimePayloadDraft, RuntimeShutdownDecision, RuntimeShutdownTarget, TaskPayload,
};
use serde_json::json;

const AT_MS: u64 = 1_752_147_200_000;
const PHASE: PublicProjectionAsked = PublicProjectionAsked {
    sampling: false,
    lifecycle_phase: true,
};
const BOTH: PublicProjectionAsked = PublicProjectionAsked {
    sampling: true,
    lifecycle_phase: true,
};

/// The JSON of `row`'s public payload (its family's payload), `Value::Null` for any other.
fn public_json(row: &ProjectedEvent) -> Value {
    serde_json::to_value(row).expect("a row's JSON")["payload"]["payload"]["payload"].clone()
}

#[test]
fn rc26_t6_the_in_memory_indexes_page_carries_each_lifecycle_records_phase_when_asked() {
    let root = TempDir::new().expect("segment root");
    let ledger = GlobalLedger::open(config(&root, "gate-rc26-lifecycle")).expect("segment ledger");
    let ids = identifiers();
    let fingerprinter =
        Sha256SecretFingerprinter::new(b"gate-rc26-lifecycle-salt").expect("fingerprinter");
    let owner = *ids.mint_owner_epoch().expect("owner epoch").transport();
    let other = *ids
        .mint_owner_epoch()
        .expect("another owner epoch")
        .transport();
    let instance = ids.mint_instance_id().expect("instance id");
    let correlation = ids.mint_correlation_id().expect("correlation id");
    let task = ids.mint_task_id().expect("task id");
    let run = ids.mint_run_id().expect("run id");
    let sampling = InputSamplingEvidence::new(
        77,
        vec![InputSamplingRegion::new(100, 300, 40, 40).expect("a sampling region")],
    )
    .expect("sampling evidence");
    // Each record's payload, and whether it is a task's (linked to the task and its run).
    let payloads: [(EventPayloadDraft, bool); 4] = [
        (
            RuntimePayloadDraft::lifecycle_observed(
                owner,
                RuntimeLifecyclePhase::ShutdownRequest {
                    target: RuntimeShutdownTarget {
                        owner_epoch: other,
                        pid: 48_213,
                        started_at_unix_ms: 1_752_140_000_123,
                    },
                    decision: RuntimeShutdownDecision::OwnerMismatch,
                },
                AuditInput::new(),
            )
            .into(),
            false,
        ),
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
                sampling.clone(),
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
                .with_correlation_id(correlation);
            let links = if of_task {
                links.with_task_id(task).with_run_id(run)
            } else {
                links
            };
            let draft = EventDraft::new(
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
            ledger.append(draft).expect("the record is appended")
        })
        .collect::<Vec<_>>();
    // The phase each row carries when asked, in the fixture's order.
    let phases = [
        Some(json!({"kind": "shutdown_request", "decision": "owner_mismatch"})),
        Some(json!({"kind": "recovery_ladder_finished", "drill": true})),
        None,
        None,
    ];
    let query = EventQuery {
        correlation_id: Some(*correlation.transport()),
        ..EventQuery::default()
    };
    let page = |profile: ProjectionProfile, with_sampling: bool, with_lifecycle_phase: bool| {
        let mut request = RuntimeEventQueryPageRequest::new(16, None).expect("a page request");
        if with_sampling {
            request = request.with_sampling();
        }
        if with_lifecycle_phase {
            request = request.with_lifecycle_phase();
        }
        ledger
            .project_view_page(query.clone(), profile, request)
            .expect("a view page")
    };

    // `ui`: the member adds the phase to the lifecycle rows alone.
    let (plain, asked) = (
        page(ProjectionProfile::Ui, false, false),
        page(ProjectionProfile::Ui, false, true),
    );
    assert_eq!(plain.events().len(), written.len());
    assert_eq!(asked.events().len(), written.len());
    for ((record, (row, asked_row)), phase) in written
        .iter()
        .zip(plain.events().iter().zip(asked.events()))
        .zip(&phases)
    {
        let sequence = record.sequence();
        assert_eq!(row.sequence, sequence);
        assert_eq!(
            row.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection())),
            "row {sequence} is projected as before"
        );
        assert!(
            public_json(row).get("lifecycle_phase").is_none(),
            "row {sequence}"
        );
        assert_eq!(
            public_json(asked_row).get("lifecycle_phase"),
            phase.as_ref(),
            "row {sequence}"
        );
        if phase.is_some() {
            assert_eq!(
                asked_row.payload,
                ProjectionPayload::Public(Box::new(
                    record.payload().public_projection_asked(PHASE)
                )),
                "row {sequence}"
            );
            assert_eq!(
                &ProjectedEvent {
                    payload: row.payload.clone(),
                    ..asked_row.clone()
                },
                row,
                "row {sequence} differs in its payload alone"
            );
        } else {
            assert_eq!(asked_row, row, "row {sequence}");
        }
    }
    assert_eq!(asked.next_cursor(), plain.next_cursor());

    // `lab`: the lifecycle rows carry a public payload there, and the phase when asked.
    let (lab_plain, lab_asked) = (
        page(ProjectionProfile::Lab, false, false),
        page(ProjectionProfile::Lab, false, true),
    );
    assert_eq!(lab_asked.events().len(), written.len());
    for ((row, asked_row), phase) in lab_plain
        .events()
        .iter()
        .zip(lab_asked.events())
        .zip(&phases)
    {
        assert_eq!(
            public_json(asked_row).get("lifecycle_phase"),
            phase.as_ref(),
            "lab row {}",
            row.sequence
        );
        if phase.is_some() {
            assert!(
                matches!(row.payload, ProjectionPayload::Public(_)),
                "lab row {}",
                row.sequence
            );
            assert_eq!(
                &ProjectedEvent {
                    payload: row.payload.clone(),
                    ..asked_row.clone()
                },
                row,
                "lab row {}",
                row.sequence
            );
        } else {
            assert_eq!(asked_row, row, "lab row {}", row.sequence);
        }
    }

    // Both members: the phases and the intent's sampling evidence.
    let both = page(ProjectionProfile::Ui, true, true);
    assert_eq!(both.events().len(), written.len());
    for ((record, row), phase) in written.iter().zip(both.events()).zip(&phases) {
        let sequence = record.sequence();
        assert_eq!(
            row.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection_asked(BOTH))),
            "row {sequence}"
        );
        assert_eq!(
            public_json(row).get("lifecycle_phase"),
            phase.as_ref(),
            "row {sequence}"
        );
        let carried = match &row.payload {
            ProjectionPayload::Public(public) => match public.as_ref() {
                PublicEventPayload::Task(payload) => payload.sampling().cloned(),
                _ => None,
            },
            other => panic!("a public payload: {other:?}"),
        };
        let kept = match record.payload() {
            EventPayload::Task(TaskPayload::Semantic(semantic)) => semantic.sampling().cloned(),
            _ => None,
        };
        assert_eq!(carried, kept, "row {sequence}");
    }
    let ProjectionPayload::Public(intent) = &both.events()[3].payload else {
        panic!("the intent's public payload");
    };
    let PublicEventPayload::Task(intent) = intent.as_ref() else {
        panic!("the intent's task payload");
    };
    assert_eq!(intent.sampling(), Some(&sampling));
    assert_eq!(intent.lifecycle_phase(), None);
    assert_eq!(both.next_cursor(), plain.next_cursor());
    ledger.close().expect("close the segment ledger");
}
