// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #392 (the coordinator's rulings of 12-05; Runtime 0.12.137; `runtime-client` 22): a view
// page asked `with_sampling` on the segment store, whose rows the in-memory indexes select, gives
// each effect intent's public payload the input sampling evidence its record keeps, and leaves
// every other row as the page without the member has it; that page's rows are each record's
// `public_projection`, as before. The SQLite view pages, the Runtime's and the offline one, are the
// forensics crate's gate (`views::gate_392_rev22`). Fixed timestamps, no clock.

use super::*;
use actingcommand_contract::{
    InputSamplingEvidence, InputSamplingRegion, PublicEventPayload, RuntimeEventQueryPageRequest,
    TaskPayload,
};

const AT_MS: u64 = 1_752_147_200_000;

#[test]
fn rev22_the_in_memory_indexes_page_carries_an_effect_intents_sampling_when_asked() {
    let root = TempDir::new().expect("segment root");
    let ledger = GlobalLedger::open(config(&root, "gate-392-rev22")).expect("segment ledger");
    let ids = identifiers();
    let fingerprinter =
        Sha256SecretFingerprinter::new(b"gate-392-rev22-salt").expect("fingerprinter");
    let instance = ids.mint_instance_id().expect("instance id");
    let task = ids.mint_task_id().expect("task id");
    let run = ids.mint_run_id().expect("run id");
    let sampling = InputSamplingEvidence::new(
        77,
        vec![InputSamplingRegion::new(100, 300, 40, 40).expect("a sampling region")],
    )
    .expect("sampling evidence");
    let intent = |step_index: u32| TaskSemanticFact::EffectIntent {
        step_index,
        operation_label: "neutral-press".to_owned(),
        action: InputAction::Tap { x: 110, y: 310 },
        frame_extent: None,
    };
    let payloads: [EventPayloadDraft; 3] = [
        CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new()).into(),
        TaskPayloadDraft::semantic_with_sampling(intent(1), sampling.clone(), AuditInput::new())
            .into(),
        TaskPayloadDraft::semantic(intent(2), AuditInput::new()).into(),
    ];
    let written = payloads
        .into_iter()
        .enumerate()
        .map(|(index, payload)| {
            let draft = EventDraft::new(
                ids.mint_event_id().expect("event id"),
                AT_MS + index as u64,
                EventSeverity::Info,
                EventOrigin::new(
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                ),
                EventLinksDraft::default()
                    .with_instance_id(instance)
                    .with_task_id(task)
                    .with_run_id(run),
                payload,
            )
            .sanitize(&fingerprinter)
            .expect("a sanitized record");
            ledger.append(draft).expect("the record is appended")
        })
        .collect::<Vec<_>>();
    let query = EventQuery {
        run_id: Some(*run.transport()),
        ..EventQuery::default()
    };
    let page = |with_sampling: bool| {
        let request = RuntimeEventQueryPageRequest::new(16, None).expect("a page request");
        let request = if with_sampling {
            request.with_sampling()
        } else {
            request
        };
        ledger
            .project_view_page(query.clone(), ProjectionProfile::Ui, request)
            .expect("a view page")
    };
    let (without, with) = (page(false), page(true));
    assert_eq!(without.events().len(), written.len());
    assert_eq!(with.events().len(), written.len());
    let mut carried_any = false;
    for ((record, plain), sampled) in written.iter().zip(without.events()).zip(with.events()) {
        assert_eq!(plain.sequence, record.sequence());
        assert_eq!(
            plain.payload,
            ProjectionPayload::Public(Box::new(record.payload().public_projection())),
            "row {} is projected as before",
            record.sequence()
        );
        let carried = match &sampled.payload {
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
        assert_eq!(carried, kept, "row {}", record.sequence());
        match kept {
            Some(kept) => {
                assert_eq!(kept, sampling, "row {}", record.sequence());
                carried_any = true;
            }
            None => assert_eq!(sampled, plain, "row {}", record.sequence()),
        }
    }
    assert!(carried_any, "the sampled intent carries its evidence");
    assert_eq!(with.next_cursor(), without.next_cursor());
    ledger.close().expect("close the segment ledger");
}
