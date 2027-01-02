// SPDX-License-Identifier: AGPL-3.0-only

// Workflow #468 S4a (`contracts/global-ledger-query.md`, "QueryRuns by the run index"): the ledger
// answers a `QueryRuns` page in one read transaction, the run index choosing the runs and each
// run's own records giving its row.
// - (a) Under a complete coverage every row is the value set here by hand, newest first by the
//   first listing fact in the window: a scheduled run, a run by hand, a run in its entry phase, a
//   run whose entry check is in the window and whose admission is after it, a run that ended
//   before its admission, two instances whose runs interleave, a scheduled run with no dispatch
//   intent (no policy task id), one whose intent names another policy task, one whose intent links
//   no instance; and a run before the window gives none. The instance, task prefix, package
//   prefix, dispatch and state filters keep the rows by hand, and pages of three join to the whole.
// - (b) An extent that starts after the window's first record is `partial`: the page lists only
//   the runs whose first listing fact in the window is at or after its start, the rows below it
//   left in the table are not read, and the policy task ids, read by the runs' links, are the same.
// - (c) An extent that ends before the snapshot, one past the head and a root without the index's
//   tables are `unavailable`, with no row and no `next`.
// - (d) Under a read budget spent from the start every page examines one run at least and ends
//   with `next`; the pages join to the page read without a budget.
// - (e) The records a page reads are exactly the records of the runs it keeps: runs of another
//   instance, of another package and of the instance's later runs add none; one more run kept
//   adds its records.
// - (f) The Runtime writer's reader pool answers the page the ledger reads at the published head;
//   a request the contract refuses and a cursor past the head are `invalid_query_runs` naming the
//   member; a writer without a pool answers `writer_unavailable`, none fatal.
// - (g) Every statement `QueryRuns` adds, and every history statement it reads with, passes the
//   plan rule; an instance's entry facts are driven by the instance link index with their range.
// - (h) A run whose records are no one run's status (two origins) refuses the page with
//   `ledger_run_inconsistent` naming the anomaly and the run's index record.
// - (i), (j) A scheduled run with two dispatch intents, and one whose one intent links another
//   task, refuse the page with `ledger_run_inconsistent`, each with a word of its own, whether
//   the index starts at 1 (the intents read by the run's rows of it) or later (by the run's link).
// - (k) A scheduled run stopped in its entry phase before the Runtime restarted and a whole later
//   run of its instance ran is listed after it, interrupted and without a terminal, met by its
//   dispatch intent's row, the intents linking their instance (as the Runtime records them) or
//   none, on every instance and on its own; a run of another instance that such a row names is
//   not listed on this one.
// - (l) A run whose lease expired and whose terminal the sweep wrote once a later run of its
//   instance had started (admitted before, or still in its entry phase) is listed by its own first
//   listing fact, with the run status read's state, terminal and lease; a newer run of that
//   instance still in its entry phase is listed too; pages of one join to the whole.
// - (m) Fix round 2: a run by hand in its entry phase on an instance no row of the index names
//   (its first run) is listed on every instance and on its own, the same row.
// - (n) Fix round 2: on an instance whose window holds no admission (it ran before the window, and
//   in it its run fails at its entry check), more runs of another instance add nothing to the
//   SQLite work of its page but the window start's lookup.
//
// Real formal SQLite roots; fixed timestamps, a stepping clock, no sleep.

use super::gate_468_s1::{OWNER, doctor, formal_root};
use super::plan_check::check_plan;
use super::query_runs::{self, RUN_RECORD_TYPES};
use super::run_facts::QUERY_STATEMENTS;
use super::*;
use crate::LedgerReadCounter;
use crate::global::{
    GlobalLedger, LedgerFailurePlan, LedgerMaintenance, LedgerMonotonicClock, LedgerWritePolicy,
    Sha256SecretFingerprinter,
};
use actingcommand_contract::outcome::{CodeStr, Outcome};
use actingcommand_contract::{
    AuditInput, ClientPayloadDraft, CommandPayloadDraft, ContainedRunEvidence, ContainedRunLease,
    ContainedRunState, ContainedRunTerminal, ContainedTaskLeaseTerminal, EffectDisposition,
    EventAction, EventActor, EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft,
    EventSeverity, EventSource, IdentifierIssuer, InstanceId, IssuedInstanceId, IssuedLeaseId,
    LeasePayloadDraft, OriginModule, PolicyDispatchEventData, PolicyPayloadDraft,
    PolicyReasonRecord, QueryRunsCoverage, QueryRunsCoverageState, QueryRunsCursor, QueryRunsPage,
    QueryRunsRequest, QueryRunsRow, RunBriefStatus, RunDispatch, RunOrigin, RuntimePayloadDraft,
    TaskEntryRecognitionPhase, TaskOutcome, TaskPayloadDraft, TaskRunIdentity, TaskSemanticFact,
};
use actingcommand_runtime_database::MaintenanceLimits;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

// The fixture's times: the window is `SINCE..UNTIL`, a run before it starts at `T`.
pub(super) const T: u64 = 1_752_147_200_000;
pub(super) const SINCE: u64 = T + 100;
pub(super) const UNTIL: u64 = T + 10_000;
// Neutral policy task ids and packages.
pub(super) const POLICY_TASK: &str = "neutral.daily.collect";
pub(super) const OTHER_TASK: &str = "neutral.daily.other";
pub(super) const MAIN: &str = "neutral.main";
pub(super) const SIDE: &str = "neutral.side";
pub(super) const MAIN_PREFIX: &str = "neutral.ma";
const HOME: &str = "neutral/home";
// A registered code of a failed terminal.
const FAILED_CODE: &str = "capture_failed";
// The rows of one statement: small, so a run's records take several.
pub(super) const PAGE_ROWS: usize = 2;
// The Runtime writer's write policy and reply limit, as the reader pool's gates have them.
const STALL_MS: u64 = 120_000;
const PROBE_MS: u64 = 1_000;
const DUMP_MAX_BYTES: u64 = 1_073_741_824;
const REPLY_TIMEOUT: Duration = Duration::from_secs(600);

fn fingerprinter() -> Sha256SecretFingerprinter {
    Sha256SecretFingerprinter::new(b"gate-468-s4a-fixture").expect("fingerprinter")
}

/// The code `spelling` names, by the catalog this build embeds.
fn registered(spelling: &'static str) -> Code {
    Code::relayed(spelling).expect("a registered code")
}

/// One run of the fixture: its identity and the links of its records.
#[derive(Clone)]
pub(super) struct Run {
    pub(super) identity: TaskRunIdentity,
    /// Its semantic facts': its instance and its whole identity.
    links: EventLinksDraft,
    /// Its request's alone: its origin record's.
    request_only: EventLinksDraft,
    /// Its dispatch intent's: its instance, correlation, task and run under the admission's
    /// request.
    pub(super) intent: EventLinksDraft,
    /// The same without its instance.
    pub(super) intent_unplaced: EventLinksDraft,
    /// The same with another task.
    intent_other_task: EventLinksDraft,
}

/// The fixture's records, appended to `ledger` one by one, each at the time it is given.
pub(super) struct Records<'a> {
    ledger: &'a GlobalLedger,
    ids: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
    clock: Cell<u64>,
    decisions: Cell<u64>,
}

impl<'a> Records<'a> {
    pub(super) fn new(ledger: &'a GlobalLedger, at: u64) -> Self {
        Self {
            ledger,
            ids: IdentifierIssuer::new().expect("identifier issuer"),
            fingerprinter: fingerprinter(),
            clock: Cell::new(at),
            decisions: Cell::new(0),
        }
    }

    /// The next record's time: a millisecond after the one before.
    pub(super) fn tick(&self) -> u64 {
        let at = self.clock.get() + 1;
        self.clock.set(at);
        at
    }

    /// The next record's time is a millisecond after `at`.
    pub(super) fn set_time(&self, at: u64) {
        self.clock.set(at);
    }

    pub(super) fn instance(&self) -> IssuedInstanceId {
        self.ids.mint_instance_id().expect("instance")
    }

    pub(super) fn run(&self, instance: IssuedInstanceId) -> Run {
        let ids = &self.ids;
        let request = ids.mint_request_id().expect("request");
        let correlation = ids.mint_correlation_id().expect("correlation");
        let task = ids.mint_task_id().expect("task");
        let other_task = ids.mint_task_id().expect("another task");
        let run = ids.mint_run_id().expect("run");
        let admission = ids.mint_request_id().expect("admission request");
        let unplaced = EventLinksDraft::default()
            .with_request_id(admission)
            .with_correlation_id(correlation)
            .with_run_id(run);
        Run {
            identity: TaskRunIdentity {
                request_id: *request.transport(),
                correlation_id: *correlation.transport(),
                instance_id: *instance.transport(),
                task_id: *task.transport(),
                run_id: *run.transport(),
            },
            links: EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(request)
                .with_correlation_id(correlation)
                .with_task_id(task)
                .with_run_id(run),
            request_only: EventLinksDraft::default().with_request_id(request),
            intent: unplaced
                .clone()
                .with_instance_id(instance)
                .with_task_id(task),
            intent_unplaced: unplaced.clone().with_task_id(task),
            intent_other_task: unplaced.with_instance_id(instance).with_task_id(other_task),
        }
    }

    /// A run on `instance` whose semantic facts link its lease, as the Runtime's records of a
    /// run do, and that lease.
    fn leased_run(&self, instance: IssuedInstanceId) -> (Run, IssuedLeaseId) {
        let lease = self.ids.mint_lease_id().expect("lease");
        let mut run = self.run(instance);
        run.links = run.links.with_lease_id(lease);
        (run, lease)
    }

    /// The sweep's expiry of `lease` on `instance`: it links the lease, not the run.
    fn expired(&self, at: u64, instance: IssuedInstanceId, lease: IssuedLeaseId) -> PersistedEvent {
        let ids = &self.ids;
        self.append(
            at,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            EventLinksDraft::default()
                .with_instance_id(instance)
                .with_request_id(ids.mint_request_id().expect("request"))
                .with_correlation_id(ids.mint_correlation_id().expect("correlation"))
                .with_lease_id(lease)
                .with_action_id(ids.mint_action_id().expect("action")),
            LeasePayloadDraft::expired(
                EventAction::LeaseExpire,
                EffectDisposition::Performed,
                AuditInput::new(),
            )
            .into(),
        )
    }

    fn append(
        &self,
        at: u64,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> PersistedEvent {
        let draft = EventDraft::new(
            self.ids.mint_event_id().expect("event"),
            at,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&self.fingerprinter)
        .expect("a sanitized record");
        self.ledger.append(draft).expect("the record is appended")
    }

    /// A `policy.dispatch_intent` of the policy task `task_id`, linked as `links` say.
    pub(super) fn intent(&self, at: u64, links: EventLinksDraft, task_id: &str) -> PersistedEvent {
        let index = self.decisions.get() + 1;
        self.decisions.set(index);
        let intent = PolicyDispatchEventData {
            decision_id: format!("decision:gate-468-s4a-{index}"),
            task_id: task_id.to_owned(),
            instance_id: "instance:gate-468-s4a".to_owned(),
            operation_id: "operation:gate-468-s4a".to_owned(),
            procedure_binding_digest: format!("sha256:{}", "2".repeat(64)),
            reason_chain_id: format!("reason:gate-468-s4a-{index}"),
            reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
            catalog_hash: format!("sha256:{}", "3".repeat(64)),
            catalog_version: 1,
            input_ledger_position: 1,
            fact_snapshot_id: format!("snapshot:gate-468-s4a-{index}"),
            approval_fact_ids: Vec::new(),
            urgency_milli: 100,
        };
        self.append(
            at,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Policy,
                EventActor::Scheduler,
            ),
            links,
            PolicyPayloadDraft::dispatch_intent(intent, AuditInput::new()).into(),
        )
    }

    /// The scheduler's receipt of `run`'s request: a scheduled run's origin.
    pub(super) fn scheduled(&self, at: u64, run: &Run) -> PersistedEvent {
        self.append(
            at,
            EventOrigin::new(
                EventSource::Scheduler,
                OriginModule::Scheduler,
                EventActor::Scheduler,
            ),
            run.request_only.clone(),
            CommandPayloadDraft::received(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    /// A command line's request of `run`: a run by hand's origin.
    pub(super) fn by_hand(&self, at: u64, run: &Run) -> PersistedEvent {
        self.append(
            at,
            EventOrigin::new(EventSource::Cli, OriginModule::Actingctl, EventActor::Cli),
            run.request_only.clone(),
            ClientPayloadDraft::cli_command(EventAction::RuntimeTaskRun, AuditInput::new()).into(),
        )
    }

    fn fact(&self, at: u64, run: &Run, fact: TaskSemanticFact) -> PersistedEvent {
        self.append(
            at,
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
    pub(super) fn entry(&self, at: u64, run: &Run) -> PersistedEvent {
        self.fact(
            at,
            run,
            TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages: vec![HOME.to_owned()],
                matched_page: Some(HOME.to_owned()),
                matched: true,
            },
        )
    }

    /// `run`'s main admission of `package`.
    pub(super) fn admitted(&self, at: u64, run: &Run, package: &str) -> PersistedEvent {
        self.fact(
            at,
            run,
            TaskSemanticFact::PackageAdmitted {
                package_label: package.to_owned(),
                task_label: "fixture-task-468-s4a".to_owned(),
                response_deadline_monotonic_ms: None,
                content_hash: None,
                variables: None,
            },
        )
    }

    pub(super) fn started(&self, at: u64, run: &Run) -> PersistedEvent {
        self.fact(at, run, TaskSemanticFact::RunStarted)
    }

    /// `run`'s terminal ending as `outcome`; a failure carries `FAILED_CODE`.
    pub(super) fn ended(&self, at: u64, run: &Run, outcome: TaskOutcome) -> PersistedEvent {
        self.fact(
            at,
            run,
            TaskSemanticFact::TerminalCommitted {
                task_result: outcome,
                final_page: None,
                executed_steps: Some(0),
                outcome: (outcome == TaskOutcome::Failure).then(|| Outcome::relayed(FAILED_CODE)),
                failure_severe: false,
                scheduling_disposition: None,
                task_timing: None,
                external_result: None,
            },
        )
    }

    /// A `runtime.started`, as the Runtime records once it restarted: a run whose first fact is
    /// before it and that has no terminal is interrupted.
    fn runtime_started(&self, at: u64) -> PersistedEvent {
        let ids = &self.ids;
        self.append(
            at,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default()
                .with_request_id(ids.mint_request_id().expect("request"))
                .with_correlation_id(ids.mint_correlation_id().expect("correlation")),
            RuntimePayloadDraft::started(EventAction::RuntimeStart, AuditInput::new()).into(),
        )
    }
}

/// A run's terminal as its row should carry it, from its record, by hand.
#[derive(Clone)]
struct Ended {
    sequence: u64,
    event_id: EventId,
    at: u64,
    outcome: TaskOutcome,
}

fn ended(record: &PersistedEvent, outcome: TaskOutcome) -> Ended {
    Ended {
        sequence: record.sequence(),
        event_id: *record.event_id(),
        at: record.timestamp_unix_ms(),
        outcome,
    }
}

/// What one run's row reads, every member set by hand.
#[derive(Clone)]
struct Want {
    identity: TaskRunIdentity,
    scheduled: bool,
    package: Option<&'static str>,
    state: ContainedRunState,
    end: Option<Ended>,
    admitted: Option<u64>,
    catalog: Option<&'static str>,
    order: u64,
    first_fact_unix_ms: u64,
    settled: Option<ContainedRunState>,
    opened: bool,
    lease: Option<ContainedRunLease>,
}

impl Want {
    fn row(&self, snapshot: u64) -> QueryRunsRow {
        let (dispatch, origin) = if self.scheduled {
            (RunDispatch::Scheduled, RunOrigin::Scheduler)
        } else {
            (RunDispatch::Manual, RunOrigin::Cli)
        };
        let terminal = self.end.as_ref().map(|end| ContainedRunTerminal {
            outcome: end.outcome,
            outcome_key: None,
            failure_code: (end.outcome == TaskOutcome::Failure)
                .then(|| CodeStr::from(registered(FAILED_CODE))),
            failure_values: serde_json::Map::new(),
            final_page: None,
            executed_steps: Some(0),
            cancellation_reason: None,
            sequence: end.sequence,
            event_id: end.event_id,
        });
        QueryRunsRow {
            status: RunBriefStatus {
                request_id: self.identity.request_id,
                correlation_id: Some(self.identity.correlation_id),
                run_id: Some(self.identity.run_id),
                task_id: Some(self.identity.task_id),
                instance_id: Some(self.identity.instance_id),
                dispatch,
                origin,
                package_label: self.package.map(str::to_owned),
                recovery_package_labels: Vec::new(),
                external: Vec::new(),
                state: self.state,
                terminal,
                lease: self.lease,
                evidence: ContainedRunEvidence {
                    snapshot_ledger_position: snapshot,
                    admitted_sequence: self.admitted,
                    restarted_after_admission: false,
                },
            },
            catalog_task_id: self.catalog.map(str::to_owned),
            order_sequence: self.order,
            first_fact_unix_ms: self.first_fact_unix_ms,
            terminal_unix_ms: self.end.as_ref().map(|end| end.at),
            settled: self.settled,
            opened_in_window: self.opened,
            reclaimed: None,
        }
    }
}

/// The runs of (a) around the window and the rows of those in it, newest first, by name.
struct Window {
    head: u64,
    x: InstanceId,
    y: InstanceId,
    wants: Vec<(&'static str, Want)>,
}

impl Window {
    /// The rows of the runs `names` names, in that order, at `snapshot`.
    fn rows(&self, names: &[&str], snapshot: u64) -> Vec<QueryRunsRow> {
        names
            .iter()
            .map(|name| {
                self.wants
                    .iter()
                    .find(|(named, _)| named == name)
                    .map(|(_, want)| want.row(snapshot))
                    .expect("a fixture run")
            })
            .collect()
    }

    /// The first sequence of the run `name` names (its first record).
    fn order(&self, name: &str) -> u64 {
        self.wants
            .iter()
            .find(|(named, _)| *named == name)
            .map(|(_, want)| want.order)
            .expect("a fixture run")
    }
}

/// Every window run, newest first.
const ALL: [&str; 8] = ["r8", "r7", "r6", "r5", "r4", "r3", "r2", "r1"];

/// Appends the runs of (a) to `ledger`:
/// - r0 on X, a whole scheduled run before the window;
/// - r1 on X, scheduled, its entry check before its admission, its records interleaved with r2's;
/// - r2 on Y, by hand, failed;
/// - r3 on X, scheduled, with no dispatch intent;
/// - r4 on Y, scheduled, its intent of another policy task;
/// - r5 on X, by hand, failed after its entry check and before any admission;
/// - r6 on Y, scheduled, its intent of no instance;
/// - r7 on X, scheduled, in its entry phase;
/// - r8 on Y, by hand, its entry check in the window, its admission and terminal at `UNTIL` and
///   after.
fn window_runs(ledger: &GlobalLedger) -> Window {
    let records = Records::new(ledger, T);
    let x = records.instance();
    let y = records.instance();
    let r0 = records.run(x);
    records.intent(records.tick(), r0.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &r0);
    records.admitted(records.tick(), &r0, MAIN);
    records.ended(records.tick(), &r0, TaskOutcome::Success);
    records.set_time(SINCE);
    let r1 = records.run(x);
    let r2 = records.run(y);
    records.intent(records.tick(), r1.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &r1);
    let r1_entry = records.entry(records.tick(), &r1);
    records.by_hand(records.tick(), &r2);
    let r2_admitted = records.admitted(records.tick(), &r2, SIDE);
    let r1_admitted = records.admitted(records.tick(), &r1, MAIN);
    let r2_end = records.ended(records.tick(), &r2, TaskOutcome::Failure);
    records.started(records.tick(), &r1);
    let r1_end = records.ended(records.tick(), &r1, TaskOutcome::Success);
    let r3 = records.run(x);
    records.scheduled(records.tick(), &r3);
    let r3_admitted = records.admitted(records.tick(), &r3, MAIN);
    let r3_end = records.ended(records.tick(), &r3, TaskOutcome::Success);
    let r4 = records.run(y);
    records.intent(records.tick(), r4.intent.clone(), OTHER_TASK);
    records.scheduled(records.tick(), &r4);
    let r4_admitted = records.admitted(records.tick(), &r4, SIDE);
    let r4_end = records.ended(records.tick(), &r4, TaskOutcome::Success);
    let r5 = records.run(x);
    records.by_hand(records.tick(), &r5);
    let r5_entry = records.entry(records.tick(), &r5);
    let r5_end = records.ended(records.tick(), &r5, TaskOutcome::Failure);
    let r6 = records.run(y);
    records.intent(records.tick(), r6.intent_unplaced.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &r6);
    let r6_admitted = records.admitted(records.tick(), &r6, SIDE);
    let r6_end = records.ended(records.tick(), &r6, TaskOutcome::Success);
    let r7 = records.run(x);
    records.intent(records.tick(), r7.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &r7);
    let r7_entry = records.entry(records.tick(), &r7);
    let r8 = records.run(y);
    records.by_hand(records.tick(), &r8);
    let r8_entry = records.entry(records.tick(), &r8);
    records.set_time(UNTIL - 1);
    let r8_admitted = records.admitted(records.tick(), &r8, SIDE);
    let r8_end = records.ended(records.tick(), &r8, TaskOutcome::Success);
    assert_eq!(
        r8_admitted.timestamp_unix_ms(),
        UNTIL,
        "r8 is admitted at the window's end"
    );
    let head = ledger.latest_sequence().expect("head");

    let succeeded = ContainedRunState::Succeeded;
    let wants = vec![
        (
            "r8",
            Want {
                identity: r8.identity,
                scheduled: false,
                package: Some(SIDE),
                state: succeeded,
                end: Some(ended(&r8_end, TaskOutcome::Success)),
                admitted: Some(r8_admitted.sequence()),
                catalog: None,
                order: r8_entry.sequence(),
                first_fact_unix_ms: r8_entry.timestamp_unix_ms(),
                // Its terminal and admission are after the window.
                settled: None,
                opened: false,
                lease: None,
            },
        ),
        (
            "r7",
            Want {
                identity: r7.identity,
                scheduled: true,
                package: None,
                state: ContainedRunState::Running,
                end: None,
                admitted: None,
                catalog: Some(POLICY_TASK),
                order: r7_entry.sequence(),
                first_fact_unix_ms: r7_entry.timestamp_unix_ms(),
                settled: None,
                opened: false,
                lease: None,
            },
        ),
        (
            "r6",
            Want {
                identity: r6.identity,
                scheduled: true,
                package: Some(SIDE),
                state: succeeded,
                end: Some(ended(&r6_end, TaskOutcome::Success)),
                admitted: Some(r6_admitted.sequence()),
                // Its one intent's task link is its own; that it links no instance changes
                // nothing.
                catalog: Some(POLICY_TASK),
                order: r6_admitted.sequence(),
                first_fact_unix_ms: r6_admitted.timestamp_unix_ms(),
                settled: Some(succeeded),
                opened: true,
                lease: None,
            },
        ),
        (
            "r5",
            Want {
                identity: r5.identity,
                scheduled: false,
                package: None,
                state: ContainedRunState::Failed,
                end: Some(ended(&r5_end, TaskOutcome::Failure)),
                admitted: None,
                catalog: None,
                order: r5_entry.sequence(),
                first_fact_unix_ms: r5_entry.timestamp_unix_ms(),
                settled: None,
                opened: false,
                lease: None,
            },
        ),
        (
            "r4",
            Want {
                identity: r4.identity,
                scheduled: true,
                package: Some(SIDE),
                state: succeeded,
                end: Some(ended(&r4_end, TaskOutcome::Success)),
                admitted: Some(r4_admitted.sequence()),
                // Its one intent's id, another policy task's.
                catalog: Some(OTHER_TASK),
                order: r4_admitted.sequence(),
                first_fact_unix_ms: r4_admitted.timestamp_unix_ms(),
                settled: Some(succeeded),
                opened: true,
                lease: None,
            },
        ),
        (
            "r3",
            Want {
                identity: r3.identity,
                scheduled: true,
                package: Some(MAIN),
                state: succeeded,
                end: Some(ended(&r3_end, TaskOutcome::Success)),
                admitted: Some(r3_admitted.sequence()),
                // No intent: no policy task id, and no refusal.
                catalog: None,
                order: r3_admitted.sequence(),
                first_fact_unix_ms: r3_admitted.timestamp_unix_ms(),
                settled: Some(succeeded),
                opened: true,
                lease: None,
            },
        ),
        (
            "r2",
            Want {
                identity: r2.identity,
                scheduled: false,
                package: Some(SIDE),
                state: ContainedRunState::Failed,
                end: Some(ended(&r2_end, TaskOutcome::Failure)),
                admitted: Some(r2_admitted.sequence()),
                catalog: None,
                order: r2_admitted.sequence(),
                first_fact_unix_ms: r2_admitted.timestamp_unix_ms(),
                settled: None,
                opened: true,
                lease: None,
            },
        ),
        (
            "r1",
            Want {
                identity: r1.identity,
                scheduled: true,
                package: Some(MAIN),
                state: succeeded,
                end: Some(ended(&r1_end, TaskOutcome::Success)),
                admitted: Some(r1_admitted.sequence()),
                catalog: Some(POLICY_TASK),
                // Its entry check comes before r2's admission, its own after it.
                order: r1_entry.sequence(),
                first_fact_unix_ms: r1_entry.timestamp_unix_ms(),
                settled: Some(succeeded),
                opened: true,
                lease: None,
            },
        ),
    ];
    Window {
        head,
        x: *x.transport(),
        y: *y.transport(),
        wants,
    }
}

/// A first page of the window `SINCE..UNTIL` on every instance, at most `limit` rows.
pub(super) fn request(limit: u16) -> QueryRunsRequest {
    QueryRunsRequest {
        instance_id: None,
        since_unix_ms: SINCE,
        until_unix_ms: Some(UNTIL),
        cursor: None,
        limit,
        states: Vec::new(),
        dispatch: None,
        task_prefix: None,
        package_prefix: None,
        with_reclaimed: false,
    }
}

/// One page read as the reader pool reads it once the medium is checked, at `head`, in one read
/// transaction of a read-only connection of its own, `work` bounding it inside its statements.
fn read_page(
    database: &RuntimeDatabase,
    head: u64,
    request: &QueryRunsRequest,
    work: &ReadWork,
) -> GlobalLedgerResult<QueryRunsPage> {
    let operation = LedgerLocation::QueryLedgerRuns.location();
    let mut connection = database
        .read_snapshot_connection(operation)
        .expect("a read-only connection");
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .expect("a read transaction");
    work.exempt(true);
    let page = StatementGuard::install(&transaction, work, operation).and_then(|guard| {
        let page = query_runs::read_runs(database, &transaction, request, head, (work, PAGE_ROWS));
        guard.remove(operation).and(page)
    });
    work.exempt(false);
    transaction.commit().expect("end the read");
    page
}

/// A page read without a budget, which the contract's check holds.
pub(super) fn whole_page(
    database: &RuntimeDatabase,
    head: u64,
    request: &QueryRunsRequest,
) -> QueryRunsPage {
    let page = read_page(database, head, request, &ReadWork::unbounded()).expect("a page");
    assert_eq!(page.validate(), Ok(()), "{page:?}");
    page
}

pub(super) fn complete() -> QueryRunsCoverage {
    QueryRunsCoverage {
        state: QueryRunsCoverageState::Complete,
        from_sequence: Some(1),
    }
}

#[test]
fn s4a_a_a_complete_coverage_gives_each_runs_row_by_hand_and_the_filters_keep_them() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let window = window_runs(&ledger);
    ledger.close().expect("close the writer");
    let head = window.head;

    // Every window run, newest first, each row by hand; r0, before the window, gives none.
    let page = whole_page(&database, head, &request(100));
    assert_eq!(page.coverage, complete());
    assert_eq!(page.snapshot_ledger_position, head);
    assert_eq!(page.next, None, "every run was examined");
    assert_eq!(page.rows, window.rows(&ALL, head));

    // The filters keep the rows by hand.
    let kept = |change: &dyn Fn(&mut QueryRunsRequest), names: &[&str]| {
        let mut asked = request(100);
        change(&mut asked);
        let page = whole_page(&database, head, &asked);
        assert_eq!(page.rows, window.rows(names, head), "{asked:?}");
        assert_eq!(page.next, None);
        assert_eq!(page.coverage, complete());
    };
    kept(
        &|asked: &mut QueryRunsRequest| asked.instance_id = Some(window.x),
        &["r7", "r5", "r3", "r1"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| asked.instance_id = Some(window.y),
        &["r8", "r6", "r4", "r2"],
    );
    // Only a scheduled run with a policy task id: not r3 (no intent).
    kept(
        &|asked: &mut QueryRunsRequest| asked.task_prefix = Some("neutral.daily.".to_owned()),
        &["r7", "r6", "r4", "r1"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| asked.package_prefix = Some(MAIN_PREFIX.to_owned()),
        &["r3", "r1"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| asked.dispatch = Some(RunDispatch::Manual),
        &["r8", "r5", "r2"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| asked.states = vec![ContainedRunState::Running],
        &["r7"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| asked.states = vec![ContainedRunState::Failed],
        &["r5", "r2"],
    );
    kept(
        &|asked: &mut QueryRunsRequest| {
            asked.instance_id = Some(window.y);
            asked.task_prefix = Some(POLICY_TASK.to_owned());
        },
        &["r6"],
    );

    // Pages of three join to the whole, each `next` the order of its last run.
    let mut joined = Vec::new();
    let mut nexts = Vec::new();
    let mut cursor = None;
    for _ in 0..ALL.len() {
        let page = whole_page(
            &database,
            head,
            &QueryRunsRequest {
                cursor,
                ..request(3)
            },
        );
        joined.extend(page.rows);
        cursor = page.next;
        nexts.push(page.next.map(|next| next.before_sequence));
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(joined, window.rows(&ALL, head));
    assert_eq!(
        nexts,
        vec![Some(window.order("r6")), Some(window.order("r3")), None]
    );
}

#[test]
fn s4a_b_a_partial_coverage_lists_only_the_runs_ordered_from_the_index_start() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let window = window_runs(&ledger);
    ledger.close().expect("close the writer");
    let head = window.head;

    // The index starts at r3's terminal (r4's order less its intent, its origin and that
    // terminal), after the window's first record (r1's intent): r3 is met by that row and ordered
    // before the start. The rows below it stay in the table and are not read.
    let from = window.order("r4") - 3;
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET from_sequence={}",
            encode(from)
        ),
    );
    let page = whole_page(&database, head, &request(100));
    assert_eq!(
        page.coverage,
        QueryRunsCoverage {
            state: QueryRunsCoverageState::Partial,
            from_sequence: Some(from),
        }
    );
    assert_eq!(page.next, None);
    // r3, r2 and r1 are ordered before the index's start; the policy task ids, read by the runs'
    // links as the index does not start at 1, are the same.
    assert_eq!(
        page.rows,
        window.rows(&["r8", "r7", "r6", "r5", "r4"], head)
    );
    let page = whole_page(
        &database,
        head,
        &QueryRunsRequest {
            task_prefix: Some(POLICY_TASK.to_owned()),
            ..request(100)
        },
    );
    assert_eq!(page.rows, window.rows(&["r7", "r6"], head));
}

#[test]
fn s4a_c_an_extent_that_cannot_answer_is_unavailable_with_no_row() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let window = window_runs(&ledger);
    ledger.close().expect("close the writer");
    let head = window.head;
    let unavailable = QueryRunsPage {
        rows: Vec::new(),
        snapshot_ledger_position: head,
        next: None,
        coverage: QueryRunsCoverage {
            state: QueryRunsCoverageState::Unavailable,
            from_sequence: None,
        },
    };

    // An extent that ends before the snapshot.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(head - 2)
        ),
    );
    assert_eq!(whole_page(&database, head, &request(100)), unavailable);
    // One past the head: untrusted.
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET through_sequence={}",
            encode(head + 5)
        ),
    );
    assert_eq!(whole_page(&database, head, &request(100)), unavailable);
    // A root without the index's tables, as an older build left it.
    doctor(
        &database,
        "DROP TABLE ledger_run_facts; DROP TABLE ledger_run_facts_extent;",
    );
    assert_eq!(whole_page(&database, head, &request(100)), unavailable);
}

#[test]
fn s4a_d_a_spent_budget_ends_each_page_with_next_and_the_pages_join_to_the_whole() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let window = window_runs(&ledger);
    ledger.close().expect("close the writer");
    let head = window.head;
    let whole = whole_page(&database, head, &request(100));
    assert_eq!(whole.rows.len(), ALL.len());

    // A clock that moves a millisecond each time it is read, a budget of one millisecond: spent
    // before the first run is examined, which every page examines all the same.
    let now = Arc::new(AtomicU64::new(0));
    let clock: LedgerMonotonicClock = Arc::new(move || now.fetch_add(1, Ordering::SeqCst));
    let mut joined = Vec::new();
    let mut cut = 0;
    let mut cursor = None;
    for _ in 0..=ALL.len() * 2 {
        let work =
            ReadWork::started(&clock, clock(), Some(Duration::from_millis(1))).within_statements(1);
        let page = read_page(
            &database,
            head,
            &QueryRunsRequest {
                cursor,
                ..request(100)
            },
            &work,
        )
        .expect("a page the budget ends is no error");
        assert_eq!(page.validate(), Ok(()), "{page:?}");
        assert_eq!(page.coverage, complete());
        joined.extend(page.rows);
        let Some(next) = page.next else {
            cursor = None;
            break;
        };
        cut += 1;
        cursor = Some(next);
    }
    assert_eq!(cursor, None, "the pages reach the window's end");
    assert!(cut >= 2, "the budget ends pages early: {cut}");
    assert_eq!(joined, whole.rows, "the pages join to the whole");
}

/// The sequences of `records`.
fn sequences(records: &[PersistedEvent]) -> BTreeSet<u64> {
    records.iter().map(PersistedEvent::sequence).collect()
}

/// The records a page read with their identity (event rows and link rows), and the page.
fn read_with_counter(
    database: &RuntimeDatabase,
    head: u64,
    request: &QueryRunsRequest,
) -> (BTreeSet<u64>, BTreeSet<u64>, QueryRunsPage) {
    let counter = LedgerReadCounter::start();
    let page = whole_page(database, head, request);
    let read = counter.sequences_read();
    (read.events, read.links, page)
}

/// A whole run by hand on `instance` with its main admission of `package`.
pub(super) fn whole_run(
    records: &Records<'_>,
    instance: IssuedInstanceId,
    package: &str,
) -> Vec<PersistedEvent> {
    let run = records.run(instance);
    vec![
        records.by_hand(records.tick(), &run),
        records.entry(records.tick(), &run),
        records.admitted(records.tick(), &run, package),
        records.started(records.tick(), &run),
        records.ended(records.tick(), &run, TaskOutcome::Success),
    ]
}

#[test]
fn s4a_e_a_page_reads_exactly_the_records_of_the_runs_it_keeps() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let x = records.instance();
    let y = records.instance();
    // On X: p1 (scheduled) and p2 of the main package, q1 of another between them; on Y, n1 of
    // the main package.
    let p1_run = records.run(x);
    let p1 = vec![
        records.intent(records.tick(), p1_run.intent.clone(), POLICY_TASK),
        records.scheduled(records.tick(), &p1_run),
        records.entry(records.tick(), &p1_run),
        records.admitted(records.tick(), &p1_run, MAIN),
        records.started(records.tick(), &p1_run),
        records.ended(records.tick(), &p1_run, TaskOutcome::Success),
    ];
    whole_run(&records, x, SIDE);
    whole_run(&records, y, MAIN);
    let p2 = whole_run(&records, x, MAIN);
    let asked = QueryRunsRequest {
        instance_id: Some(*x.transport()),
        until_unix_ms: None,
        package_prefix: Some(MAIN_PREFIX.to_owned()),
        ..request(100)
    };
    let kept = |page: &QueryRunsPage| {
        page.rows
            .iter()
            .map(|row| row.status.request_id)
            .collect::<Vec<_>>()
    };
    let request_of = |run: &[PersistedEvent]| {
        *run[run.len() - 1]
            .links()
            .request_id()
            .expect("a run's request")
    };

    let head = ledger.latest_sequence().expect("head");
    let (events, links, page) = read_with_counter(&database, head, &asked);
    assert_eq!(kept(&page), vec![request_of(&p2), request_of(&p1)]);
    let mut wanted = sequences(&p1);
    wanted.extend(sequences(&p2));
    assert_eq!(events, wanted, "the kept runs' records, and only theirs");
    assert_eq!(links, wanted, "and their link rows");

    // Runs of another instance and a later run of another package on X add no record read.
    whole_run(&records, y, MAIN);
    whole_run(&records, y, SIDE);
    whole_run(&records, x, SIDE);
    let head = ledger.latest_sequence().expect("head");
    let (events, links, page) = read_with_counter(&database, head, &asked);
    assert_eq!(kept(&page), vec![request_of(&p2), request_of(&p1)]);
    assert_eq!(events, wanted, "no record of a run the page does not keep");
    assert_eq!(links, wanted);

    // One more run kept adds exactly its records.
    let p3 = whole_run(&records, x, MAIN);
    let head = ledger.latest_sequence().expect("head");
    let (events, links, page) = read_with_counter(&database, head, &asked);
    ledger.close().expect("close the writer");
    assert_eq!(
        kept(&page),
        vec![request_of(&p3), request_of(&p2), request_of(&p1)]
    );
    wanted.extend(sequences(&p3));
    assert_eq!(events, wanted, "the records of the run it adds");
    assert_eq!(links, wanted);
}

fn epoch() -> actingcommand_contract::OwnerEpoch {
    *IdentifierIssuer::new()
        .expect("identifier issuer")
        .mint_owner_epoch()
        .expect("owner epoch")
        .transport()
}

/// The Runtime's writer of the formal root of `database` (a failure plan: it has a reader pool).
fn runtime_writer(database: &Arc<RuntimeDatabase>) -> GlobalLedger {
    let state_root = database.root().canonicalize().expect("state root");
    let plan = LedgerFailurePlan::new(
        LedgerWritePolicy::new(1, vec![0], STALL_MS, PROBE_MS, DUMP_MAX_BYTES)
            .expect("write policy"),
        &state_root,
        None,
        epoch(),
        T,
    )
    .with_reply_timeout(REPLY_TIMEOUT);
    let limits = MaintenanceLimits::default();
    let ledger = LedgerMaintenance::acquire(
        database.root(),
        false,
        limits,
        limits.deadline().expect("deadline"),
    )
    .expect("maintenance owner")
    .open_writer_timed(
        Arc::clone(database),
        OWNER.into(),
        Some(plan),
        &mut LedgerOpenTiming::default(),
    )
    .expect("the Runtime's writer opens");
    assert!(
        ledger.reads_off_writer(),
        "the Runtime's writer has its reader pool: {:?}",
        ledger.reader_pool_finding()
    );
    ledger
}

/// A refusal's code, operation, detail and whether it is fatal.
type Refusal<'a> = (&'static str, &'static str, Option<&'a str>, bool);

fn refused(error: &GlobalLedgerError) -> Refusal<'_> {
    (
        error.code(),
        error.operation(),
        error.detail(),
        error.is_fatal(),
    )
}

#[test]
fn s4a_f_the_reader_pool_answers_the_page_the_ledger_reads_at_the_published_head() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    // A writer without a reader pool answers no `QueryRuns` page, not fatally.
    let error = ledger.query_runs(request(100)).expect_err("no reader pool");
    assert_eq!(
        refused(&error),
        ("writer_unavailable", "query_ledger_runs", None, false)
    );
    ledger.close().expect("close the writer");

    let ledger = runtime_writer(&database);
    let window = window_runs(&ledger);
    let head = ledger.published_head().expect("the published head");
    assert_eq!(head, window.head);
    let pooled = ledger.query_runs(request(100)).expect("the pool's page");
    assert_eq!(pooled, whole_page(&database, head, &request(100)));
    assert_eq!(pooled.rows, window.rows(&ALL, head));
    let later = ledger
        .query_runs(QueryRunsRequest {
            cursor: Some(QueryRunsCursor {
                snapshot_ledger_position: head,
                before_sequence: window.order("r4"),
            }),
            ..request(100)
        })
        .expect("a later page");
    assert_eq!(later.rows, window.rows(&["r3", "r2", "r1"], head));

    // A request the contract refuses, and a cursor past the head, name the member.
    let error = ledger
        .query_runs(QueryRunsRequest {
            limit: 0,
            ..request(100)
        })
        .expect_err("a limit of 0");
    assert_eq!(
        refused(&error),
        (
            "invalid_query_runs",
            "query_ledger_runs",
            Some("member=limit"),
            false
        )
    );
    let error = ledger
        .query_runs(QueryRunsRequest {
            cursor: Some(QueryRunsCursor {
                snapshot_ledger_position: head + 5,
                before_sequence: 1,
            }),
            ..request(100)
        })
        .expect_err("a cursor past the head");
    assert_eq!(
        refused(&error),
        (
            "invalid_query_runs",
            "query_ledger_runs",
            Some("member=cursor"),
            false
        )
    );
    ledger.close().expect("close the writer");
}

#[test]
fn s4a_g_every_statement_query_runs_adds_or_reads_with_passes_the_plan_rule() {
    for sql in QUERY_STATEMENTS {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            check
                .plan
                .iter()
                .any(|step| step.trim_start().starts_with("SEARCH ledger_run_facts")),
            "{sql}: {check:?}"
        );
    }
    // Fix round 2: the instances the link rows name, one seek of the instance link index each,
    // and a page of an instance's entry facts, which that index drives with its sequence range,
    // so that it walks the instance's own records alone.
    let [instances, entries] = query_runs::link_statements();
    for sql in [&instances, &entries] {
        let check = check_plan(sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
        assert!(
            check
                .plan
                .iter()
                .any(|step| step.contains("ledger_links_instance")),
            "{sql}: {check:?}"
        );
    }
    let check = check_plan(&entries);
    assert!(
        check.plan.first().is_some_and(|step| {
            step.starts_with("SEARCH l ")
                && step
                    .contains("ledger_links_instance (instance_id=? AND sequence>? AND sequence<?)")
        }),
        "{entries}: {check:?}"
    );
    // The history statements it reads a run's records, a run's entry facts, intents, restarts and
    // lease with, and a record by its sequence.
    let ids = IdentifierIssuer::new().expect("identifier issuer");
    let queries = [
        EventQuery {
            request_id: Some(*ids.mint_request_id().expect("request").transport()),
            event_types: RUN_RECORD_TYPES.to_vec(),
            ..EventQuery::default()
        },
        EventQuery {
            run_id: Some(*ids.mint_run_id().expect("run").transport()),
            event_type: Some(EventType::TaskEntryPreflight),
            from_timestamp_unix_ms: Some(SINCE),
            to_timestamp_unix_ms: Some(UNTIL),
            ..EventQuery::default()
        },
        EventQuery {
            run_id: Some(*ids.mint_run_id().expect("run").transport()),
            event_type: Some(EventType::PolicyDispatchIntent),
            ..EventQuery::default()
        },
        EventQuery {
            event_type: Some(EventType::RuntimeStarted),
            ..EventQuery::default()
        },
        EventQuery {
            lease_id: Some(*ids.mint_lease_id().expect("lease").transport()),
            event_type: Some(EventType::LeaseReleased),
            ..EventQuery::default()
        },
        EventQuery::default(),
    ];
    for query in &queries {
        let (sql, _) = history_statement(&HistorySelection::of(query), None, (10, 20), PAGE_ROWS)
            .expect("a history statement");
        let check = check_plan(&sql);
        assert!(check.violations.is_empty(), "{sql}: {check:?}");
    }
}

#[test]
fn s4a_h_a_run_whose_records_are_no_one_runs_status_refuses_the_page() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let run = records.run(records.instance());
    records.by_hand(records.tick(), &run);
    records.by_hand(records.tick(), &run);
    let admitted = records.admitted(records.tick(), &run, MAIN);
    records.ended(records.tick(), &run, TaskOutcome::Success);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    let error = read_page(&database, head, &request(100), &ReadWork::unbounded())
        .expect_err("two origins of one request");
    let detail = format!(
        "anomaly=origin_inconsistent sequence={}",
        admitted.sequence()
    );
    assert_eq!(
        refused(&error),
        (
            "ledger_run_inconsistent",
            "query_ledger_runs",
            Some(detail.as_str()),
            false
        )
    );
}

/// The refusal of the first page on every instance of a root whose only run is scheduled, with
/// the dispatch intents `intents` appends: `ledger_run_inconsistent` naming `word` and the run's
/// admission, the record of the index that met it. So it is whether the index starts at 1 (the
/// run's intents read by its rows of the index) or (fix round 2) after them, at the admission, as
/// while the fill fills it down or after a reset (the intents read by the run's link).
fn refused_by_intents(intents: impl FnOnce(&Records<'_>, &Run), word: &str) {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let run = records.run(records.instance());
    intents(&records, &run);
    records.scheduled(records.tick(), &run);
    let admitted = records.admitted(records.tick(), &run, MAIN);
    records.ended(records.tick(), &run, TaskOutcome::Success);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    let detail = format!("anomaly={word} sequence={}", admitted.sequence());
    assert_refused(&database, head, &detail);
    doctor(
        &database,
        &format!(
            "UPDATE ledger_run_facts_extent SET from_sequence={}",
            encode(admitted.sequence())
        ),
    );
    assert_refused(&database, head, &detail);
}

/// The first page on every instance at `head` is refused `ledger_run_inconsistent` with `detail`,
/// not fatally.
fn assert_refused(database: &RuntimeDatabase, head: u64, detail: &str) {
    let error = read_page(database, head, &request(100), &ReadWork::unbounded())
        .expect_err("a scheduled run whose dispatch intents give no policy task id");
    assert_eq!(
        refused(&error),
        (
            "ledger_run_inconsistent",
            "query_ledger_runs",
            Some(detail),
            false
        )
    );
}

#[test]
fn s4a_i_a_scheduled_run_with_two_dispatch_intents_refuses_the_page() {
    refused_by_intents(
        |records, run| {
            records.intent(records.tick(), run.intent.clone(), POLICY_TASK);
            records.intent(records.tick(), run.intent.clone(), OTHER_TASK);
        },
        "dispatch_intent_count_invalid",
    );
}

#[test]
fn s4a_j_a_scheduled_run_whose_intent_links_another_task_refuses_the_page() {
    refused_by_intents(
        |records, run| {
            records.intent(records.tick(), run.intent_other_task.clone(), POLICY_TASK);
        },
        "dispatch_intent_task_mismatch",
    );
}

/// The rows of `asked`'s pages, each read without a budget, joined, and each page's `next`.
pub(super) fn joined_pages(
    database: &RuntimeDatabase,
    head: u64,
    asked: &QueryRunsRequest,
) -> (Vec<QueryRunsRow>, Vec<Option<u64>>) {
    let mut joined = Vec::new();
    let mut nexts = Vec::new();
    let mut cursor = None;
    for _ in 0..64 {
        let page = whole_page(
            database,
            head,
            &QueryRunsRequest {
                cursor,
                ..asked.clone()
            },
        );
        joined.extend(page.rows);
        nexts.push(page.next.map(|next| next.before_sequence));
        cursor = page.next;
        if cursor.is_none() {
            return (joined, nexts);
        }
    }
    panic!("the pages do not end: {nexts:?}");
}

/// Pages of one row each join to `whole`, each `next` the order of its row.
fn assert_pages_of_one(database: &RuntimeDatabase, head: u64, asked: &QueryRunsRequest) {
    let whole = whole_page(database, head, asked).rows;
    let (joined, nexts) = joined_pages(
        database,
        head,
        &QueryRunsRequest {
            limit: 1,
            ..asked.clone()
        },
    );
    assert_eq!(joined, whole, "pages of one join to the whole");
    let expected = whole
        .iter()
        .map(|row| Some(row.order_sequence))
        .take(whole.len().saturating_sub(1))
        .chain([None])
        .collect::<Vec<_>>();
    assert_eq!(
        nexts, expected,
        "each page one row, its next that row's order"
    );
}

/// A scheduled run's row once it stopped in its entry phase: met by `entry`, nothing else, in
/// `state`.
fn in_entry_phase(
    run: &Run,
    entry: &PersistedEvent,
    state: ContainedRunState,
    head: u64,
) -> QueryRunsRow {
    Want {
        identity: run.identity,
        scheduled: true,
        package: None,
        state,
        end: None,
        admitted: None,
        catalog: Some(POLICY_TASK),
        order: entry.sequence(),
        first_fact_unix_ms: entry.timestamp_unix_ms(),
        settled: None,
        opened: false,
        lease: None,
    }
    .row(head)
}

#[test]
fn s4a_k_a_scheduled_run_stopped_in_its_entry_phase_before_a_later_run_is_listed() {
    // The dispatch intents link their instance, as the Runtime records them; and none.
    stopped_in_entry_phase(true);
    stopped_in_entry_phase(false);
}

/// (k) on a root of its own, the dispatch intents of the runs that stop linking their instance
/// (`placed`) or none.
fn stopped_in_entry_phase(placed: bool) {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let x = records.instance();
    let y = records.instance();
    let intent = |run: &Run| {
        if placed {
            run.intent.clone()
        } else {
            run.intent_unplaced.clone()
        }
    };
    // On X `stopped` stops in its entry phase; on Y `other` alike; then the Runtime restarts and
    // X's next run runs whole.
    let stopped = records.run(x);
    records.intent(records.tick(), intent(&stopped), POLICY_TASK);
    records.scheduled(records.tick(), &stopped);
    let stopped_entry = records.entry(records.tick(), &stopped);
    let other = records.run(y);
    records.intent(records.tick(), intent(&other), POLICY_TASK);
    records.scheduled(records.tick(), &other);
    let other_entry = records.entry(records.tick(), &other);
    records.runtime_started(records.tick());
    let next = records.run(x);
    records.intent(records.tick(), next.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &next);
    let next_entry = records.entry(records.tick(), &next);
    let next_admitted = records.admitted(records.tick(), &next, MAIN);
    records.started(records.tick(), &next);
    let next_end = records.ended(records.tick(), &next, TaskOutcome::Success);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");

    let next_row = Want {
        identity: next.identity,
        scheduled: true,
        package: Some(MAIN),
        state: ContainedRunState::Succeeded,
        end: Some(ended(&next_end, TaskOutcome::Success)),
        admitted: Some(next_admitted.sequence()),
        catalog: Some(POLICY_TASK),
        order: next_entry.sequence(),
        first_fact_unix_ms: next_entry.timestamp_unix_ms(),
        settled: Some(ContainedRunState::Succeeded),
        opened: true,
        lease: None,
    }
    .row(head);
    // The Runtime started after their first facts and neither has a terminal: interrupted.
    let interrupted = ContainedRunState::InterruptedUnterminated;
    let stopped_row = in_entry_phase(&stopped, &stopped_entry, interrupted, head);
    let other_row = in_entry_phase(&other, &other_entry, interrupted, head);

    // Every instance: X's stopped run after its next one, Y's run between them.
    let page = whole_page(&database, head, &request(100));
    assert_eq!(page.coverage, complete(), "placed: {placed}");
    assert_eq!(page.next, None, "placed: {placed}");
    assert_eq!(
        page.rows,
        vec![next_row.clone(), other_row, stopped_row.clone()],
        "placed: {placed}"
    );
    assert_pages_of_one(&database, head, &request(100));
    // X alone: its stopped run, met by its intent's row (on X, or of no instance); Y's run, which
    // a row of no instance names too, is not on it.
    let on_x = QueryRunsRequest {
        instance_id: Some(*x.transport()),
        ..request(100)
    };
    let page = whole_page(&database, head, &on_x);
    assert_eq!(page.rows, vec![next_row, stopped_row], "placed: {placed}");
    assert_pages_of_one(&database, head, &on_x);
}

#[test]
fn s4a_l_a_run_whose_terminal_the_sweep_wrote_after_a_later_run_started_keeps_its_order() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let x = records.instance();
    let y = records.instance();
    // On X: `early`, scheduled, admitted, its lease expires; `later_x`, by hand, enters and is
    // admitted; the sweep writes early's terminal; later_x ends.
    let (early, early_lease) = records.leased_run(x);
    records.intent(records.tick(), early.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &early);
    let early_entry = records.entry(records.tick(), &early);
    let early_admitted = records.admitted(records.tick(), &early, MAIN);
    records.started(records.tick(), &early);
    records.expired(records.tick(), x, early_lease);
    let later_x = records.run(x);
    records.by_hand(records.tick(), &later_x);
    let later_x_entry = records.entry(records.tick(), &later_x);
    let later_x_admitted = records.admitted(records.tick(), &later_x, SIDE);
    records.started(records.tick(), &later_x);
    let early_end = records.ended(records.tick(), &early, TaskOutcome::Failure);
    let later_x_end = records.ended(records.tick(), &later_x, TaskOutcome::Success);
    // On Y: `stalled`, scheduled, its lease expires in its entry phase; `later_y`, by hand, runs
    // whole; `newest`, by hand, enters; then the sweep writes stalled's terminal.
    let (stalled, stalled_lease) = records.leased_run(y);
    records.intent(records.tick(), stalled.intent.clone(), POLICY_TASK);
    records.scheduled(records.tick(), &stalled);
    let stalled_entry = records.entry(records.tick(), &stalled);
    records.expired(records.tick(), y, stalled_lease);
    let later_y = records.run(y);
    records.by_hand(records.tick(), &later_y);
    let later_y_entry = records.entry(records.tick(), &later_y);
    let later_y_admitted = records.admitted(records.tick(), &later_y, SIDE);
    records.started(records.tick(), &later_y);
    let later_y_end = records.ended(records.tick(), &later_y, TaskOutcome::Success);
    let newest = records.run(y);
    records.by_hand(records.tick(), &newest);
    let newest_entry = records.entry(records.tick(), &newest);
    let stalled_end = records.ended(records.tick(), &stalled, TaskOutcome::Failure);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    // Each late terminal follows the entry fact of a later run of its instance.
    assert!(early_end.sequence() > later_x_entry.sequence());
    assert!(stalled_end.sequence() > later_y_entry.sequence());
    assert!(stalled_end.sequence() > newest_entry.sequence());

    let expired = |lease: IssuedLeaseId| {
        Some(ContainedRunLease {
            lease_id: *lease.transport(),
            terminal: Some(ContainedTaskLeaseTerminal::Expired),
        })
    };
    let failed = ContainedRunState::Failed;
    let succeeded = ContainedRunState::Succeeded;
    let by_hand =
        |run: &Run, entry: &PersistedEvent, admitted: &PersistedEvent, end: &PersistedEvent| Want {
            identity: run.identity,
            scheduled: false,
            package: Some(SIDE),
            state: succeeded,
            end: Some(ended(end, TaskOutcome::Success)),
            admitted: Some(admitted.sequence()),
            catalog: None,
            order: entry.sequence(),
            first_fact_unix_ms: entry.timestamp_unix_ms(),
            settled: Some(succeeded),
            opened: true,
            lease: None,
        };
    let newest_row = Want {
        identity: newest.identity,
        scheduled: false,
        package: None,
        state: ContainedRunState::Running,
        end: None,
        admitted: None,
        catalog: None,
        order: newest_entry.sequence(),
        first_fact_unix_ms: newest_entry.timestamp_unix_ms(),
        settled: None,
        opened: false,
        lease: None,
    }
    .row(head);
    let later_y_row = by_hand(&later_y, &later_y_entry, &later_y_admitted, &later_y_end).row(head);
    // Its terminal, the sweep's, gives its state and outcome; its lease expired.
    let stalled_row = Want {
        identity: stalled.identity,
        scheduled: true,
        package: None,
        state: failed,
        end: Some(ended(&stalled_end, TaskOutcome::Failure)),
        admitted: None,
        catalog: Some(POLICY_TASK),
        order: stalled_entry.sequence(),
        first_fact_unix_ms: stalled_entry.timestamp_unix_ms(),
        settled: None,
        opened: false,
        lease: expired(stalled_lease),
    }
    .row(head);
    let later_x_row = by_hand(&later_x, &later_x_entry, &later_x_admitted, &later_x_end).row(head);
    let early_row = Want {
        identity: early.identity,
        scheduled: true,
        package: Some(MAIN),
        state: failed,
        end: Some(ended(&early_end, TaskOutcome::Failure)),
        admitted: Some(early_admitted.sequence()),
        catalog: Some(POLICY_TASK),
        order: early_entry.sequence(),
        first_fact_unix_ms: early_entry.timestamp_unix_ms(),
        settled: None,
        opened: true,
        lease: expired(early_lease),
    }
    .row(head);

    // Every instance, each run by its own first listing fact in the window.
    let page = whole_page(&database, head, &request(100));
    assert_eq!(page.coverage, complete());
    assert_eq!(page.next, None);
    assert_eq!(
        page.rows,
        vec![
            newest_row.clone(),
            later_y_row.clone(),
            stalled_row.clone(),
            later_x_row,
            early_row,
        ]
    );
    assert_pages_of_one(&database, head, &request(100));
    // Y alone.
    let on_y = QueryRunsRequest {
        instance_id: Some(*y.transport()),
        ..request(100)
    };
    let page = whole_page(&database, head, &on_y);
    assert_eq!(page.rows, vec![newest_row, later_y_row, stalled_row]);
    assert_pages_of_one(&database, head, &on_y);
}

#[test]
fn s4a_m_a_run_by_hand_on_an_instance_the_index_does_not_name_is_listed_either_way() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, SINCE);
    let x = records.instance();
    let z = records.instance();
    // On X a whole run by hand, which the index has rows of. Then Z, a new instance the scheduler
    // has not dispatched to yet, gets its first run by hand, still in its entry phase.
    let earlier = records.run(x);
    records.by_hand(records.tick(), &earlier);
    let earlier_entry = records.entry(records.tick(), &earlier);
    let earlier_admitted = records.admitted(records.tick(), &earlier, MAIN);
    records.started(records.tick(), &earlier);
    let earlier_end = records.ended(records.tick(), &earlier, TaskOutcome::Success);
    let first = records.run(z);
    records.by_hand(records.tick(), &first);
    let first_entry = records.entry(records.tick(), &first);
    let head = ledger.latest_sequence().expect("head");
    ledger.close().expect("close the writer");
    // No row of the index names Z.
    let connection = database
        .read_snapshot_connection(LedgerLocation::QueryLedgerRuns.location())
        .expect("a read-only connection");
    let z_key = views::key(z.transport()).expect("Z's canonical text");
    let indexed =
        super::run_facts::window_facts(&connection, None, (1, head)).expect("the index's rows");
    drop(connection);
    assert!(!indexed.is_empty(), "the index has X's rows");
    assert!(
        indexed
            .iter()
            .all(|row| row.instance_id.as_deref() != Some(z_key.as_str())),
        "{indexed:?}"
    );

    let first_row = Want {
        identity: first.identity,
        scheduled: false,
        package: None,
        state: ContainedRunState::Running,
        end: None,
        admitted: None,
        catalog: None,
        order: first_entry.sequence(),
        first_fact_unix_ms: first_entry.timestamp_unix_ms(),
        settled: None,
        opened: false,
        lease: None,
    }
    .row(head);
    let succeeded = ContainedRunState::Succeeded;
    let earlier_row = Want {
        identity: earlier.identity,
        scheduled: false,
        package: Some(MAIN),
        state: succeeded,
        end: Some(ended(&earlier_end, TaskOutcome::Success)),
        admitted: Some(earlier_admitted.sequence()),
        catalog: None,
        order: earlier_entry.sequence(),
        first_fact_unix_ms: earlier_entry.timestamp_unix_ms(),
        settled: Some(succeeded),
        opened: true,
        lease: None,
    }
    .row(head);

    // Every instance: Z's run is listed, as when Z is asked for.
    let page = whole_page(&database, head, &request(100));
    assert_eq!(page.coverage, complete());
    assert_eq!(page.next, None);
    assert_eq!(page.rows, vec![first_row.clone(), earlier_row]);
    assert_pages_of_one(&database, head, &request(100));
    // Z alone: the same row, member by member.
    let on_z = QueryRunsRequest {
        instance_id: Some(*z.transport()),
        ..request(100)
    };
    let page = whole_page(&database, head, &on_z);
    assert_eq!(page.coverage, complete());
    assert_eq!(page.rows, vec![first_row]);
}

/// The SQLite work of the page `asked` at `head` (its statements' virtual-machine steps), less
/// that of its lookup of the window's first record (`TIME_START`), which follows every record at
/// or after `since_unix_ms` whatever the page reads, as runtime-client's run list's does; and the
/// page.
fn page_work(
    database: &RuntimeDatabase,
    head: u64,
    asked: &QueryRunsRequest,
) -> (u64, QueryRunsPage) {
    let counter = LedgerReadCounter::start();
    let page = whole_page(database, head, asked);
    let steps = counter.vm_steps();
    drop(counter);
    let connection = database
        .read_snapshot_connection(LedgerLocation::QueryLedgerRuns.location())
        .expect("a read-only connection");
    let counter = LedgerReadCounter::start();
    let first = time_start(&connection, asked.since_unix_ms).expect("the window's first record");
    let lookup = counter.vm_steps();
    drop(counter);
    assert!(first.is_some(), "the window holds records");
    let work = steps
        .checked_sub(lookup)
        .expect("the page looks the window's first record up");
    (work, page)
}

#[test]
fn s4a_n_an_instance_without_an_admission_in_the_window_costs_its_own_records_alone() {
    let dir = tempfile::tempdir().expect("state root");
    let (database, ledger) = formal_root(dir.path());
    let records = Records::new(&ledger, T);
    let a = records.instance();
    let b = records.instance();
    // A ran whole before the window, so the index names it; in the window its run fails at its
    // entry check, so the window holds no admission of A and its entry facts are read from the
    // window's first record on. B runs whole, twice.
    whole_run(&records, a, MAIN);
    records.set_time(SINCE);
    let failing = records.run(a);
    records.by_hand(records.tick(), &failing);
    let failing_entry = records.entry(records.tick(), &failing);
    let failing_end = records.ended(records.tick(), &failing, TaskOutcome::Failure);
    for _ in 0..2 {
        whole_run(&records, b, SIDE);
    }
    let on_a = QueryRunsRequest {
        instance_id: Some(*a.transport()),
        until_unix_ms: None,
        ..request(100)
    };
    let failing_row = |head: u64| {
        Want {
            identity: failing.identity,
            scheduled: false,
            package: None,
            state: ContainedRunState::Failed,
            end: Some(ended(&failing_end, TaskOutcome::Failure)),
            admitted: None,
            catalog: None,
            order: failing_entry.sequence(),
            first_fact_unix_ms: failing_entry.timestamp_unix_ms(),
            settled: None,
            opened: false,
            lease: None,
        }
        .row(head)
    };
    let head = ledger.latest_sequence().expect("head");
    let (before, page) = page_work(&database, head, &on_a);
    assert_eq!(page.rows, vec![failing_row(head)]);

    // Sixteen more runs of B, each with its entry fact in the window: A's page reads no more.
    for _ in 0..16 {
        whole_run(&records, b, SIDE);
    }
    let head = ledger.latest_sequence().expect("head");
    let (after, page) = page_work(&database, head, &on_a);
    ledger.close().expect("close the writer");
    assert_eq!(page.rows, vec![failing_row(head)]);
    assert_eq!(
        after, before,
        "the page on A did {before} VM steps beside the window's lookup with B's two runs, \
         {after} with eighteen"
    );
}
