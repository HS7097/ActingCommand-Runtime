// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #512 (the coordinator's shape; Runtime 0.12.130): an event query's
// `policy_task_prefix` keeps the records of the scheduled runs whose policy task id starts with
// it, and the Runtime's view page and the offline one (`query_view_page` on an opened snapshot)
// judge it in the one selection they share. The fixture interleaves, on two instances, the runs
// of two tasks (`neutral.daily.collect` twice on the first instance and once on the second,
// `neutral.weekly.collect` once on each), a run dispatched by hand on the first instance (no
// dispatch intent) and a record of no run on each instance. On both readers:
// - the prefix of the daily task with both instances answers exactly the daily runs' records
//   (their dispatch intents among them), in ledger order, and none of the weekly runs', the manual
//   run's or the records of no run;
// - pages of two records follow each other to the end without a gap or a repeat;
// - the prefix is AND with a severity bound and with an event type;
// - with one instance it answers that instance's daily runs only;
// - a prefix no task id starts with answers nothing;
// - a query with the prefix and no instance condition is refused before any read,
//   `invalid_event_query_policy_task_prefix_filter`.
// Fixed timestamps, no clock; nothing sleeps.

use crate::query_view_page;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CommandPayloadDraft, DiagnosticCode, EffectDisposition, EventAction, EventActor,
    EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft, EventQuery, EventSeverity,
    EventSource, IdentifierIssuer, InstanceId, IssuedCorrelationId, IssuedInstanceId,
    IssuedRequestId, IssuedRunId, IssuedTaskId, OriginModule, PolicyDispatchEventData,
    PolicyPayloadDraft, PolicyReasonRecord, ProjectionProfile, RunId, RuntimeEventQueryPage,
    RuntimeEventQueryPageRequest, SanitizedEventDraft,
};
use actingcommand_ledger::{
    GlobalLedger, GlobalLedgerError, GlobalLedgerEvidenceConfig, GlobalLedgerMetadata,
    LedgerMaintenance, PersistedEvent, Sha256SecretFingerprinter,
};
use actingcommand_runtime_database::{MaintenanceLimits, RuntimeDatabase};
use std::path::Path;
use std::sync::Arc;

const AT_MS: u64 = 1_752_147_200_000;
const SALT: &[u8] = b"neutral-task-filter-salt";
const DAILY: &str = "neutral.daily.collect";
const WEEKLY: &str = "neutral.weekly.collect";
/// The prefix of the daily task's id, not of the weekly one's.
const PREFIX: &str = "neutral.daily.";
/// Two records a page, so the daily runs' records take several pages.
const PAGE: u16 = 2;
/// More pages than any read here takes: the bound only ends a read that never ends.
const MAX_PAGES: usize = 64;
const PROFILE: ProjectionProfile = ProjectionProfile::Concise;
const REFUSED: &str = "invalid_event_query_policy_task_prefix_filter";

/// One run of the fixture: its instance, its links and, for a scheduled run, its policy task id.
#[derive(Clone, Copy)]
struct Run {
    instance: IssuedInstanceId,
    request: IssuedRequestId,
    correlation: IssuedCorrelationId,
    task: IssuedTaskId,
    run: IssuedRunId,
    policy_task: Option<&'static str>,
}

/// What one fixture step appends.
#[derive(Clone, Copy)]
enum Step {
    /// The run's dispatch intent (a scheduled run's).
    Intent(usize),
    /// A record of the run, `command.received`.
    Received(usize),
    /// A record of the run, `command.rejected`.
    Rejected(usize),
    /// A record of the instance that names no run.
    NoRun(usize),
}

// Runs 0, 2 and 5 are the daily task's; 1 and 4 the weekly task's; 3 is dispatched by hand.
const STEPS: [Step; 21] = [
    Step::Intent(0),
    Step::Intent(1),
    Step::Received(0),
    Step::Received(1),
    Step::Rejected(0),
    Step::NoRun(0),
    Step::Rejected(1),
    Step::Received(0),
    Step::Intent(2),
    Step::Received(3),
    Step::Received(2),
    Step::Rejected(3),
    Step::Rejected(2),
    Step::Intent(4),
    Step::Received(4),
    Step::Received(2),
    Step::Rejected(4),
    Step::Intent(5),
    Step::Received(5),
    Step::Rejected(5),
    Step::NoRun(1),
];

struct Fixture {
    instances: [IssuedInstanceId; 2],
    runs: Vec<Run>,
}

impl Fixture {
    fn new() -> Self {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let instances = [
            ids.mint_instance_id().expect("instance id"),
            ids.mint_instance_id().expect("instance id"),
        ];
        let runs = [
            (0, Some(DAILY)),
            (1, Some(WEEKLY)),
            (1, Some(DAILY)),
            (0, None),
            (0, Some(WEEKLY)),
            (0, Some(DAILY)),
        ]
        .into_iter()
        .map(|(instance, policy_task)| Run {
            instance: instances[instance],
            request: ids.mint_request_id().expect("request id"),
            correlation: ids.mint_correlation_id().expect("correlation id"),
            task: ids.mint_task_id().expect("task id"),
            run: ids.mint_run_id().expect("run id"),
            policy_task,
        })
        .collect();
        Self { instances, runs }
    }

    fn instance(&self, index: usize) -> InstanceId {
        *self.instances[index].transport()
    }

    /// Appends every step to `ledger`, in order; the records as written.
    fn append(&self, ledger: &GlobalLedger) -> Vec<PersistedEvent> {
        let ids = IdentifierIssuer::new().expect("identifier issuer");
        let fingerprinter = Sha256SecretFingerprinter::new(SALT).expect("fingerprinter");
        let draft = |origin: EventOrigin, links: EventLinksDraft, payload: EventPayloadDraft| {
            EventDraft::new(
                ids.mint_event_id().expect("event id"),
                AT_MS,
                EventSeverity::Info,
                origin,
                links,
                payload,
            )
            .sanitize(&fingerprinter)
            .expect("a sanitized record")
        };
        let run_links = |run: &Run| {
            EventLinksDraft::default()
                .with_instance_id(run.instance)
                .with_request_id(run.request)
                .with_correlation_id(run.correlation)
                .with_task_id(run.task)
                .with_run_id(run.run)
        };
        let received =
            || CommandPayloadDraft::received(EventAction::RuntimeStart, AuditInput::new());
        let cli = || EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::User);
        STEPS
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let record: SanitizedEventDraft = match *step {
                    Step::Intent(run) => {
                        let run = &self.runs[run];
                        draft(
                            EventOrigin::new(
                                EventSource::Scheduler,
                                OriginModule::Policy,
                                EventActor::Scheduler,
                            ),
                            run_links(run),
                            PolicyPayloadDraft::dispatch_intent(
                                dispatch(index, run.policy_task.expect("a scheduled run")),
                                AuditInput::new(),
                            )
                            .into(),
                        )
                    }
                    Step::Received(run) => {
                        draft(cli(), run_links(&self.runs[run]), received().into())
                    }
                    Step::Rejected(run) => draft(
                        EventOrigin::new(
                            EventSource::Runtime,
                            OriginModule::Runtime,
                            EventActor::Runtime,
                        ),
                        run_links(&self.runs[run]),
                        CommandPayloadDraft::rejected(
                            EventAction::RuntimeStart,
                            DiagnosticCode::CommandRejected,
                            EffectDisposition::NotPerformed,
                            AuditInput::new(),
                        )
                        .into(),
                    ),
                    Step::NoRun(instance) => draft(
                        cli(),
                        EventLinksDraft::default()
                            .with_instance_id(self.instances[instance])
                            .with_request_id(ids.mint_request_id().expect("request id"))
                            .with_correlation_id(
                                ids.mint_correlation_id().expect("correlation id"),
                            ),
                        received().into(),
                    ),
                };
                ledger.append(record).expect("the record is appended")
            })
            .collect()
    }

    /// The runs of the daily task, the runs `PREFIX` names.
    fn daily_runs(&self) -> Vec<RunId> {
        self.runs
            .iter()
            .filter(|run| run.policy_task.is_some_and(|task| task.starts_with(PREFIX)))
            .map(|run| *run.run.transport())
            .collect()
    }
}

/// The dispatch data of the intent appended at step `index`, of the policy task `task`.
fn dispatch(index: usize, task: &str) -> PolicyDispatchEventData {
    PolicyDispatchEventData {
        decision_id: format!("decision:neutral-{index}"),
        task_id: task.to_owned(),
        instance_id: "instance:neutral".to_owned(),
        operation_id: "operation:neutral".to_owned(),
        procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
        reason_chain_id: format!("reason:neutral-{index}"),
        reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
        catalog_hash: format!("sha256:{}", "3".repeat(64)),
        catalog_version: 1,
        input_ledger_position: 1,
        fact_snapshot_id: format!("snapshot:neutral-{index}"),
        approval_fact_ids: vec![],
        urgency_milli: 100,
    }
}

/// A formal root as acsetup leaves it, its writer open.
fn formal_root(root: &Path) -> GlobalLedger {
    let database = Arc::new(
        RuntimeDatabase::open_with_initializer::<GlobalLedgerError>(
            root,
            b"neutral-task-filter-seed",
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
        .open_writer(database, "neutral-task-filter".into())
        .expect("formal writer")
}

/// Every page of one read, `PAGE` records each, the next one from the cursor of the one before:
/// the sequences of their records, in the order the pages gave them, or the first refusal's code.
fn read_all(
    mut page: impl FnMut(RuntimeEventQueryPageRequest) -> Result<RuntimeEventQueryPage, String>,
) -> Result<Vec<u64>, String> {
    let mut request = RuntimeEventQueryPageRequest::new(PAGE, None)
        .expect("a page request")
        .without_run_recovery();
    let mut sequences = Vec::new();
    for _ in 0..MAX_PAGES {
        let answered = page(request)?;
        assert!(
            answered.events().len() <= usize::from(PAGE),
            "a page holds at most its limit"
        );
        sequences.extend(answered.events().iter().map(|event| event.sequence));
        let Some(cursor) = answered.next_cursor() else {
            return Ok(sequences);
        };
        request = RuntimeEventQueryPageRequest::new(PAGE, Some(cursor.clone()))
            .expect("a cursor page request")
            .without_run_recovery();
    }
    panic!("the pages of one read did not end");
}

fn online(ledger: &GlobalLedger, query: &EventQuery) -> Result<Vec<u64>, String> {
    read_all(|request| {
        ledger
            .project_view_page(query.clone(), PROFILE, request)
            .map_err(|error| error.code().to_owned())
    })
}

fn offline(snapshot: &GlobalLedgerMetadata, query: &EventQuery) -> Result<Vec<u64>, String> {
    read_all(|request| {
        query_view_page(snapshot, query, PROFILE, &request).map_err(|error| error.code().to_owned())
    })
}

#[test]
fn t512_a_task_prefix_reads_its_runs_alike_online_and_offline() {
    let root = tempfile::tempdir().expect("state root");
    let fixture = Fixture::new();
    let ledger = formal_root(root.path());
    let written = fixture.append(&ledger);
    let daily = fixture.daily_runs();
    let [first, second] = [fixture.instance(0), fixture.instance(1)];
    // The records of the daily runs that `keep` keeps, in ledger order.
    let expected = |keep: &dyn Fn(&PersistedEvent) -> bool| {
        written
            .iter()
            .filter(|event| {
                event
                    .links()
                    .run_id()
                    .is_some_and(|run| daily.contains(run))
                    && keep(*event)
            })
            .map(PersistedEvent::sequence)
            .collect::<Vec<_>>()
    };
    let prefixed = |query: EventQuery| EventQuery {
        policy_task_prefix: Some(PREFIX.to_owned()),
        ..query
    };
    let both = prefixed(EventQuery {
        instance_ids: vec![first, second],
        ..EventQuery::default()
    });
    let all_daily = expected(&|_: &PersistedEvent| true);
    // Three daily runs: four records each of the first two, three of the last, intents included.
    assert_eq!(all_daily.len(), 11, "{all_daily:?}");
    // Step 2 appended a `command.received` of a daily run.
    let received_type = written[2].event_type();
    let error_bound = prefixed(EventQuery {
        minimum_severity: Some(EventSeverity::Error),
        ..both.clone()
    });
    let received_only = prefixed(EventQuery {
        event_type: Some(received_type),
        ..both.clone()
    });
    let first_only = prefixed(EventQuery {
        instance_id: Some(first),
        ..EventQuery::default()
    });
    let reads = [
        ("both instances", both.clone(), all_daily.clone()),
        (
            "an error bound",
            error_bound,
            expected(&|event: &PersistedEvent| event.severity() >= EventSeverity::Error),
        ),
        (
            "the received records",
            received_only,
            expected(&|event: &PersistedEvent| event.event_type() == received_type),
        ),
        (
            "the first instance",
            first_only,
            expected(&|event: &PersistedEvent| event.links().instance_id() == Some(&first)),
        ),
        (
            "a prefix of no task id",
            EventQuery {
                policy_task_prefix: Some("neutral.monthly.".to_owned()),
                ..both.clone()
            },
            Vec::new(),
        ),
    ];
    for (name, _, rows) in &reads[1..4] {
        assert!(
            !rows.is_empty() && rows.len() < all_daily.len(),
            "{name}: the condition keeps some of the daily runs' records, not all: {rows:?}"
        );
    }
    let unbound = EventQuery {
        policy_task_prefix: Some(PREFIX.to_owned()),
        ..EventQuery::default()
    };

    for (name, query, rows) in &reads {
        assert_eq!(online(&ledger, query).as_ref(), Ok(rows), "online: {name}");
    }
    assert_eq!(
        online(&ledger, &unbound),
        Err(REFUSED.to_owned()),
        "online: no instance"
    );
    ledger.close().expect("close the writer");

    let snapshot = GlobalLedger::open_metadata(GlobalLedgerEvidenceConfig::new(root.path()))
        .expect("the offline snapshot");
    for (name, query, rows) in &reads {
        assert_eq!(
            offline(&snapshot, query).as_ref(),
            Ok(rows),
            "offline: {name}"
        );
    }
    assert_eq!(
        offline(&snapshot, &unbound),
        Err(REFUSED.to_owned()),
        "offline: no instance"
    );
}
