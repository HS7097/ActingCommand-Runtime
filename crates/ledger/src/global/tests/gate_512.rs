// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #512 (the coordinator's shape; Runtime 0.12.130): an event query's
// `policy_task_prefix` is judged alike by every reader that selects records for it. The SQLite
// view pages, the Runtime's and the offline one, are the forensics crate's gate
// (`views::gate_512`); here the other two: the in-memory indexes (the view page of the segment
// store, which selects its rows from them) and the writer's history read (`GlobalLedger::query`
// and `query_page`) on both stores. On the same fixture, a run of one task on each of two
// instances, a run of another task, a run dispatched by hand and a record of no run, interleaved,
// each answers exactly the records of the first task's runs, its dispatch intents among them, in
// ledger order; the view page's pages of two records follow each other without a gap or a repeat.
// Fixed timestamps, no clock.

use super::missing_material::formal_root;
use super::*;
use actingcommand_contract::{InstanceId, RunId};

const AT_MS: u64 = 1_752_147_200_000;
const PREFIX: &str = "neutral.daily.";
const PAGE: u16 = 2;
const MAX_PAGES: usize = 64;

/// One run: its instance (0 or 1), its links and, for a scheduled run, its policy task id.
struct Run {
    instance: usize,
    task: IssuedTaskId,
    run: IssuedRunId,
    request: IssuedRequestId,
    correlation: IssuedCorrelationId,
    policy_task: Option<&'static str>,
}

/// What one step appends: a run's dispatch intent, a record of a run, or a record of an instance
/// that names no run.
enum Step {
    Intent(usize),
    Record(usize),
    NoRun(usize),
}

const STEPS: [Step; 12] = [
    Step::Intent(0),
    Step::Intent(1),
    Step::Record(0),
    Step::Record(1),
    Step::NoRun(0),
    Step::Intent(2),
    Step::Record(3),
    Step::Record(2),
    Step::Record(0),
    Step::Record(3),
    Step::Record(2),
    Step::NoRun(1),
];

/// Appends the fixture to `ledger`; the records as written and the runs of the daily task.
fn append_fixture(ledger: &GlobalLedger) -> (Vec<PersistedEvent>, Vec<RunId>, [InstanceId; 2]) {
    let ids = identifiers();
    let instances = [
        ids.mint_instance_id().expect("instance id"),
        ids.mint_instance_id().expect("instance id"),
    ];
    // Runs 0 and 2 are the daily task's, on each instance; 1 the weekly task's; 3 by hand.
    let runs = [
        (0, Some("neutral.daily.collect")),
        (0, Some("neutral.weekly.collect")),
        (1, Some("neutral.daily.collect")),
        (0, None),
    ]
    .map(|(instance, policy_task)| Run {
        instance,
        task: ids.mint_task_id().expect("task id"),
        run: ids.mint_run_id().expect("run id"),
        request: ids.mint_request_id().expect("request id"),
        correlation: ids.mint_correlation_id().expect("correlation id"),
        policy_task,
    });
    let fingerprinter = Sha256SecretFingerprinter::new(b"gate-512-salt").expect("fingerprinter");
    let run_links = |run: &Run| {
        EventLinksDraft::default()
            .with_instance_id(instances[run.instance])
            .with_request_id(run.request)
            .with_correlation_id(run.correlation)
            .with_task_id(run.task)
            .with_run_id(run.run)
    };
    let received = || -> EventPayloadDraft {
        CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new()).into()
    };
    let written = STEPS
        .iter()
        .enumerate()
        .map(|(index, step)| {
            let (origin, links, payload) = match step {
                Step::Intent(run) => {
                    let run = &runs[*run];
                    let dispatch = PolicyDispatchEventData {
                        decision_id: format!("decision:gate-512-{index}"),
                        task_id: run.policy_task.expect("a scheduled run").to_owned(),
                        instance_id: "instance:gate-512".to_owned(),
                        operation_id: "operation:gate-512".to_owned(),
                        procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
                        reason_chain_id: format!("reason:gate-512-{index}"),
                        reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
                        catalog_hash: format!("sha256:{}", "3".repeat(64)),
                        catalog_version: 1,
                        input_ledger_position: 1,
                        fact_snapshot_id: format!("snapshot:gate-512-{index}"),
                        approval_fact_ids: vec![],
                        urgency_milli: 100,
                    };
                    (
                        EventOrigin::new(
                            EventSource::Scheduler,
                            OriginModule::Policy,
                            EventActor::Scheduler,
                        ),
                        run_links(run),
                        PolicyPayloadDraft::dispatch_intent(dispatch, AuditInput::new()).into(),
                    )
                }
                Step::Record(run) => (
                    EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
                    run_links(&runs[*run]),
                    received(),
                ),
                Step::NoRun(instance) => (
                    EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User),
                    EventLinksDraft::default()
                        .with_instance_id(instances[*instance])
                        .with_request_id(ids.mint_request_id().expect("request id")),
                    received(),
                ),
            };
            let draft = EventDraft::new(
                ids.mint_event_id().expect("event id"),
                AT_MS,
                EventSeverity::Info,
                origin,
                links,
                payload,
            )
            .sanitize(&fingerprinter)
            .expect("a sanitized record");
            ledger.append(draft).expect("the record is appended")
        })
        .collect();
    let daily = runs
        .iter()
        .filter(|run| run.policy_task.is_some_and(|task| task.starts_with(PREFIX)))
        .map(|run| *run.run.transport())
        .collect();
    (
        written,
        daily,
        instances.map(|instance| *instance.transport()),
    )
}

/// The sequences of the view page's records, pages of `PAGE` read on from each one's cursor to
/// the end.
fn view_pages(ledger: &GlobalLedger, query: &EventQuery) -> Vec<u64> {
    let mut request = RuntimeEventQueryPageRequest::new(PAGE, None)
        .expect("a page request")
        .without_run_recovery();
    let mut sequences = Vec::new();
    for _ in 0..MAX_PAGES {
        let page = ledger
            .project_view_page(query.clone(), ProjectionProfile::Concise, request)
            .expect("a view page");
        assert!(
            page.events().len() <= usize::from(PAGE),
            "a page holds at most its limit"
        );
        sequences.extend(page.events().iter().map(|event| event.sequence));
        let Some(cursor) = page.next_cursor() else {
            return sequences;
        };
        request = RuntimeEventQueryPageRequest::new(PAGE, Some(cursor.clone()))
            .expect("a cursor page request")
            .without_run_recovery();
    }
    panic!("the pages of one read did not end");
}

#[test]
fn t512_the_in_memory_indexes_and_the_history_read_judge_a_task_prefix_alike() {
    let segment_root = TempDir::new().expect("segment root");
    let segment = GlobalLedger::open(config(&segment_root, "gate-512")).expect("segment ledger");
    let formal = TempDir::new().expect("formal root");
    let (_database, sqlite) = formal_root(formal.path());
    for (store, ledger, view_page) in [("segment", &segment, true), ("sqlite", &sqlite, false)] {
        let (written, daily, instances) = append_fixture(ledger);
        let expected = written
            .iter()
            .filter(|event| {
                event
                    .links()
                    .run_id()
                    .is_some_and(|run| daily.contains(run))
            })
            .cloned()
            .collect::<Vec<_>>();
        // The daily runs' intents and their two records each.
        assert_eq!(expected.len(), 6, "{store}: {expected:?}");
        let query = EventQuery {
            instance_ids: instances.to_vec(),
            policy_task_prefix: Some(PREFIX.to_owned()),
            ..EventQuery::default()
        };
        assert_eq!(
            ledger.query(query.clone()).expect("the history read"),
            expected,
            "{store}: query"
        );
        let head = ledger.latest_sequence().expect("the head");
        assert_eq!(
            ledger
                .query_page(query.clone(), 0, head, 256)
                .expect("the history page"),
            expected,
            "{store}: query_page"
        );
        // The segment store's view page selects from the in-memory indexes; the SQLite one's is
        // the forensics crate's gate.
        if view_page {
            assert_eq!(
                view_pages(ledger, &query),
                expected
                    .iter()
                    .map(PersistedEvent::sequence)
                    .collect::<Vec<_>>(),
                "{store}: view pages"
            );
        }
    }
    segment.close().expect("close the segment ledger");
    sqlite.close().expect("close the formal writer");
}
