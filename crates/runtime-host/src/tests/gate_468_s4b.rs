// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S4b (`runtime-client` 32; contracts/runtime-interface.md, `QueryRuns`;
// contracts/global-ledger-query.md, "QueryRuns by the run index"): the Runtime answers `QueryRuns`
// with the ledger's page, and runtime-client sends it and passes the page on as it came. On a real
// Runtime host started on a closed formal root whose ledger holds two instances' runs, interleaved
// (P32 A-2's shape, the runs this slice names), each request sent through runtime-client:
// - (a) Under a complete coverage every row is the row of today's run list at the page's snapshot
//   (`list_contained_runs`), field by field (the brief status, the policy task id, the order and
//   the two times), and says by hand what the window shows of its run (`settled`,
//   `opened_in_window`): a run stopped in its entry phase, one whose entry check is in the window
//   and whose admission is at its end, one that ended before its admission, two instances whose
//   runs interleave, scheduled runs and runs by hand.
// - (b) An index that starts after the window's first record is `partial` with its first sequence,
//   its rows the run list's from there on; an index that ends before the snapshot is `unavailable`
//   with no row and no `next`. Neither is a failure; the index's fill is held so that it stays so.
// - (c) Under a read budget spent from the start every page but the last ends with `next` at its
//   last row, short of the window's rows left, and the pages, from the snapshot of the page read
//   without a budget, join to that page.
// - (d) A request the contract refuses is not sent (`runtime_request_invalid`), and the Runtime
//   denies it `invalid_query_runs`; Workflow #468 S5 (adapted; the coordinator's ruling of 12-20),
//   the kind on the UI list since 0.12.181: a connection bound to the console is answered, on
//   `ui`, the page the Lab's connection is answered at the same snapshot.
// - (e) A scheduled run with two dispatch intents denies the page `ledger_run_inconsistent`, the
//   ledger's code as S4a gives it (runtime-client's run list reports another code for it today;
//   Workflow #468 S5 decides).
// - (f) A window that holds more rows of the run index than the Runtime's bound is denied
//   `query_runs_window_too_wide`, and a narrower window on the same host is answered.
//
// Real formal roots, fixed record times, no sleep. The catalog generation the dispatch intents
// pin is in the root's catalog store, as the Runtime that recorded them left it: a start loads the
// generation every intent names.

use super::lean_scale::{OWNER, SALT, formal_root, scale_instance_id};
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CATALOG_GENERATIONS_DIRECTORY, CATALOG_STORE_PATH, ClientPayloadDraft,
    CommandPayloadDraft, ContainedRunState, EventAction, EventDraft, EventLinksDraft, EventOrigin,
    EventPayloadDraft, IssuedInstanceId, MAX_QUERY_RUNS_ROWS, PolicyDispatchEventData,
    PolicyPayloadDraft, PolicyReasonRecord, QueryRunsCoverage, QueryRunsCoverageState,
    QueryRunsCursor, QueryRunsPage, QueryRunsRequest, RequestId, RunBriefStatus, RuntimeChannel,
    TaskPayloadDraft,
};
use actingcommand_ledger::{
    LedgerMaintenance, LedgerMonotonicClock, LedgerRunFactsClockGate, LedgerScrubClock,
    Sha256SecretFingerprinter, SteppingScrubClock,
};
use actingcommand_runtime_client::{
    ContainedRunStatus, RunListFilter, RunListPosition, RuntimeClient, RuntimeClientConfig,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};

// The fixture's times: the window is `SINCE..UNTIL`; a run before it starts at `T`; the run with
// two dispatch intents is recorded from `TWICE_SINCE` on.
const T: u64 = 1_752_147_200_000;
const SINCE: u64 = T + 100;
const UNTIL: u64 = T + 10_000;
const TWICE_SINCE: u64 = T + 20_000;
// After every record of the fixture, before any of the Runtime's own.
const AFTER_FIXTURE: u64 = T + 30_000;
// A neutral policy task id, package, task label and page.
const POLICY_TASK: &str = "neutral.daily.collect";
const MAIN: &str = "neutral.main";
const TASK_LABEL: &str = "fixture-task-468-s4b";
const HOME: &str = "neutral/home";
// A registered code of a failed terminal.
const FAILED_CODE: &str = "capture_failed";

/// One run of the fixture: its links.
#[derive(Clone)]
struct Run {
    request: RequestId,
    /// Its semantic facts': its instance and its whole identity.
    links: EventLinksDraft,
    /// Its request's alone: its origin record's.
    request_only: EventLinksDraft,
    /// Its dispatch intent's: its instance, correlation, task and run under the admission's
    /// request.
    intent: EventLinksDraft,
}

/// The fixture's records, appended one by one by a writer of the closed root, each a millisecond
/// after the one before.
struct Records {
    ledger: GlobalLedger,
    ids: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    /// The last record's time.
    clock: u64,
    /// The dispatch intents appended so far.
    intents: u64,
    /// The catalog generation every dispatch intent pins.
    catalog: CatalogGeneration,
}

impl Records {
    fn new(ledger: GlobalLedger, catalog: CatalogGeneration) -> Self {
        Self {
            ledger,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            fingerprinter: Sha256SecretFingerprinter::new(SALT).expect("fingerprinter"),
            clock: T,
            intents: 0,
            catalog,
        }
    }

    /// The next record is a millisecond after `at`.
    fn set_time(&mut self, at: u64) {
        self.clock = at;
    }

    fn instance(&self) -> IssuedInstanceId {
        self.ids.mint_instance_id().expect("instance")
    }

    fn run(&self, instance: IssuedInstanceId) -> Run {
        let ids = &self.ids;
        let request = ids.mint_request_id().expect("request");
        let correlation = ids.mint_correlation_id().expect("correlation");
        let task = ids.mint_task_id().expect("task");
        let run = ids.mint_run_id().expect("run");
        let admission = ids.mint_request_id().expect("admission request");
        Run {
            request: *request.transport(),
            links: EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(request)
                .with_correlation_id(correlation)
                .with_task_id(task)
                .with_run_id(run),
            request_only: EventLinksDraft::default().with_request_id(request),
            intent: EventLinksDraft::default()
                .with_request_id(admission)
                .with_correlation_id(correlation)
                .with_run_id(run)
                .with_instance_id(instance)
                .with_task_id(task),
        }
    }

    fn append(
        &mut self,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> PersistedEvent {
        self.clock += 1;
        let draft = EventDraft::new(
            self.ids.mint_event_id().expect("event"),
            self.clock,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&self.fingerprinter)
        .expect("a sanitized record");
        self.ledger.append(draft).expect("the record is appended")
    }

    /// A command line's request of `run`: a run by hand's origin.
    fn by_hand(&mut self, run: &Run) -> PersistedEvent {
        self.append(
            EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::Cli),
            run.request_only.clone(),
            ClientPayloadDraft::cli_command(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    /// The scheduler's receipt of `run`'s request: a scheduled run's origin.
    fn scheduled(&mut self, run: &Run) -> PersistedEvent {
        self.append(
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            run.request_only.clone(),
            CommandPayloadDraft::received(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    /// A `policy.dispatch_intent` of `POLICY_TASK` for `run`, pinning the fixture's generation.
    fn intent(&mut self, run: &Run) -> PersistedEvent {
        self.intents += 1;
        let index = self.intents;
        let intent = PolicyDispatchEventData {
            decision_id: format!("decision:gate-468-s4b-{index}"),
            task_id: POLICY_TASK.to_owned(),
            instance_id: "instance:gate-468-s4b".to_owned(),
            operation_id: "operation:gate-468-s4b".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
            reason_chain_id: format!("reason:gate-468-s4b-{index}"),
            reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
            catalog_hash: self.catalog.catalog_hash().to_owned(),
            catalog_version: self.catalog.catalog_version(),
            input_ledger_position: 1,
            fact_snapshot_id: format!("snapshot:gate-468-s4b-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 100,
        };
        self.append(
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            run.intent.clone(),
            PolicyPayloadDraft::dispatch_intent(intent, AuditInput::new()).into(),
        )
    }

    fn fact(&mut self, run: &Run, fact: TaskSemanticFact) -> PersistedEvent {
        self.append(
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            run.links.clone(),
            TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
        )
    }

    /// An entry fact of `run` (`task.entry_preflight`).
    fn entry(&mut self, run: &Run) -> PersistedEvent {
        self.fact(
            run,
            TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages: vec![HOME.to_owned()],
                matched_page: Some(HOME.to_owned()),
                matched: true,
            },
        )
    }

    /// `run`'s main admission of `MAIN`.
    fn admitted(&mut self, run: &Run) -> PersistedEvent {
        self.fact(
            run,
            TaskSemanticFact::PackageAdmitted {
                package_label: MAIN.to_owned(),
                task_label: TASK_LABEL.to_owned(),
                response_deadline_monotonic_ms: None,
                content_hash: None,
                variables: None,
            },
        )
    }

    /// `run`'s terminal ending as `outcome`; a failure carries `FAILED_CODE` and a cancellation the
    /// Runtime's code of a cancelled task: a terminal that is no success names its code.
    fn ended(&mut self, run: &Run, outcome: TaskOutcome) -> PersistedEvent {
        let code = match outcome {
            TaskOutcome::Success => None,
            TaskOutcome::Failure => Some(Outcome::relayed(FAILED_CODE)),
            TaskOutcome::Cancelled => Some(Outcome::new(RuntimeErrorCode::ContainedTaskCancelled)),
        };
        self.fact(
            run,
            TaskSemanticFact::TerminalCommitted {
                task_result: outcome,
                final_page: None,
                executed_steps: Some(0),
                outcome: code,
                failure_severe: false,
                scheduling_disposition: None,
                task_timing: None,
                external_result: None,
            },
        )
    }
}

/// One run of the window as the fixture made it: its request, its order (the sequence of its first
/// listing fact in the window) and, by hand, what the window's records show of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WindowRow {
    request: RequestId,
    order: u64,
    settled: Option<ContainedRunState>,
    opened: bool,
}

/// A closed formal root holding the fixture, and its window's runs, newest first.
struct Fixture {
    root: TempDir,
    runs: Vec<WindowRow>,
}

/// The fixture, on instances X and Y:
/// - r0 on X, by hand, a whole run before the window;
/// - r1 on X, scheduled, and r2 on Y, by hand and failed, their records interleaved;
/// - r3 on Y, by hand, failed after two entry checks and before any admission;
/// - r4 on X, scheduled, cancelled, with no entry check;
/// - r5 on Y, by hand, its entry check in the window, its admission at `UNTIL` and its terminal
///   after it;
/// - r6 on X, by hand, stopped in its entry phase, the last run of X;
/// - r7 on Y from `TWICE_SINCE` on, scheduled, with two dispatch intents.
///
/// No run stopped in its entry phase is followed by an admitted run of its instance, and every
/// dispatch intent is in its run's window: the two ledgers whose page differs from the run list
/// (`contracts/global-ledger-query.md`) are not made here.
///
/// Every dispatch intent pins the generation `published_generation` puts in the root's catalog
/// store; the ledger holds the fixture's records alone.
fn seeded_root() -> Fixture {
    let root = TempDir::new().expect("the state root");
    formal_root(root.path());
    let catalog = published_generation(root.path());
    let database =
        Arc::new(RuntimeStateStore::open_database(root.path(), SALT).expect("the State database"));
    let limits = MaintenanceLimits::default();
    let ledger = LedgerMaintenance::acquire(
        root.path(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("the maintenance owner")
    .open_writer(Arc::clone(&database), OWNER.into())
    .expect("the fixture's writer");
    let mut records = Records::new(ledger, catalog);
    let x = records.instance();
    let y = records.instance();

    let r0 = records.run(x);
    records.by_hand(&r0);
    records.entry(&r0);
    records.admitted(&r0);
    records.ended(&r0, TaskOutcome::Success);

    records.set_time(SINCE);
    let r1 = records.run(x);
    let r2 = records.run(y);
    records.intent(&r1);
    records.scheduled(&r1);
    let r1_order = records.entry(&r1).sequence();
    records.by_hand(&r2);
    let r2_order = records.entry(&r2).sequence();
    records.admitted(&r1);
    records.admitted(&r2);
    records.ended(&r1, TaskOutcome::Success);
    records.ended(&r2, TaskOutcome::Failure);

    let r3 = records.run(y);
    records.by_hand(&r3);
    let r3_order = records.entry(&r3).sequence();
    records.entry(&r3);
    records.ended(&r3, TaskOutcome::Failure);

    let r4 = records.run(x);
    records.intent(&r4);
    records.scheduled(&r4);
    let r4_order = records.admitted(&r4).sequence();
    records.ended(&r4, TaskOutcome::Cancelled);

    let r5 = records.run(y);
    records.by_hand(&r5);
    let r5_order = records.entry(&r5).sequence();

    let r6 = records.run(x);
    records.by_hand(&r6);
    let r6_order = records.entry(&r6).sequence();

    // r5's admission at the window's end, which it excludes, and its terminal after it.
    records.set_time(UNTIL - 1);
    records.admitted(&r5);
    records.ended(&r5, TaskOutcome::Success);

    records.set_time(TWICE_SINCE);
    let r7 = records.run(y);
    records.intent(&r7);
    records.intent(&r7);
    records.scheduled(&r7);
    records.admitted(&r7);
    records.ended(&r7, TaskOutcome::Success);
    records.ledger.close().expect("close the fixture's writer");
    drop(database);

    let row = |run: &Run, order, settled, opened| WindowRow {
        request: run.request,
        order,
        settled,
        opened,
    };
    Fixture {
        root,
        runs: vec![
            row(&r6, r6_order, None, false),
            row(&r5, r5_order, None, false),
            row(&r4, r4_order, Some(ContainedRunState::Cancelled), true),
            row(&r3, r3_order, None, false),
            row(&r2, r2_order, None, true),
            row(&r1, r1_order, Some(ContainedRunState::Succeeded), true),
        ],
    }
}

/// The catalog generation the fixture's dispatch intents pin, published in `root`'s catalog store
/// as a Runtime publishes it. A start replays every dispatch intent and loads the generation it
/// names (`policy_host.rs`, `recover_dispatches` and `seen_intent_of`), so an intent names one the
/// store holds. A Runtime host on a root of its own activates the tests' shared catalog, and that
/// generation's directory (immutable, named by its hash, in the contract crate's layout) is copied
/// into `root`'s store: `root`'s ledger gets no record of that host, whose times would come after
/// the fixture's.
fn published_generation(root: &Path) -> CatalogGeneration {
    let staging = TempDir::new().expect("the staging root");
    let host = start(&staging, |config| config);
    let generation = host
        .activate_policy_catalog(&policy_sources(1))
        .expect("the staging host publishes the catalog");
    host.close().expect("close the staging host");
    let directory = |state_root: &Path| {
        CATALOG_STORE_PATH
            .iter()
            .fold(state_root.to_path_buf(), |path, part| path.join(part))
            .join(CATALOG_GENERATIONS_DIRECTORY)
            .join(
                generation
                    .catalog_hash()
                    .strip_prefix("sha256:")
                    .expect("a catalog hash"),
            )
    };
    let published = directory(root);
    fs::create_dir_all(&published).expect("the generation's directory in the fixture's store");
    for entry in fs::read_dir(directory(staging.path())).expect("the staged generation") {
        let entry = entry.expect("a staged file");
        fs::copy(entry.path(), published.join(entry.file_name())).expect("copy the staged file");
    }
    generation
}

/// A sequence as the ledger's tables store it: its top bit flipped (the ledger's `encode`), so
/// that the signed column orders sequences as the numbers they are. A statement on the run index
/// names a sequence so; one less in this form is still one sequence less.
pub(super) fn stored(sequence: u64) -> i64 {
    (sequence ^ (1_u64 << 63)) as i64
}

/// Runs `statements` on the closed root's database: the run index as a test leaves it. They name
/// sequences as the table stores them (`stored`).
pub(super) fn rewrite_run_index(root: &TempDir, statements: &[String]) {
    let database = RuntimeDatabase::open_existing(root.path(), false).expect("the root's database");
    let connection = database
        .connection(DatabaseLocation::OpenExistingDatabase.location())
        .expect("the root's connection");
    for statement in statements {
        connection
            .execute(statement, [])
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }
}

/// Holds the run index's fill of a writer opened on `root` from now on (a clock that parks every
/// wait), so that the index stays as the test left it; dropped once the host is closed.
fn hold_fill(root: &TempDir) -> LedgerRunFactsClockGate {
    LedgerRunFactsClockGate::arm(
        root.path(),
        SteppingScrubClock::new() as Arc<dyn LedgerScrubClock>,
    )
    .expect("hold the index's fill")
}

/// The Runtime host on `root`, the tests' shared configuration changed by `configure`.
fn start(
    root: &TempDir,
    configure: impl FnOnce(RuntimeHostConfig) -> RuntimeHostConfig,
) -> RuntimeHost {
    RuntimeHost::start(
        configure(config(root).with_frame_cleaner_held_for_test()),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            scale_instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("the Runtime host starts")
}

/// A Lab client of the Runtime on `root`.
fn connect_lab(root: &TempDir) -> RuntimeClient {
    RuntimeClient::connect(RuntimeClientConfig::new(
        root.path(),
        RuntimeChannel::Lab,
        EventActor::Lab,
        EventSource::Lab,
    ))
    .expect("a Lab client")
}

/// A first page of the window `since..until` on every instance, as many rows as a page holds.
fn request(since: u64, until: Option<u64>) -> QueryRunsRequest {
    QueryRunsRequest {
        instance_id: None,
        since_unix_ms: since,
        until_unix_ms: until,
        cursor: None,
        limit: MAX_QUERY_RUNS_ROWS,
        states: Vec::new(),
        dispatch: None,
        task_prefix: None,
        package_prefix: None,
        with_reclaimed: false,
    }
}

/// A run list status as a `QueryRuns` row carries it: the brief status without its schema.
fn brief(status: &ContainedRunStatus) -> RunBriefStatus {
    RunBriefStatus {
        request_id: status.request_id.expect("a listed run's request"),
        correlation_id: status.correlation_id,
        run_id: status.run_id,
        task_id: status.task_id,
        instance_id: status.instance_id,
        dispatch: status.dispatch,
        origin: status.origin,
        package_label: status.package_label.clone(),
        recovery_package_labels: status.recovery_package_labels.clone(),
        external: status.external.clone(),
        state: status.state,
        terminal: status.terminal.clone(),
        lease: status.lease,
        evidence: status.evidence,
    }
}

/// `page`'s rows are the runs today's run list lists in the window at the page's snapshot,
/// ordered at or after `from`, field by field, and say what the fixture made each show.
fn assert_rows_are_the_run_list(
    client: &RuntimeClient,
    page: &QueryRunsPage,
    fixture: &Fixture,
    from: u64,
) {
    let listed = client
        .list_contained_runs(
            SINCE,
            Some(UNTIL),
            &RunListFilter::default(),
            Some(RunListPosition {
                snapshot_ledger_position: page.snapshot_ledger_position,
                before_sequence: u64::MAX,
            }),
            usize::from(MAX_QUERY_RUNS_ROWS),
            unreached_deadline(),
        )
        .expect("the run list at the page's snapshot");
    assert!(!listed.incomplete && listed.next.is_none(), "{listed:?}");
    assert_eq!(
        listed.snapshot_ledger_position,
        page.snapshot_ledger_position
    );
    let listed = listed
        .runs
        .iter()
        .filter(|run| run.order_sequence >= from)
        .collect::<Vec<_>>();
    assert_eq!(page.rows.len(), listed.len(), "{page:?} {listed:?}");
    for (row, run) in page.rows.iter().zip(&listed) {
        assert!(
            run.status.progress.is_none() && run.status.external_probes.is_empty(),
            "a brief status: {run:?}"
        );
        assert_eq!(row.status, brief(&run.status), "{row:?} {run:?}");
        assert_eq!(row.catalog_task_id, run.catalog_task_id, "{row:?}");
        assert_eq!(row.order_sequence, run.order_sequence, "{row:?}");
        assert_eq!(row.first_fact_unix_ms, run.first_fact_unix_ms, "{row:?}");
        assert_eq!(row.terminal_unix_ms, run.terminal_unix_ms, "{row:?}");
    }
    let shown = page
        .rows
        .iter()
        .map(|row| WindowRow {
            request: row.status.request_id,
            order: row.order_sequence,
            settled: row.settled,
            opened: row.opened_in_window,
        })
        .collect::<Vec<_>>();
    let made = fixture
        .runs
        .iter()
        .copied()
        .filter(|run| run.order >= from)
        .collect::<Vec<_>>();
    assert_eq!(shown, made);
}

#[test]
fn s4b_a_complete_coverage_answers_each_row_as_the_run_list_does_field_by_field() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let page = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("the window's page");
    assert_eq!(
        page.coverage.state,
        QueryRunsCoverageState::Complete,
        "{page:?}"
    );
    assert!(page.next.is_none(), "{page:?}");
    assert_eq!(page.rows.len(), fixture.runs.len(), "{page:?}");
    assert_rows_are_the_run_list(&client, &page, &fixture, 0);
    // Scheduled runs carry their policy task id, runs by hand none.
    assert_eq!(
        page.rows
            .iter()
            .map(|row| row.catalog_task_id.as_deref())
            .collect::<Vec<_>>(),
        vec![None, None, Some(POLICY_TASK), None, None, Some(POLICY_TASK)]
    );
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn s4b_b_partial_and_unavailable_coverage_come_as_the_ledger_answers_them() {
    // The index starts at r4's admission, after the window's first record: `partial`, r6, r5 and
    // r4 listed, as the run list lists them. The start is written as the table stores it: a bare
    // number reads back as a start past the head, an extent the writer open does not trust and
    // resets to start after the head.
    let fixture = seeded_root();
    let from = fixture.runs[2].order;
    rewrite_run_index(
        &fixture.root,
        &[
            format!(
                "UPDATE ledger_run_facts_extent SET from_sequence={} WHERE singleton=1",
                stored(from)
            ),
            format!(
                "DELETE FROM ledger_run_facts WHERE sequence<{}",
                stored(from)
            ),
        ],
    );
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let page = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("a partial page is no failure");
    assert_eq!(
        page.coverage,
        QueryRunsCoverage {
            state: QueryRunsCoverageState::Partial,
            from_sequence: Some(from),
        },
        "{page:?}"
    );
    assert!(page.next.is_none(), "{page:?}");
    assert_eq!(page.rows.len(), 3, "{page:?}");
    assert_rows_are_the_run_list(&client, &page, &fixture, from);
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);

    // The index ends before the snapshot (no row of it, an extent that ends at 0, one less than its
    // stored start 1): `unavailable`, no row, no first sequence, no `next`.
    let fixture = seeded_root();
    rewrite_run_index(
        &fixture.root,
        &[
            "UPDATE ledger_run_facts_extent SET through_sequence=from_sequence-1 WHERE singleton=1"
                .to_owned(),
            "DELETE FROM ledger_run_facts".to_owned(),
        ],
    );
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let page = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("an unavailable page is no failure");
    assert_eq!(
        page.coverage,
        QueryRunsCoverage {
            state: QueryRunsCoverageState::Unavailable,
            from_sequence: None,
        },
        "{page:?}"
    );
    assert!(page.rows.is_empty() && page.next.is_none(), "{page:?}");
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s4b_c_a_spent_budget_ends_each_page_with_next_and_the_pages_join_to_the_whole() {
    let fixture = seeded_root();
    // The reads' clock stands still until `step` moves it, then moves a millisecond each read: a
    // page read before is never cut; one read after has spent its budget at once. It reads its
    // first examined run past the budget all the same and ends with `next` at the next run it
    // would have to read (contracts/global-ledger-query.md, "QueryRuns by the run index"). To place
    // a run it may have to read another: r2, ordered by its entry, waits for r1, met by its
    // admission after that entry. A run read so is placed without another read, so a page may hold
    // more than one row.
    let step = Arc::new(AtomicU64::new(0));
    let clock: LedgerMonotonicClock = {
        let step = Arc::clone(&step);
        let now = AtomicU64::new(0);
        Arc::new(move || now.fetch_add(step.load(Ordering::SeqCst), Ordering::SeqCst))
    };
    let host = start(&fixture.root, |config| {
        config.with_ledger_read_budget_for_test(Duration::from_millis(1), clock)
    });
    let client = connect_lab(&fixture.root);
    let whole = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("the page read without a budget");
    assert!(whole.next.is_none(), "{whole:?}");
    assert_eq!(whole.rows.len(), fixture.runs.len(), "{whole:?}");

    step.store(1, Ordering::SeqCst);
    let snapshot = whole.snapshot_ledger_position;
    let mut cursor = QueryRunsCursor {
        snapshot_ledger_position: snapshot,
        before_sequence: snapshot,
    };
    let mut joined = Vec::new();
    let mut pages = 0;
    loop {
        let page = client
            .query_runs(QueryRunsRequest {
                cursor: Some(cursor),
                ..request(SINCE, Some(UNTIL))
            })
            .expect("a page the budget ends");
        pages += 1;
        assert!(pages <= fixture.runs.len(), "the pages end: {page:?}");
        assert_eq!(page.snapshot_ledger_position, snapshot, "{page:?}");
        // Every page goes past its cursor.
        let Some(last) = page.rows.last().map(|row| row.order_sequence) else {
            panic!("a page past its cursor holds a row: {page:?}");
        };
        joined.extend_from_slice(&page.rows);
        match page.next {
            Some(next) => {
                // The budget ended it, not its limit (which holds the whole window): short of the
                // rows left, with `next` at its last row.
                assert!(
                    joined.len() < whole.rows.len(),
                    "a page cut short: {page:?}"
                );
                assert_eq!(
                    next,
                    QueryRunsCursor {
                        snapshot_ledger_position: snapshot,
                        before_sequence: last,
                    },
                    "{page:?}"
                );
                cursor = next;
            }
            None => break,
        }
    }
    assert!(pages > 1, "the budget ended the pages: {pages}");
    assert_eq!(joined, whole.rows, "the pages join to the whole");
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn s4b_d_a_wrong_request_is_refused_and_a_connection_bound_to_the_console_answered() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let wrong = QueryRunsRequest {
        limit: 0,
        ..request(SINCE, Some(UNTIL))
    };

    // runtime-client sends no request the contract refuses.
    let error = client
        .query_runs(wrong.clone())
        .expect_err("a limit of 0 is refused");
    assert_eq!(
        error.outcome().code().as_str(),
        "runtime_request_invalid",
        "{error:?}"
    );
    assert!(
        error.received_receipt().is_none(),
        "nothing was sent: {error:?}"
    );

    // The Runtime denies it at its door when it comes anyway.
    let mut cli = TestClient::connect(&host);
    let valid = cli.request(RuntimeOperation::QueryRuns {
        request: Box::new(request(SINCE, Some(UNTIL))),
    });
    let mut sent = serde_json::to_value(&valid).expect("the request's JSON");
    sent["operation"]["request"] =
        serde_json::to_value(&wrong).expect("the refused request's JSON");
    let sent: RuntimeRequest =
        serde_json::from_value(sent).expect("a request the contract refuses still decodes");
    let receipt = cli.send(&sent);
    assert_eq!(receipt.state(), RuntimeReceiptState::Denied, "{receipt:?}");
    assert_eq!(
        receipt.outcome().code().as_str(),
        "invalid_query_runs",
        "{receipt:?}"
    );

    // The Lab's connection is answered.
    let page = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("the Lab's page");
    assert_eq!(page.rows.len(), fixture.runs.len(), "{page:?}");

    // Workflow #468 S5 (adapted; the coordinator's ruling of 12-20): the kind is on the UI list
    // since 0.12.181, and a connection bound to the console is answered the page the Lab's is. Both
    // read at the Lab page's snapshot, before it: every run of the window is ordered before the
    // records the host appended at its start.
    let snapshot = page.snapshot_ledger_position;
    let at_snapshot = QueryRunsRequest {
        cursor: Some(QueryRunsCursor {
            snapshot_ledger_position: snapshot,
            before_sequence: snapshot,
        }),
        ..request(SINCE, Some(UNTIL))
    };
    let mut console = TestClient::connect(&host);
    let bind = console.request(RuntimeOperation::BindChannel {
        channel: RuntimeChannel::Ui,
        via: None,
        initiator: None,
    });
    assert_eq!(console.send(&bind).state(), RuntimeReceiptState::Completed);
    let answered = console.send(&console.request(RuntimeOperation::QueryRuns {
        request: Box::new(at_snapshot.clone()),
    }));
    assert_eq!(
        (answered.state(), answered.channel()),
        (RuntimeReceiptState::Completed, Some(RuntimeChannel::Ui)),
        "{answered:?}"
    );
    let Some(RuntimeResult::RunsQueried { page: on_ui }) = answered.result() else {
        panic!("the console's page: {answered:?}");
    };
    let on_lab = client
        .query_runs(at_snapshot)
        .expect("the Lab's page at that snapshot");
    assert_eq!(on_lab.rows, page.rows, "{on_lab:?}");
    assert_eq!(**on_ui, on_lab);
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn s4b_e_a_run_with_two_dispatch_intents_refuses_the_page_with_the_ledgers_code() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let error = client
        .query_runs(request(TWICE_SINCE, None))
        .expect_err("r7's two dispatch intents refuse its page");
    assert_eq!(
        error.host_failure(),
        Some(("ledger_run_inconsistent", "query_runtime_runs")),
        "{error:?}"
    );
    assert_eq!(
        error.received_receipt().map(RuntimeReceipt::state),
        Some(RuntimeReceiptState::Denied),
        "{error:?}"
    );
    // The window before it is answered.
    let page = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect("the window without r7");
    assert_eq!(page.rows.len(), fixture.runs.len(), "{page:?}");
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn s4b_f_a_window_past_the_bound_is_refused_whole_and_a_narrower_one_answered() {
    let fixture = seeded_root();
    // The window from r1's intent on holds the index's rows of r1 to r7: more than two.
    let host = start(&fixture.root, |config| {
        config.with_query_runs_window_rows_for_test(2)
    });
    let client = connect_lab(&fixture.root);
    let error = client
        .query_runs(request(SINCE, Some(UNTIL)))
        .expect_err("a window past the bound");
    assert_eq!(
        error.host_failure(),
        Some(("query_runs_window_too_wide", "query_runtime_runs")),
        "{error:?}"
    );
    assert_eq!(
        error.received_receipt().map(RuntimeReceipt::state),
        Some(RuntimeReceiptState::Denied),
        "{error:?}"
    );
    // A window after the fixture holds none of its rows: answered.
    let page = client
        .query_runs(request(AFTER_FIXTURE, None))
        .expect("a narrower window");
    assert_eq!(
        page.coverage.state,
        QueryRunsCoverageState::Complete,
        "{page:?}"
    );
    assert!(page.rows.is_empty() && page.next.is_none(), "{page:?}");
    drop(client);
    host.close().expect("close the Runtime host");
}
