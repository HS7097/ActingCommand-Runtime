// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S5 (the coordinator's ruling of 12-20; contracts/global-ledger-query.md, "The Lab's
// readers"): the Lab's three run readers ask the Runtime's run index (`QueryRuns`) and read one
// question one way. On a real Runtime host started on a closed formal root whose ledger holds two
// instances' runs, interleaved (S4b's fixture without its run of two dispatch intents), each reader
// called as the Lab calls it (`runs`' read, `diagnose`'s read, `report export`'s Runtime source):
// - (a) Under a complete coverage the three readers answer from the index: `runs` with no warning,
//   its rows those of runtime-client's run list at the page's snapshot and its cursor `r2`, and
//   the same on a client bound to the console's entry (`QueryRuns` on the UI list);
//   `diagnose`'s `runs` and `runs_grouped`, and each instance's listing of `report export`, without
//   the warning. With the index then covering nothing (its fill held), the same questions are read
//   run by run with `run_index_not_covering`, and the three answers are the index's: the same rows
//   in the same order (a run status's snapshot aside), `runs`' cursor `r1`.
// - (b) An index that starts after the window's first record sends each reader's whole question the
//   old way: every run of the window answered, the warning naming the index's first sequence
//   (`ledger_sequence`), and `report export`'s the instance.
// - (c) An `r2` cursor whose window the index no longer covers is refused,
//   `run_index_coverage_changed`, with no row; the question asked again from its first page is read
//   the old way.
// - (d) `package` and `task_prefix` each keep their runs, and both together the runs both keep, on
//   the index and, with the warning, the old way.
// - (e) A window that holds more rows of the run index than the host's bound is refused as the
//   Runtime refuses it, `query_runs_window_too_wide` of `query_runtime_runs`, by the three readers.
// - (f) An `r1` cursor goes on run by run: its pages join to the window's runs, with no warning.
// - (g) (the coordinator's ruling of 12-20 on the review, the first) Read the old way, `package`
//   reads on: with the runs it keeps in three pages of the run list, one page of `runs` holds
//   `limit` of them, cut after its `limit`-th with the rest on the next page; with the deadline
//   reached between the run list's pages, the page is `incomplete` with what it kept, and the next
//   page goes on from there: the pages join to the runs it keeps, none lost or given twice.
// - (h) (the same ruling, the second) A run index whose row names another run than its record's:
//   the first page denied `ledger_index_mismatch` sends `runs` and `diagnose` the old way, the
//   warning caused by that denial; an `r2` cursor's page so denied is `run_index_coverage_changed`
//   caused by it.
// - Workflow #467 RPT-2 (contracts/problem-report.md, the view `run`): `report export`'s Runtime
//   source reads each run of the window by its request id and by its run id alone, whatever it
//   ended with, as its instance's listing holds it; an instance the status does not list is named
//   by its id, and an id no run has is `run_unknown`.
//
// Real formal roots, fixed record times, no sleep; the readers' deadline is the never reached one,
// but (g)'s clock that stands at the deadline.

use super::lean_scale::{OWNER, SALT, formal_root, scale_instance_id};
use super::*;
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CATALOG_GENERATIONS_DIRECTORY, CATALOG_STORE_PATH, ClientPayloadDraft,
    CommandPayloadDraft, EventAction, EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft,
    IssuedInstanceId, PolicyDispatchEventData, PolicyPayloadDraft, PolicyReasonRecord, RequestId,
    RuntimeChannel, TaskPayloadDraft,
};
use actingcommand_lab_ops::codes::ReportPartReason;
use actingcommand_lab_ops::diagnose::{
    self, Clock, DiagnoseRequest, Diagnosis, Section, SuspensionReport, SystemClock,
};
use actingcommand_lab_ops::overview::Warning;
use actingcommand_lab_ops::report::{
    CANDIDATES_PER_INSTANCE, Instance, Listed, Missed, RuntimeSource, Source, Which, Window,
};
use actingcommand_lab_ops::run_list::{self, RunsAnswer, RunsRequest};
use actingcommand_ledger::{
    LedgerMaintenance, LedgerRunFactsClockGate, LedgerScrubClock, Sha256SecretFingerprinter,
    SteppingScrubClock,
};
use actingcommand_runtime_client::{
    RunListFilter, RunListPosition, RuntimeClient, RuntimeClientConfig,
};
use actingcommand_runtime_database::{DatabaseLocation, MaintenanceLimits, RuntimeDatabase};
use serde_json::{Value, json};

// The fixture's times: the window is `SINCE..UNTIL`; a run before it starts at `T`.
const T: u64 = 1_752_147_200_000;
pub(super) const SINCE: u64 = T + 100;
pub(super) const UNTIL: u64 = T + 10_000;
// The readers' now: after every record of the fixture, within a week of `SINCE`.
const NOW: u64 = T + 30_000;
// A neutral policy task id, package, task label and page, and prefixes of the first two.
const POLICY_TASK: &str = "neutral.daily.collect";
const TASK_PREFIX: &str = "neutral.daily";
const MAIN: &str = "neutral.main";
const MAIN_PREFIX: &str = "neutral.ma";
const OTHER_PREFIX: &str = "neutral.mb";
// A neutral package `MAIN_PREFIX` does not keep.
const SIDE: &str = "neutral.side";
// A run id no run of the fixture has, for a row of the run index that names none of them.
const UNMATCHED_RUN: &str = "run_00000000000000000000000000000468";
const TASK_LABEL: &str = "fixture-task-468-s5";
const HOME: &str = "neutral/home";
// A registered code of a failed terminal.
const FAILED_CODE: &str = "capture_failed";
// The alias `report export`'s listing names an instance by.
const ALIAS: &str = "neutral.listed";
// The window's runs by their place in `Fixture::runs`, newest first.
pub(super) const R6: usize = 0;
pub(super) const R5: usize = 1;
pub(super) const R4: usize = 2;
pub(super) const R3: usize = 3;
pub(super) const R2: usize = 4;
pub(super) const R1: usize = 5;

/// One run of the fixture: its links.
#[derive(Clone)]
pub(super) struct Run {
    pub(super) request: RequestId,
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
pub(super) struct Records {
    pub(super) ledger: GlobalLedger,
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

    pub(super) fn instance(&self) -> IssuedInstanceId {
        self.ids.mint_instance_id().expect("instance")
    }

    pub(super) fn run(&self, instance: IssuedInstanceId) -> Run {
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
    pub(super) fn by_hand(&mut self, run: &Run) -> PersistedEvent {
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
            decision_id: format!("decision:gate-468-s5-{index}"),
            task_id: POLICY_TASK.to_owned(),
            instance_id: "instance:gate-468-s5".to_owned(),
            operation_id: "operation:gate-468-s5".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
            reason_chain_id: format!("reason:gate-468-s5-{index}"),
            reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
            catalog_hash: self.catalog.catalog_hash().to_owned(),
            catalog_version: self.catalog.catalog_version(),
            input_ledger_position: 1,
            fact_snapshot_id: format!("snapshot:gate-468-s5-{index}"),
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

    pub(super) fn fact(&mut self, run: &Run, fact: TaskSemanticFact) -> PersistedEvent {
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
    pub(super) fn admitted(&mut self, run: &Run) -> PersistedEvent {
        self.admitted_as(run, MAIN)
    }

    /// `run`'s main admission of `package`.
    fn admitted_as(&mut self, run: &Run, package: &str) -> PersistedEvent {
        self.fact(
            run,
            TaskSemanticFact::PackageAdmitted {
                package_label: package.to_owned(),
                task_label: TASK_LABEL.to_owned(),
                response_deadline_monotonic_ms: None,
                content_hash: None,
                variables: None,
            },
        )
    }

    /// `run`'s terminal ending as `outcome`; a failure carries `FAILED_CODE` and a cancellation the
    /// Runtime's code of a cancelled task: a terminal that is no success names its code.
    pub(super) fn ended(&mut self, run: &Run, outcome: TaskOutcome) -> PersistedEvent {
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
/// listing fact in the window) and what the two prefixes read of it.
#[derive(Debug, Clone, Copy)]
pub(super) struct WindowRow {
    pub(super) request: RequestId,
    order: u64,
    /// Its main admission of `MAIN`: `package` keeps it.
    admitted: bool,
    /// Its dispatch intent of `POLICY_TASK`: `task_prefix` keeps it.
    scheduled: bool,
}

/// A closed formal root holding the fixture, its window's runs, newest first, and its two
/// instances.
pub(super) struct Fixture {
    pub(super) root: TempDir,
    pub(super) runs: Vec<WindowRow>,
    x: InstanceId,
    y: InstanceId,
}

impl Fixture {
    /// The requests of the runs at `places` of [`Self::runs`], as the readers' rows give them.
    fn requests(&self, places: &[usize]) -> Vec<Value> {
        places
            .iter()
            .map(|place| json!(self.runs[*place].request))
            .collect()
    }

    /// The requests of the window's runs `keep` keeps, newest first.
    fn kept(&self, keep: impl Fn(&WindowRow) -> bool) -> Vec<Value> {
        self.runs
            .iter()
            .filter(|run| keep(run))
            .map(|run| json!(run.request))
            .collect()
    }
}

/// S4b's fixture, on instances X and Y, without its run of two dispatch intents:
/// - r0 on X, by hand, a whole run before the window;
/// - r1 on X, scheduled, and r2 on Y, by hand and failed, their records interleaved;
/// - r3 on Y, by hand, failed after two entry checks and before any admission;
/// - r4 on X, scheduled, cancelled, with no entry check;
/// - r5 on Y, by hand, its entry check in the window, its admission at `UNTIL` and its terminal
///   after it;
/// - r6 on X, by hand, stopped in its entry phase, the last run of X.
///
/// Every dispatch intent pins the generation `published_generation` puts in the root's catalog
/// store; the ledger holds the fixture's records alone.
pub(super) fn seeded_root() -> Fixture {
    let root = TempDir::new().expect("the state root");
    let (mut records, database) = open_records(&root);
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
    records.ledger.close().expect("close the fixture's writer");
    drop(database);

    let row = |run: &Run, order, admitted, scheduled| WindowRow {
        request: run.request,
        order,
        admitted,
        scheduled,
    };
    Fixture {
        root,
        runs: vec![
            row(&r6, r6_order, false, false),
            row(&r5, r5_order, true, false),
            row(&r4, r4_order, true, true),
            row(&r3, r3_order, false, false),
            row(&r2, r2_order, true, false),
            row(&r1, r1_order, true, true),
        ],
        x: *x.transport(),
        y: *y.transport(),
    }
}

/// A writer of the formal root made in `root`, its dispatch intents pinning the generation
/// `published_generation` puts in the root's catalog store, and the State database it writes; the
/// fixture closes the writer and drops the database once its records are appended.
pub(super) fn open_records(root: &TempDir) -> (Records, Arc<RuntimeDatabase>) {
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
    (Records::new(ledger, catalog), database)
}

/// The coordinator's ruling of 12-20 on the review (the first): the main packages of nine runs by
/// hand on one instance, the oldest first, each whole in the window (its entry check, its main
/// admission and its success). Newest first and three at a time, as the old way reads them for a
/// page of three, `MAIN`'s runs fall one in the first three, one in the second and two in the
/// third.
const PACKAGED: [&str; 9] = [MAIN, SIDE, MAIN, SIDE, MAIN, SIDE, SIDE, MAIN, SIDE];

/// A closed formal root holding the runs of [`PACKAGED`], and the requests of `MAIN`'s runs,
/// newest first.
fn packaged_root() -> (TempDir, Vec<Value>) {
    let root = TempDir::new().expect("the state root");
    let (mut records, database) = open_records(&root);
    let x = records.instance();
    records.set_time(SINCE);
    let mut kept = Vec::new();
    for package in PACKAGED {
        let run = records.run(x);
        records.by_hand(&run);
        records.entry(&run);
        records.admitted_as(&run, package);
        records.ended(&run, TaskOutcome::Success);
        if package == MAIN {
            kept.push(json!(run.request));
        }
    }
    records.ledger.close().expect("close the fixture's writer");
    drop(database);
    kept.reverse();
    (root, kept)
}

/// The catalog generation the fixture's dispatch intents pin, published in `root`'s catalog store
/// as a Runtime publishes it (S4b's: a start loads the generation every intent names, and the
/// staging host's records stay out of `root`'s ledger).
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

/// A sequence as the ledger's tables store it: its top bit flipped (the ledger's `encode`).
pub(super) fn stored(sequence: u64) -> i64 {
    (sequence ^ (1_u64 << 63)) as i64
}

/// Runs `statements` on the closed root's database: the run index as a test leaves it.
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

/// The closed root's run index made to start at `from`, after the window's first record: a page
/// of the window is `partial` from `from` on.
fn index_from(root: &TempDir, from: u64) {
    rewrite_run_index(
        root,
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
}

/// The closed root's run index made to cover nothing (no row, an extent that ends before its
/// start): every page is `unavailable`.
pub(super) fn index_of_nothing(root: &TempDir) {
    rewrite_run_index(
        root,
        &[
            "UPDATE ledger_run_facts_extent SET through_sequence=from_sequence-1 WHERE singleton=1"
                .to_owned(),
            "DELETE FROM ledger_run_facts".to_owned(),
        ],
    );
}

/// The closed root's row of the run index at `sequence` made to name `UNMATCHED_RUN`, not the run
/// its record is of: a page that meets the row is denied `ledger_index_mismatch` (until the scrub
/// has the fill reset the index, which `hold_fill` holds).
fn unmatched_row(root: &TempDir, sequence: u64) {
    rewrite_run_index(
        root,
        &[format!(
            "UPDATE ledger_run_facts SET run_id='{UNMATCHED_RUN}' WHERE sequence={}",
            stored(sequence)
        )],
    );
}

/// Holds the run index's fill of a writer opened on `root` from now on, so that the index stays as
/// the test left it; dropped once the host is closed.
pub(super) fn hold_fill(root: &TempDir) -> LedgerRunFactsClockGate {
    LedgerRunFactsClockGate::arm(
        root.path(),
        SteppingScrubClock::new() as Arc<dyn LedgerScrubClock>,
    )
    .expect("hold the index's fill")
}

/// The Runtime host on `root`, the tests' shared configuration changed by `configure`.
pub(super) fn start(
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
pub(super) fn connect_lab(root: &TempDir) -> RuntimeClient {
    RuntimeClient::connect(RuntimeClientConfig::new(
        root.path(),
        RuntimeChannel::Lab,
        EventActor::Lab,
        EventSource::Lab,
    ))
    .expect("a Lab client")
}

/// A client of the Runtime on `root` bound to the console's entry, `ui`.
pub(super) fn connect_ui(root: &TempDir) -> RuntimeClient {
    RuntimeClient::connect(RuntimeClientConfig::new(
        root.path(),
        RuntimeChannel::Ui,
        EventActor::Ui,
        EventSource::Ui,
    ))
    .expect("a client bound to ui")
}

/// `runs` of the window on every instance, at most `limit` rows, nothing else asked.
pub(super) fn asked(limit: u64) -> RunsRequest {
    RunsRequest {
        instance: None,
        since_unix_ms: Some(SINCE),
        until_unix_ms: Some(UNTIL),
        task_prefix: None,
        package_prefix: None,
        dispatch: None,
        state: None,
        limit,
        cursor: None,
    }
}

/// `runs`' read of `request`, as the Lab's row reads it.
fn runs(client: &RuntimeClient, request: &RunsRequest) -> Result<RunsAnswer, run_list::Failure> {
    run_list::read(client, request, NOW, unreached_deadline())
}

/// `runs`' answer, which must be one.
pub(super) fn answered(client: &RuntimeClient, request: &RunsRequest) -> RunsAnswer {
    runs(client, request).unwrap_or_else(|failure| panic!("the run list: {}", failure.outcome()))
}

/// `runs`' refusal, which must be one.
fn refused(client: &RuntimeClient, request: &RunsRequest) -> Outcome {
    match runs(client, request) {
        Ok(answer) => panic!("answered: {}", answer.render(answer.row_count())),
        Err(failure) => failure.outcome(),
    }
}

/// `runs`' answer rendered whole, as the command line prints it.
pub(super) fn whole(answer: &RunsAnswer) -> Value {
    answer.render(answer.row_count())
}

/// The requests of `answer`'s rows, in order.
fn listed(answer: &RunsAnswer) -> Vec<Value> {
    whole(answer)["runs"]
        .as_array()
        .expect("the rows")
        .iter()
        .map(|row| row["request_id"].clone())
        .collect()
}

/// `answer`'s next cursor, when it has one.
fn next_cursor(answer: &RunsAnswer) -> Option<String> {
    whole(answer)["next_cursor"].as_str().map(str::to_owned)
}

/// The codes of `warnings`, in order.
pub(super) fn codes(warnings: &[Outcome]) -> Vec<&str> {
    warnings
        .iter()
        .map(|warning| warning.code().as_str())
        .collect()
}

/// The diagnosis of the window from `SINCE` on every instance, as the Lab's row reads it. No
/// installation holds the test, so no `actingd suspended` child is started.
fn diagnosed(client: &RuntimeClient) -> Diagnosis {
    let deadline = unreached_deadline();
    let request = DiagnoseRequest {
        instance: None,
        task_id: None,
        since_unix_ms: Some(SINCE),
    };
    let report = SuspensionReport::start(None, deadline);
    diagnose::read(
        client,
        &request,
        SINCE,
        report,
        None,
        deadline,
        &SystemClock,
    )
    .unwrap_or_else(|failure| panic!("the diagnosis: {}", failure.outcome()))
    .0
}

/// A diagnosis's warnings as outcomes.
fn diagnosis_warnings(diagnosis: &Diagnosis) -> Vec<Outcome> {
    diagnosis
        .warnings
        .iter()
        .map(|warning| match warning {
            Warning::Outcome(outcome) => outcome.clone(),
            Warning::Runtime(error) => error.outcome(),
        })
        .collect()
}

/// A diagnosis's `runs`, each run status's snapshot set aside: two hosts read the same runs at
/// two snapshots.
fn diagnosed_runs(diagnosis: &Diagnosis) -> Vec<Value> {
    diagnosis
        .runs
        .iter()
        .map(|run| {
            let mut run = run.clone();
            run["evidence"]["snapshot_ledger_position"] = json!(0);
            run
        })
        .collect()
}

/// `report export`'s listing of the failed and unfinished runs of `instance` in the window, as its
/// Runtime source reads it.
fn unfinished(client: &RuntimeClient, instance: InstanceId) -> Result<Listed, Missed> {
    RuntimeSource::new(client, unreached_deadline()).runs(
        &Instance {
            alias: ALIAS.to_owned(),
            id: Some(instance),
        },
        Window {
            since_unix_ms: SINCE,
            until_unix_ms: Some(UNTIL),
        },
        Which::Unfinished,
        CANDIDATES_PER_INSTANCE,
    )
}

/// The requests of a listing's runs, in order.
fn listed_runs(listed: &Listed) -> Vec<Value> {
    listed
        .runs
        .iter()
        .map(|run| json!(run.request_id))
        .collect()
}

/// The first sequence a warning or a refusal says the index covers.
fn first_covered(outcome: &Outcome) -> Option<&Value> {
    outcome.value("ledger_sequence")
}

/// The links of a warning or a refusal: each one's relation and code.
fn causes(outcome: &Outcome) -> Vec<(&str, &str)> {
    outcome
        .causes()
        .iter()
        .map(|link| (link.relation().as_str(), link.outcome().code().as_str()))
        .collect()
}

/// A clock that stands at the deadline it holds: `runs` finds the deadline reached at its first
/// check, between the Runtime's first page of a page and its second.
struct AtDeadline(Instant);

impl Clock for AtDeadline {
    fn now(&self) -> Instant {
        self.0
    }
}

#[test]
fn s5_a_complete_coverage_answers_from_the_index_as_the_run_by_run_read_answers() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);

    // `runs`: every run of the window, no warning, the rows runtime-client's run list gives at the
    // page's snapshot, field by field.
    let all = answered(&client, &asked(100));
    assert!(all.warnings().is_empty(), "{:?}", all.warnings());
    assert_eq!(listed(&all), fixture.requests(&[R6, R5, R4, R3, R2, R1]));
    let page = whole(&all);
    assert!(page.get("next_cursor").is_none(), "{page}");
    let snapshot = page["snapshot_ledger_position"]
        .as_u64()
        .expect("the page's snapshot");
    let list = client
        .list_contained_runs(
            SINCE,
            Some(UNTIL),
            &RunListFilter::default(),
            Some(RunListPosition {
                snapshot_ledger_position: snapshot,
                before_sequence: u64::MAX,
            }),
            100,
            unreached_deadline(),
        )
        .expect("the run list at the page's snapshot");
    let rows = page["runs"].as_array().expect("the rows");
    assert_eq!(rows.len(), list.runs.len(), "{page} {list:?}");
    for (row, run) in rows.iter().zip(&list.runs) {
        assert_eq!(row["request_id"], json!(run.status.request_id), "{row}");
        assert_eq!(row["state"], json!(run.status.state), "{row}");
        assert_eq!(row["dispatch"], json!(run.status.dispatch), "{row}");
        assert_eq!(row["origin"], json!(run.status.origin), "{row}");
        assert_eq!(
            row["admitted_at_unix_ms"],
            json!(run.first_fact_unix_ms),
            "{row}"
        );
        assert_eq!(
            row.get("ended_at_unix_ms"),
            run.terminal_unix_ms.map(|ended| json!(ended)).as_ref(),
            "{row}"
        );
        assert_eq!(
            row.get("catalog_task_id"),
            run.catalog_task_id
                .as_ref()
                .map(|task| json!(task))
                .as_ref(),
            "{row}"
        );
        assert_eq!(
            row.get("failure_code"),
            run.status
                .terminal
                .as_ref()
                .and_then(|terminal| terminal.failure_code.as_ref())
                .map(|code| json!(code))
                .as_ref(),
            "{row}"
        );
    }
    let first = answered(&client, &asked(2));
    assert_eq!(listed(&first), fixture.requests(&[R6, R5]));
    let cursor = next_cursor(&first).expect("a cursor to the next page");
    assert!(cursor.starts_with("r2."), "{cursor}");

    // The console's entry (the coordinator's ruling of 12-20: `QueryRuns` on the UI list): `runs`
    // on a client bound to `ui` reads the index too, the same rows, no warning, its cursor `r2`.
    let console = connect_ui(&fixture.root);
    let on_ui = answered(&console, &asked(100));
    assert!(on_ui.warnings().is_empty(), "{:?}", on_ui.warnings());
    assert_eq!(whole(&on_ui)["runs"], page["runs"]);
    let first_on_ui = answered(&console, &asked(2));
    let cursor = next_cursor(&first_on_ui).expect("a cursor to the next page");
    assert!(cursor.starts_with("r2."), "{cursor}");
    drop(console);

    // `diagnose`: its failed and open runs among the 10 most recent, and their groups, without the
    // warning.
    let indexed = diagnosed(&client);
    let warnings = diagnosis_warnings(&indexed);
    assert!(
        !codes(&warnings).contains(&"run_index_not_covering"),
        "{warnings:?}"
    );
    assert!(
        !indexed.incomplete_sections.contains(&Section::Runs)
            && !indexed.incomplete_sections.contains(&Section::RunsGrouped),
        "{:?}",
        indexed.incomplete_sections
    );
    assert_eq!(
        indexed
            .runs
            .iter()
            .map(|run| run["request_id"].clone())
            .collect::<Vec<_>>(),
        fixture.requests(&[R6, R3, R2])
    );
    assert_eq!(indexed.runs_grouped.len(), 2, "{:?}", indexed.runs_grouped);

    // `report export`: each instance's failed and unfinished runs, without the warning.
    let on_x = unfinished(&client, fixture.x).expect("X's listing");
    let on_y = unfinished(&client, fixture.y).expect("Y's listing");
    for listing in [&on_x, &on_y] {
        assert!(
            listing.warning.is_none() && listing.cut.is_none(),
            "{listing:?}"
        );
    }
    assert_eq!(listed_runs(&on_x), fixture.requests(&[R6]));
    assert_eq!(listed_runs(&on_y), fixture.requests(&[R3, R2]));
    drop(client);
    host.close().expect("close the Runtime host");

    // The index then covers nothing: the same questions read run by run, with the warning, answer
    // the same.
    index_of_nothing(&fixture.root);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let old_way = answered(&client, &asked(100));
    let warnings = old_way.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert_eq!(first_covered(&warnings[0]), None, "{:?}", warnings[0]);
    assert_eq!(whole(&old_way)["runs"], page["runs"]);
    let first = answered(&client, &asked(2));
    assert_eq!(listed(&first), fixture.requests(&[R6, R5]));
    let cursor = next_cursor(&first).expect("a cursor to the next page");
    assert!(cursor.starts_with("r1."), "{cursor}");

    let listed_way = diagnosed(&client);
    let warnings = diagnosis_warnings(&listed_way);
    assert!(
        codes(&warnings).contains(&"run_index_not_covering"),
        "{warnings:?}"
    );
    assert_eq!(diagnosed_runs(&listed_way), diagnosed_runs(&indexed));
    assert_eq!(listed_way.runs_grouped, indexed.runs_grouped);

    for (instance, by_index) in [(fixture.x, &on_x), (fixture.y, &on_y)] {
        let listing = unfinished(&client, instance).expect("the listing the old way");
        let warning = listing.warning.as_ref().expect("the warning");
        assert_eq!(warning.code().as_str(), "run_index_not_covering");
        assert_eq!(warning.value("alias"), Some(&json!(ALIAS)), "{warning:?}");
        assert_eq!(
            format!("{:?}", listing.runs),
            format!("{:?}", by_index.runs)
        );
        assert!(listing.cut.is_none(), "{listing:?}");
    }
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_b_a_partial_index_sends_the_whole_question_the_old_way_naming_its_first_sequence() {
    // The index starts at r4's admission, after the window's first record.
    let fixture = seeded_root();
    let from = fixture.runs[R4].order;
    index_from(&fixture.root, from);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);

    // `runs`: every run of the window, r3 to r1 before the index's start among them.
    let all = answered(&client, &asked(100));
    let warnings = all.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert_eq!(first_covered(&warnings[0]), Some(&json!(from)));
    assert_eq!(listed(&all), fixture.requests(&[R6, R5, R4, R3, R2, R1]));

    // `diagnose`: r3 and r2, failed before the index's start, among its runs.
    let diagnosis = diagnosed(&client);
    let warnings = diagnosis_warnings(&diagnosis);
    let warning = warnings
        .iter()
        .find(|warning| warning.code().as_str() == "run_index_not_covering")
        .unwrap_or_else(|| panic!("the warning: {warnings:?}"));
    assert_eq!(first_covered(warning), Some(&json!(from)));
    assert_eq!(
        diagnosis
            .runs
            .iter()
            .map(|run| run["request_id"].clone())
            .collect::<Vec<_>>(),
        fixture.requests(&[R6, R3, R2])
    );

    // `report export`: Y's listing, its runs before the index's start, the warning naming Y.
    let on_y = unfinished(&client, fixture.y).expect("Y's listing");
    let warning = on_y.warning.as_ref().expect("the warning");
    assert_eq!(warning.code().as_str(), "run_index_not_covering");
    assert_eq!(first_covered(warning), Some(&json!(from)));
    assert_eq!(warning.value("alias"), Some(&json!(ALIAS)), "{warning:?}");
    assert_eq!(listed_runs(&on_y), fixture.requests(&[R3, R2]));
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_c_a_cursor_of_the_index_it_no_longer_covers_is_refused_and_the_question_asked_again() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let first = answered(&client, &asked(2));
    let cursor = next_cursor(&first).expect("a cursor to the next page");
    assert!(cursor.starts_with("r2."), "{cursor}");
    drop(client);
    host.close().expect("close the Runtime host");

    index_of_nothing(&fixture.root);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let refusal = refused(
        &client,
        &RunsRequest {
            cursor: Some(cursor),
            ..asked(2)
        },
    );
    assert_eq!(refusal.code().as_str(), "run_index_coverage_changed");
    assert_eq!(first_covered(&refusal), None, "{refusal:?}");

    // Asked again from its first page: read the old way, with the warning.
    let again = answered(&client, &asked(2));
    assert_eq!(codes(&again.warnings()), ["run_index_not_covering"]);
    assert_eq!(listed(&again), fixture.requests(&[R6, R5]));
    let cursor = next_cursor(&again).expect("a cursor to the next page");
    assert!(cursor.starts_with("r1."), "{cursor}");
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_d_package_and_task_prefix_keep_their_runs_alone_and_together_either_way() {
    let fixture = seeded_root();
    let filtered = |task: Option<&str>, package: Option<&str>| RunsRequest {
        task_prefix: task.map(str::to_owned),
        package_prefix: package.map(str::to_owned),
        ..asked(100)
    };
    let cases = [
        (
            "package",
            filtered(None, Some(MAIN_PREFIX)),
            fixture.kept(|run| run.admitted),
        ),
        (
            "task prefix",
            filtered(Some(TASK_PREFIX), None),
            fixture.kept(|run| run.scheduled),
        ),
        (
            "both",
            filtered(Some(TASK_PREFIX), Some(MAIN_PREFIX)),
            fixture.kept(|run| run.admitted && run.scheduled),
        ),
        ("no package", filtered(None, Some(OTHER_PREFIX)), Vec::new()),
    ];
    // The fixture's runs as the prefixes read them.
    assert_eq!(cases[0].2, fixture.requests(&[R5, R4, R2, R1]));
    assert_eq!(cases[1].2, fixture.requests(&[R4, R1]));
    assert_eq!(cases[2].2, cases[1].2);

    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    for (case, request, kept) in &cases {
        let answer = answered(&client, request);
        assert_eq!(&listed(&answer), kept, "{case}");
        assert!(
            answer.warnings().is_empty(),
            "{case}: {:?}",
            answer.warnings()
        );
    }
    drop(client);
    host.close().expect("close the Runtime host");

    // The old way: the same runs, `package` kept by each row's main package, with the warning.
    index_of_nothing(&fixture.root);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    for (case, request, kept) in &cases {
        let answer = answered(&client, request);
        assert_eq!(&listed(&answer), kept, "{case}");
        assert_eq!(
            codes(&answer.warnings()),
            ["run_index_not_covering"],
            "{case}"
        );
    }
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_e_a_window_past_the_bound_is_refused_as_the_runtime_refuses_it() {
    let fixture = seeded_root();
    // The window from r1's intent on holds the index's rows of r1 to r6: more than two.
    let host = start(&fixture.root, |config| {
        config.with_query_runs_window_rows_for_test(2)
    });
    let client = connect_lab(&fixture.root);
    let too_wide = |outcome: &Outcome| {
        outcome.code().as_str() == "query_runs_window_too_wide"
            && outcome.value("operation") == Some(&json!("query_runtime_runs"))
    };

    let refusal = refused(&client, &asked(100));
    assert!(too_wide(&refusal), "{refusal:?}");

    let diagnosis = diagnosed(&client);
    let warnings = diagnosis_warnings(&diagnosis);
    assert!(warnings.iter().any(too_wide), "{warnings:?}");
    assert!(
        diagnosis.incomplete_sections.contains(&Section::Runs)
            && diagnosis
                .incomplete_sections
                .contains(&Section::RunsGrouped),
        "{:?}",
        diagnosis.incomplete_sections
    );
    assert!(
        diagnosis.runs.is_empty() && diagnosis.runs_grouped.is_empty(),
        "{:?}",
        diagnosis.runs
    );

    let missed = unfinished(&client, fixture.y).expect_err("Y's listing is refused");
    assert_eq!(missed.why, ReportPartReason::RuntimeRefused, "{missed:?}");
    assert!(missed.cause.as_ref().is_some_and(too_wide), "{missed:?}");
    drop(client);
    host.close().expect("close the Runtime host");
}

#[test]
fn s5_f_a_cursor_of_the_old_way_goes_on_run_by_run() {
    let fixture = seeded_root();
    let from = fixture.runs[R4].order;
    index_from(&fixture.root, from);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let first = answered(&client, &asked(2));
    let warnings = first.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert_eq!(first_covered(&warnings[0]), Some(&json!(from)));
    let mut joined = listed(&first);
    let mut cursor = next_cursor(&first);
    let mut pages = 1;
    while let Some(at) = cursor {
        assert!(at.starts_with("r1."), "{at}");
        let page = answered(
            &client,
            &RunsRequest {
                cursor: Some(at),
                ..asked(2)
            },
        );
        pages += 1;
        assert!(pages <= fixture.runs.len(), "the pages end");
        assert!(page.warnings().is_empty(), "{:?}", page.warnings());
        joined.extend(listed(&page));
        cursor = next_cursor(&page);
    }
    assert!(pages > 1, "the run list was paged: {pages}");
    assert_eq!(joined, fixture.requests(&[R6, R5, R4, R3, R2, R1]));
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_g_the_old_way_reads_on_for_package_until_the_page_is_full_or_its_deadline() {
    // The old way: the index covers nothing. `MAIN`'s four runs lie in three pages of three of the
    // run list: one, one, two.
    let (root, kept) = packaged_root();
    assert_eq!(kept.len(), 4, "{kept:?}");
    index_of_nothing(&root);
    let held = hold_fill(&root);
    let host = start(&root, |config| config);
    let client = connect_lab(&root);
    let packaged = |cursor: Option<String>| RunsRequest {
        package_prefix: Some(MAIN_PREFIX.to_owned()),
        cursor,
        ..asked(3)
    };

    // One page of `runs` reads the three pages and holds three rows, the third page's second kept
    // run left for the next page, which starts just after the third row.
    let full = answered(&client, &packaged(None));
    assert_eq!(listed(&full), kept[..3].to_vec());
    let page = whole(&full);
    assert!(
        page.get("incomplete").is_none() && page.get("truncated").is_none(),
        "{page}"
    );
    let warnings = full.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert_eq!(first_covered(&warnings[0]), None, "{:?}", warnings[0]);
    let cursor = next_cursor(&full).expect("a cursor after the third row");
    assert!(cursor.starts_with("r1."), "{cursor}");
    let rest = answered(&client, &packaged(Some(cursor)));
    assert_eq!(listed(&rest), kept[3..].to_vec());
    assert_eq!(next_cursor(&rest), None, "the window is read through");
    // A later page of the question says again that it was read the old way, without values.
    let warnings = rest.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert!(warnings[0].values().is_empty(), "{:?}", warnings[0]);

    // The deadline reached after the run list's first page: the page holds the one run it kept,
    // `incomplete`, and the next page goes on after that first page of the run list.
    let deadline = unreached_deadline();
    let short = run_list::read_with_clock(
        &client,
        &packaged(None),
        NOW,
        deadline,
        &AtDeadline(deadline),
    )
    .unwrap_or_else(|failure| panic!("the run list: {}", failure.outcome()));
    assert_eq!(listed(&short), kept[..1].to_vec());
    assert_eq!(whole(&short)["incomplete"], json!(true));
    assert_eq!(
        codes(&short.warnings()),
        ["run_index_not_covering", "call_budget_exhausted"]
    );
    let cursor = next_cursor(&short).expect("a cursor where the page was read to");
    assert!(cursor.starts_with("r1."), "{cursor}");
    let rest = answered(&client, &packaged(Some(cursor)));
    assert_eq!(listed(&rest), kept[1..].to_vec());
    assert_eq!(next_cursor(&rest), None, "the window is read through");
    assert!(whole(&rest).get("incomplete").is_none(), "{}", whole(&rest));
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn s5_h_a_mismatched_index_row_sends_the_first_page_the_old_way_and_refuses_a_later_one() {
    // A cursor of the index, given while its rows matched their records.
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let first = answered(&client, &asked(2));
    assert_eq!(listed(&first), fixture.requests(&[R6, R5]));
    let cursor = next_cursor(&first).expect("a cursor to the next page");
    assert!(cursor.starts_with("r2."), "{cursor}");
    drop(client);
    host.close().expect("close the Runtime host");

    // r4's admission row then names another run: a page that meets it is denied, the index's
    // coverage still complete.
    unmatched_row(&fixture.root, fixture.runs[R4].order);
    let held = hold_fill(&fixture.root);
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let denied = [("caused_by", "ledger_index_mismatch")];

    // A first page so denied (one that examines the window's every run, r4's row among them): the
    // whole question the old way, the warning caused by the denial.
    let all = answered(&client, &asked(100));
    let warnings = all.warnings();
    assert_eq!(codes(&warnings), ["run_index_not_covering"]);
    assert_eq!(first_covered(&warnings[0]), None, "{:?}", warnings[0]);
    assert_eq!(causes(&warnings[0]), denied, "{:?}", warnings[0]);
    assert_eq!(listed(&all), fixture.requests(&[R6, R5, R4, R3, R2, R1]));
    let diagnosis = diagnosed(&client);
    let warnings = diagnosis_warnings(&diagnosis);
    let warning = warnings
        .iter()
        .find(|warning| warning.code().as_str() == "run_index_not_covering")
        .unwrap_or_else(|| panic!("the warning: {warnings:?}"));
    assert_eq!(causes(warning), denied, "{warning:?}");
    assert_eq!(
        diagnosis
            .runs
            .iter()
            .map(|run| run["request_id"].clone())
            .collect::<Vec<_>>(),
        fixture.requests(&[R6, R3, R2])
    );

    // A later page so denied: refused, caused by the denial, no row.
    let refusal = refused(
        &client,
        &RunsRequest {
            cursor: Some(cursor),
            ..asked(2)
        },
    );
    assert_eq!(refusal.code().as_str(), "run_index_coverage_changed");
    assert_eq!(first_covered(&refusal), None, "{refusal:?}");
    assert_eq!(causes(&refusal), denied, "{refusal:?}");
    drop(client);
    host.close().expect("close the Runtime host");
    drop(held);
}

#[test]
fn rpt2_a_run_named_by_either_id_is_its_listings_row() {
    let fixture = seeded_root();
    let host = start(&fixture.root, |config| config);
    let client = connect_lab(&fixture.root);
    let source = RuntimeSource::new(&client, unreached_deadline());
    let mut read = 0;
    for instance in [fixture.x, fixture.y] {
        // The fixture's instances are none of the host's own: the named run says their ids.
        let alias = json!(instance)
            .as_str()
            .expect("an instance id is text")
            .to_owned();
        let listed = source
            .runs(
                &Instance {
                    alias,
                    id: Some(instance),
                },
                Window {
                    since_unix_ms: SINCE,
                    until_unix_ms: Some(UNTIL),
                },
                Which::Any,
                CANDIDATES_PER_INSTANCE,
            )
            .expect("the instance's listing");
        assert!(listed.cut.is_none(), "{listed:?}");
        for row in &listed.runs {
            let run_id = row.run_id.as_deref().expect("the row's run id");
            for id in [row.request_id.as_str(), run_id] {
                let named = source
                    .named(id)
                    .unwrap_or_else(|outcome| panic!("{id}: {outcome}"));
                assert_eq!(format!("{named:?}"), format!("{row:?}"), "{id}");
            }
            read += 1;
        }
    }
    assert_eq!(read, fixture.runs.len());

    let unknown = source
        .named(UNMATCHED_RUN)
        .expect_err("no run of the ledger has this id");
    assert_eq!(unknown.code().as_str(), "run_unknown");
    assert_eq!(unknown.value("run_state"), Some(&json!("not_found")));
    drop(client);
    host.close().expect("close the Runtime host");
}
