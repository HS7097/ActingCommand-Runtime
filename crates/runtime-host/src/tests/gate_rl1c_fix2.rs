// SPDX-License-Identifier: AGPL-3.0-only

// ROUT-L RL-1c fix round 2 (#411; coordinator work order `rd-1027/brief-rl1c-fix2.md`; re-review
// `rd-1027/v01220-review/rl1c-fix1.md` M2 and L3): `actingd suspended`'s report. Since 0.12.205 by
// the report's own reads (`suspension_report::reads`).
//
// - L3, the deadline: a deadline that passes while the ledger is opened answers
//   `ledger_read_incomplete`, every table `null` and named (`unread`) and `through_sequence` null.
//   The deadline is judged by a fake read clock (`LedgerReadClock`) that moves one step at each
//   look and passes after a fixed number of looks; no sleep, and the test reads no wall clock.
// - L3, a run: a run the deadline leaves unread is shown with `step` null and its frames
//   `unavailable` (`ledger_read_budget_exceeded`).
// - M2: the report does not read the `runtime.fact_recorded` rows: on a ledger with many of them it
//   returns far fewer rows than they are, and its daemon start is the newest `runtime.started`
//   record's, which the derived index names.
//
// The fixture is a closed state root whose ledger an offline writer extends (as #411 A24's gate
// does): two daemon starts' `config.subsystems` facts, optionally one paused scheduled run, and
// then many other workbench facts.

use super::clock_slot_report::ledger_events;
use super::gate_372k2::{slot_sources, slot_task};
use super::*;
use crate::SuspendedReadBudget;
use crate::codes::{HostCode, HostLocation};
use crate::failure_identity::{FailureIdentity, IdentityFrame, IdentityPackage};
use actingcommand_contract::outcome::Outcome;
use actingcommand_contract::{
    AuditInput, CONFIG_SUBSYSTEMS_FACT_KEY, DiagnosticCode, DiagnosticDetailDraft, EventAction,
    EventDraft, EventLinksDraft, EventOrigin, EventPayloadDraft, FactValue, PerformanceContext,
    PolicyControlStateRecord, PolicyDispatchEventData, PolicyExecutionEventData,
    PolicyFailureRecord, PolicyJournalDispatchRecord, PolicyPayloadDraft, PolicyReasonRecord,
    RuntimeFactRecord, RuntimeFactScope, RuntimePayloadDraft, TaskPayloadDraft,
};
use actingcommand_ledger::{
    LedgerMaintenance, LedgerReadClock, Sha256SecretFingerprinter, ThreadStatementRecorder,
};
use actingcommand_runtime_database::MaintenanceLimits;
use serde_json::{Value, json};

/// The State seed of `config` and the offline writer's owner id: neutral fixture words.
const STATE_KEY: &[u8] = b"runtime-host-test-salt";
const WRITER: &str = "rl1c-fix2-offline-writer";
/// The paused pair's task: a neutral id outside the catalog.
pub(super) const PAUSED_TASK: &str = "fixture.rl1c-fix2.paused";
/// Other workbench facts after the latest daemon start: more than one newest-first statement.
pub(super) const LATER_FACTS: u64 = 300;
/// The latest `config.subsystems` fact of the fixture, which the paused run follows.
pub(super) const LATEST_START_UNIX_MS: u64 = POLICY_NOW_UNIX_MS + 2_000;
/// The report's tables.
pub(super) const TABLES: [&str; 9] = [
    "suspended",
    "lifted",
    "repeating",
    "clock_slots",
    "packs",
    "remedies",
    "reruns",
    "held",
    "break_ins",
];

/// The offline writer of a closed state root and what it appends.
pub(super) struct Appender {
    ledger: GlobalLedger,
    issuer: IdentifierIssuer,
    fingerprinter: Sha256SecretFingerprinter,
}

/// One scheduled run [`Appender::run`] writes.
pub(super) struct FixtureRun<'a> {
    pub(super) at_unix_ms: u64,
    pub(super) task_id: &'a str,
    pub(super) instance_id: &'a str,
    pub(super) decision_id: &'a str,
    pub(super) outcome: PolicyExecutionOutcome,
}

fn policy_origin() -> EventOrigin {
    EventOrigin::new(
        EventSource::Scheduler,
        OriginModule::Policy,
        EventActor::Scheduler,
    )
}

fn runtime_origin() -> EventOrigin {
    EventOrigin::new(
        EventSource::Runtime,
        OriginModule::Runtime,
        EventActor::Runtime,
    )
}

/// A run's failure that paused its pair, the `count`th in a row of the same error, recorded at
/// `at_unix_ms`.
pub(super) fn paused(at_unix_ms: u64, count: u16) -> PolicyExecutionOutcome {
    let identity = FailureIdentity {
        base: "page_confirmation_failed".to_owned(),
        key: "0".repeat(12),
        main: IdentityPackage {
            id_hash: "0a1b2c3d".to_owned(),
            hash: "0123456789ab".to_owned(),
        },
        layers: Vec::new(),
        frame: IdentityFrame::None,
    }
    .encode();
    PolicyExecutionOutcome::Failed {
        failure: PolicyFailureRecord {
            outcome: Outcome::new(
                actingcommand_execution_kernel::ExecutionKernelCode::PageConfirmationFailed,
            ),
            failure_identity: Some(identity),
            reported_success: false,
            original_class: PolicyFailureClass::Severe,
            effective_class: PolicyFailureClass::Severe,
            consecutive_same_error: count,
            escalation_streak: count,
            performance_tax_exempt: false,
            retry_attempt: 0,
            disposition: PolicyFailureDisposition::PausedTask,
            retry_at_unix_ms: None,
            runtime_ms: 1_000,
            sensitive: false,
            perf_context: Box::new(PerformanceContext::unavailable(at_unix_ms)),
            condition: None,
        },
    }
}

impl Appender {
    pub(super) fn open(root: &TempDir) -> Self {
        let database = Arc::new(
            RuntimeStateStore::open_database(root.path(), STATE_KEY).expect("the state database"),
        );
        let limits = MaintenanceLimits::default();
        let ledger = LedgerMaintenance::acquire(
            root.path(),
            false,
            limits,
            limits.deadline().expect("deadline"),
        )
        .expect("the ledger's maintenance owner")
        .open_writer(database, WRITER.to_owned())
        .expect("the offline writer");
        Self {
            ledger,
            issuer: IdentifierIssuer::new().expect("identifier issuer"),
            fingerprinter: Sha256SecretFingerprinter::new(WRITER.as_bytes())
                .expect("fingerprinter"),
        }
    }

    /// Appends one record; its sequence.
    pub(super) fn append(
        &self,
        at_unix_ms: u64,
        origin: EventOrigin,
        links: EventLinksDraft,
        payload: EventPayloadDraft,
    ) -> u64 {
        let draft = EventDraft::new(
            self.issuer.mint_event_id().expect("event id"),
            at_unix_ms,
            EventSeverity::Info,
            origin,
            links,
            payload,
        )
        .sanitize(&self.fingerprinter)
        .expect("a fixture record");
        self.ledger
            .append(draft)
            .expect("append a fixture record")
            .sequence()
    }

    /// The links of one policy record without a run.
    fn policy_links(&self) -> EventLinksDraft {
        EventLinksDraft::default()
            .with_request_id(self.issuer.mint_request_id().expect("request id"))
            .with_correlation_id(self.issuer.mint_correlation_id().expect("correlation id"))
            .with_action_id(self.issuer.mint_action_id().expect("action id"))
    }

    /// One daemon start (`runtime.started`); its sequence.
    pub(super) fn started(&self, at_unix_ms: u64) -> u64 {
        self.append(
            at_unix_ms,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
            ),
            EventLinksDraft::default()
                .with_request_id(self.issuer.mint_request_id().expect("request id"))
                .with_correlation_id(self.issuer.mint_correlation_id().expect("correlation id")),
            RuntimePayloadDraft::started(EventAction::RuntimeStart, AuditInput::new()).into(),
        )
    }

    /// One workbench record of the Runtime scope.
    pub(super) fn fact(&self, at_unix_ms: u64, key: &str, value: FactValue) {
        self.append(
            at_unix_ms,
            EventOrigin::new(
                EventSource::Runtime,
                OriginModule::RuntimeFacts,
                EventActor::Runtime,
            ),
            EventLinksDraft::default(),
            RuntimePayloadDraft::fact_recorded(
                RuntimeFactRecord {
                    scope: RuntimeFactScope::Runtime,
                    key: key.to_owned(),
                    value,
                    observed_at_unix_ms: at_unix_ms,
                    source: OriginModule::Runtime,
                    ttl_ms: None,
                },
                AuditInput::new(),
            )
            .into(),
        );
    }

    /// One planning signal of the kind `goal_missed`; its sequence.
    pub(super) fn signal(
        &self,
        at_unix_ms: u64,
        signal_id: &str,
        task_id: &str,
        outcome: Outcome,
    ) -> u64 {
        self.append(
            at_unix_ms,
            policy_origin(),
            self.policy_links(),
            PolicyPayloadDraft::planning_signal_observed(
                PolicyPlanningSignalEventData {
                    signal_id: signal_id.to_owned(),
                    instance_id: POLICY_INSTANCE_ALIAS.to_owned(),
                    task_id: Some(task_id.to_owned()),
                    kind: PolicyPlanningSignalKind::GoalMissed,
                    outcome,
                    observed_at_unix_ms: at_unix_ms,
                    detection_budget: None,
                },
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// The value record of the pair (`task_id`, `instance_id`) that names `dispatches`, in intent
    /// order, and nothing else; its sequence.
    pub(super) fn control(
        &self,
        at_unix_ms: u64,
        (task_id, instance_id): (&str, &str),
        dispatches: Vec<PolicyJournalDispatchRecord>,
    ) -> u64 {
        self.append(
            at_unix_ms,
            policy_origin(),
            self.policy_links(),
            PolicyPayloadDraft::control_state_recorded(
                PolicyControlStateRecord {
                    instance_id: instance_id.to_owned(),
                    task_id: task_id.to_owned(),
                    daily_counts: Vec::new(),
                    window_counts: 0,
                    window_runtime_ms: 0,
                    active_window: None,
                    failure_streak: None,
                    retry_round: None,
                    dispatch_clock: None,
                    condition_reruns: None,
                    failure_settled: None,
                    dispatches,
                    break_in: None,
                },
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// The links of one scheduled run.
    pub(super) fn run_links(&self) -> EventLinksDraft {
        EventLinksDraft::default()
            .with_instance_id(self.issuer.mint_instance_id().expect("instance id"))
            .with_request_id(self.issuer.mint_request_id().expect("request id"))
            .with_correlation_id(self.issuer.mint_correlation_id().expect("correlation id"))
            .with_task_id(self.issuer.mint_task_id().expect("task id"))
            .with_run_id(self.issuer.mint_run_id().expect("run id"))
    }

    /// The dispatch intent of `decision_id`, a run of the pair (`task_id`, `instance_id`) with the
    /// links `links`; its sequence.
    pub(super) fn intent(
        &self,
        at_unix_ms: u64,
        links: &EventLinksDraft,
        (task_id, instance_id): (&str, &str),
        decision_id: &str,
    ) -> u64 {
        let placeholder = |digit: char| format!("sha256:{}", digit.to_string().repeat(64));
        self.append(
            at_unix_ms,
            policy_origin(),
            links
                .clone()
                .with_action_id(self.issuer.mint_action_id().expect("action id")),
            PolicyPayloadDraft::dispatch_intent(
                PolicyDispatchEventData {
                    decision_id: decision_id.to_owned(),
                    task_id: task_id.to_owned(),
                    instance_id: instance_id.to_owned(),
                    operation_id: "operation.rl1c-fix2".to_owned(),
                    procedure_binding_digest: placeholder('b'),
                    reason_chain_id: "reasons.rl1c-fix2".to_owned(),
                    reasons: vec![PolicyReasonRecord(Outcome::relayed("placement_selected"))],
                    catalog_hash: placeholder('c'),
                    catalog_version: 1,
                    input_ledger_position: 1,
                    fact_snapshot_id: "facts.rl1c-fix2".to_owned(),
                    approval_fact_ids: Vec::new(),
                    urgency_milli: 0,
                },
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// The record of a start that refused to settle the run with the links `links`, a run of the pair
    /// (`task_id`, `instance_id`), which the outcome names as its code requires
    /// (`policy_settlement_dispatch_unsettled`); its sequence.
    pub(super) fn refusal(
        &self,
        at_unix_ms: u64,
        links: &EventLinksDraft,
        (task_id, instance_id): (&str, &str),
    ) -> u64 {
        const AT: HostLocation = HostLocation::HoldUnsettledDispatches;
        self.append(
            at_unix_ms,
            runtime_origin(),
            links.clone(),
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                Outcome::new(HostCode::PolicySettlementDispatchUnsettled)
                    .task_id(task_id)
                    .instance_id(instance_id),
                DiagnosticDetailDraft::new("fixture", AT, "runtime_host", AT.as_str()),
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// The policy's record of `run`, whose links are `links`, 100 ms after the run began; its
    /// sequence.
    pub(super) fn execution(&self, links: &EventLinksDraft, run: FixtureRun<'_>) -> u64 {
        let observed_at_unix_ms = run.at_unix_ms + 100;
        self.append(
            observed_at_unix_ms,
            policy_origin(),
            links.clone(),
            PolicyPayloadDraft::execution_recorded(
                PolicyExecutionEventData {
                    decision_id: run.decision_id.to_owned(),
                    task_id: run.task_id.to_owned(),
                    instance_id: run.instance_id.to_owned(),
                    observed_at_unix_ms,
                    outcome: run.outcome,
                },
                AuditInput::new(),
            )
            .into(),
        )
    }

    /// One scheduled run that entered, started a step and ended: its dispatch intent, its rows, its
    /// terminal and the policy's record of `run.outcome`. The dispatch as a value record names it,
    /// once the run is settled as `failures` failed runs in a row: the report reads the intent and
    /// bounds the execution by the completion, here the execution record itself, and never reads the
    /// admission, for which the run's first row stands.
    pub(super) fn run(&self, run: FixtureRun<'_>, failures: u64) -> PolicyJournalDispatchRecord {
        let at_unix_ms = run.at_unix_ms;
        let links = self.run_links();
        let intent_sequence = self.intent(
            at_unix_ms,
            &links,
            (run.task_id, run.instance_id),
            run.decision_id,
        );
        let failure = match &run.outcome {
            PolicyExecutionOutcome::Failed { failure } => Some(failure.outcome.clone()),
            PolicyExecutionOutcome::Succeeded { .. } | PolicyExecutionOutcome::Stopped { .. } => {
                None
            }
        };
        let facts = [
            TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages: vec!["fixture/home".to_owned()],
                matched_page: Some("fixture/home".to_owned()),
                matched: true,
            },
            TaskSemanticFact::EntryRecoveryDecision { required: false },
            TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::Started,
                outcome: None,
            },
            TaskSemanticFact::StepStarted {
                step_index: 0,
                operation_label: "fixture_operation".to_owned(),
                from_page: "fixture/home".to_owned(),
                phase: None,
                external: None,
            },
            TaskSemanticFact::TerminalCommitted {
                task_result: if failure.is_some() {
                    TaskOutcome::Failure
                } else {
                    TaskOutcome::Success
                },
                final_page: Some("fixture/home".to_owned()),
                executed_steps: Some(1),
                outcome: failure,
                failure_severe: false,
                scheduling_disposition: None,
                task_timing: None,
                external_result: None,
            },
        ];
        let mut first_row = None;
        for (offset, fact) in (1..).zip(facts) {
            let sequence = self.append(
                at_unix_ms + offset * 10,
                runtime_origin(),
                links.clone(),
                TaskPayloadDraft::semantic(fact, AuditInput::new()).into(),
            );
            first_row.get_or_insert(sequence);
        }
        let execution = self.execution(&links, run);
        PolicyJournalDispatchRecord {
            intent_sequence,
            admitted_sequence: first_row,
            completed_sequence: Some(execution),
            failures: Some(failures),
        }
    }

    pub(super) fn close(self) {
        self.ledger.close().expect("close the offline writer");
    }
}

/// A closed state root: a host's start and close.
pub(super) fn closed_root() -> TempDir {
    let root = TempDir::new().expect("the state root");
    let clock = Arc::new(ManualRuntimeClock::new(POLICY_NOW_UNIX_MS, 0));
    let host = RuntimeHost::start(
        config(&root).with_runtime_clock(clock),
        Arc::new(FakeProvider::one(
            POLICY_INSTANCE_ALIAS,
            instance_id(),
            Arc::new(FakeState::default()),
        )),
    )
    .expect("start the host");
    host.close().expect("close the host");
    root
}

/// A [`closed_root`], then an earlier and the latest daemon start's `config.subsystems` facts, the
/// paused run when `paused_run`, and `LATER_FACTS` other workbench facts after them, the last of
/// them the head.
pub(super) fn fixture(paused_run: bool) -> TempDir {
    let root = closed_root();
    let appender = Appender::open(&root);
    for at in [LATEST_START_UNIX_MS - 1_000, LATEST_START_UNIX_MS] {
        appender.fact(
            at,
            CONFIG_SUBSYSTEMS_FACT_KEY,
            FactValue::RecordList(Vec::new()),
        );
    }
    if paused_run {
        let at_unix_ms = LATEST_START_UNIX_MS + 1_000;
        appender.run(
            FixtureRun {
                at_unix_ms,
                task_id: PAUSED_TASK,
                instance_id: POLICY_INSTANCE_ALIAS,
                decision_id: "decision.rl1c-fix2.paused",
                outcome: paused(at_unix_ms, 1),
            },
            1,
        );
    }
    for index in 0..LATER_FACTS {
        appender.fact(
            LATEST_START_UNIX_MS + 10_000 + index,
            "task.fixture-filler.attempts",
            FactValue::Integer(i64::try_from(index).expect("a count")),
        );
    }
    appender.close();
    root
}

/// `actingd suspended` on the closed root within `budget`.
pub(super) fn report_within(root: &TempDir, budget: SuspendedReadBudget) -> Value {
    let host = config(root);
    let sources = slot_sources(1, &[slot_task(&[600], 1)], None);
    crate::suspension_report_within(
        &SuspensionReportRequest {
            config_path: Path::new("actingd.config.json"),
            config_modified_unix_ms: None,
            host: &host,
            catalog: &sources,
        },
        budget,
    )
    .unwrap_or_else(|error| panic!("actingd suspended: {error}"))
}

/// The report on `root` under a deadline the fake read clock passes after `ahead` looks.
pub(super) fn report_at(root: &TempDir, ahead: u64) -> Value {
    let clock = LedgerReadClock::arm(ahead);
    let report = report_within(root, SuspendedReadBudget::until(Some(clock.deadline())));
    drop(clock);
    report
}

/// The looks the whole report takes at its deadline when the deadline never passes.
pub(super) fn looks_of_whole_report(root: &TempDir) -> u64 {
    let never = LedgerReadClock::arm(u64::MAX);
    let report = report_within(root, SuspendedReadBudget::until(Some(never.deadline())));
    let looks = never.looks();
    drop(never);
    assert_eq!(report["unread"], json!([]), "setup: {report:#}");
    looks
}

/// The fewest looks in `0..=high` at which `holds(report)`, which fails at none and holds at
/// `high` and at every count above the fewest.
pub(super) fn fewest_looks(root: &TempDir, high: u64, holds: impl Fn(&Value) -> bool) -> u64 {
    let (mut low, mut high) = (0_u64, high);
    assert!(
        !holds(&report_at(root, low)),
        "setup: no look holds nothing"
    );
    assert!(holds(&report_at(root, high)), "setup: every look holds it");
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if holds(&report_at(root, middle)) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

pub(super) fn warnings(report: &Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .unwrap_or_else(|| panic!("warnings is a list: {report:#}"))
        .iter()
        .map(|warning| warning.as_str().expect("a text warning").to_owned())
        .collect()
}

/// A report whose opening its deadline passed in: every table `null` and named, and
/// `ledger_read_incomplete` last.
pub(super) fn assert_nothing_read(report: &Value) {
    assert_eq!(
        warnings(report).last().map(String::as_str),
        Some("ledger_read_incomplete"),
        "{report:#}"
    );
    for table in TABLES {
        assert!(
            report.get(table).is_some_and(Value::is_null),
            "{table}: {report:#}"
        );
    }
    assert_eq!(report["unread"], json!(TABLES), "{report:#}");
    assert_eq!(report["through_sequence"], Value::Null, "{report:#}");
}

/// The ledger's head sequence, its newest daemon start's time, and how many
/// `runtime.fact_recorded` rows it holds.
pub(super) fn ledger_says(root: &TempDir) -> (u64, Option<u64>, usize) {
    let events = ledger_events(root);
    let head = events
        .iter()
        .map(PersistedEvent::sequence)
        .max()
        .expect("a ledger record");
    let started = events
        .iter()
        .filter(|event| {
            matches!(
                event.payload(),
                EventPayload::Runtime(
                    actingcommand_contract::RuntimePayload::Started(_)
                        | actingcommand_contract::RuntimePayload::Takeover(_)
                )
            )
        })
        .max_by_key(|event| event.sequence())
        .map(PersistedEvent::timestamp_unix_ms);
    let facts = events
        .iter()
        .filter(|event| event.event_type() == EventType::RuntimeFactRecorded)
        .count();
    (head, started, facts)
}

/// L3 (work order item 3, the deadline path): the deadline passes while the ledger is opened (the
/// fake read clock lets the read take `AHEAD` looks, and the same read takes more): the report
/// answers `ledger_read_incomplete` last, with every table `null` and named and `through_sequence`
/// null. With a deadline that never passes the same read answers complete.
#[test]
fn rl1c_fix2_a_deadline_passing_during_the_main_read_answers_incomplete() {
    const AHEAD: u64 = 1;
    let root = fixture(true);
    let (head, _, _) = ledger_says(&root);

    let never = LedgerReadClock::arm(u64::MAX);
    let complete = report_within(&root, SuspendedReadBudget::until(Some(never.deadline())));
    let looks = never.looks();
    drop(never);
    assert_eq!(complete["through_sequence"], json!(head), "{complete:#}");
    assert_eq!(complete["unread"], json!([]), "{complete:#}");
    assert!(
        looks > AHEAD,
        "the read looks at its deadline more than {AHEAD} times: {looks}"
    );

    let clock = LedgerReadClock::arm(AHEAD);
    let report = report_within(&root, SuspendedReadBudget::until(Some(clock.deadline())));
    assert!(
        clock.looks() > AHEAD,
        "the read went on until its deadline passed: {} looks",
        clock.looks()
    );
    drop(clock);
    assert_nothing_read(&report);
}

/// L3 (work order item 3, the per-run path): at the fewest looks at which the pairs' tables are
/// read whole, the deadline passes before the paused pair's run is read: the pair is listed with
/// `step` null and its frames' comparison `unavailable` with `ledger_read_budget_exceeded`, and the
/// report warns `ledger_read_incomplete`. Without the bound the same pair has its step and no such
/// comparison.
#[test]
fn rl1c_fix2_a_run_left_unread_has_no_step_and_unavailable_frames() {
    let root = fixture(true);
    let (head, _, _) = ledger_says(&root);
    let looks = looks_of_whole_report(&root);
    let listed = fewest_looks(&root, looks, |report| report["suspended"].is_array());

    let bounded = report_at(&root, listed);
    assert_eq!(bounded["through_sequence"], json!(head), "{bounded:#}");
    let pair = &bounded["suspended"][0];
    assert_eq!(pair["task_id"], json!(PAUSED_TASK), "{bounded:#}");
    for of_the_run in ["run_failure", "severity", "step", "detail"] {
        assert_eq!(pair[of_the_run], Value::Null, "{of_the_run}: {bounded:#}");
    }
    let comparison = &pair["frames"]["comparison"];
    assert_eq!(comparison["status"], json!("unavailable"), "{bounded:#}");
    assert_eq!(
        comparison["outcome"]["code"],
        json!("ledger_read_budget_exceeded"),
        "{bounded:#}"
    );
    assert_eq!(
        warnings(&bounded).last().map(String::as_str),
        Some("ledger_read_incomplete"),
        "{bounded:#}"
    );

    let whole = report_within(&root, SuspendedReadBudget::until(None));
    let pair = &whole["suspended"][0];
    assert_eq!(pair["task_id"], json!(PAUSED_TASK), "{whole:#}");
    assert!(
        !pair["step"].is_null(),
        "the run read has a step: {whole:#}"
    );
    assert_ne!(
        pair["frames"]["comparison"]["outcome"]["code"],
        json!("ledger_read_budget_exceeded"),
        "{whole:#}"
    );
    assert!(
        !warnings(&whole).contains(&"ledger_read_incomplete".to_owned()),
        "{whole:#}"
    );
}

/// M2 (work order item 2), since 0.12.205: with many `runtime.fact_recorded` rows after the latest
/// daemon start, the report's statements return fewer rows together than those facts are, and
/// `daemon_started_at_unix_ms` is the time of the newest `runtime.started` record, which the
/// derived index names.
#[test]
fn rl1c_fix2_the_daemon_start_is_read_by_the_index_and_no_fact_row_is() {
    let root = fixture(false);
    let (head, started, fact_rows) = ledger_says(&root);
    assert!(started.is_some(), "setup: the host started");

    let recorder = ThreadStatementRecorder::start();
    let report = report_within(&root, SuspendedReadBudget::until(None));
    let rows = recorder.take().iter().map(|run| run.rows).sum::<u64>();
    drop(recorder);
    assert!(
        rows < u64::try_from(fact_rows).expect("a count"),
        "the report read {rows} rows of a ledger with {fact_rows} fact rows"
    );
    assert_eq!(report["through_sequence"], json!(head), "{report:#}");
    assert_eq!(
        report["daemon_started_at_unix_ms"],
        json!(started),
        "{report:#}"
    );
    assert!(
        !warnings(&report)
            .iter()
            .any(|warning| warning == "daemon_start_unknown" || warning == "ledger_read_incomplete"),
        "{report:#}"
    );
}
