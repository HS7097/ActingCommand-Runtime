// SPDX-License-Identifier: AGPL-3.0-only

use super::facts::FactPublicationPurpose;
use super::lease::HostClaim;
use super::reading_misses::{ReadingKind, RunReadings};
use super::resource_fence::UnconfirmedResources;
use super::runtime_facts::{TASK_GAME_FACT_KEY, TASK_PAGE_FACT_KEY, TASK_SERVER_FACT_KEY};
use super::*;
use crate::codes::{HostCode, HostLocation};
use crate::error::spelled;
use crate::recovery_read::{LedgerPages, RECOVERY_PAGE_EVENTS};
use crate::resource_adjustment::{
    AdjustmentPlan, ConfirmationInput, PlannedAdjustment, PlannedBase, PlannedPublication,
    PreRunRecord, ReadingFrameInput,
};
use actingcommand_contract::codes::{
    ContractLocation, DeviceSelfCheckFailure, RuntimeErrorCode, SharedCode,
};
use actingcommand_contract::outcome::{CauseRelation, Code, CodeStr, Location, Outcome, RunOrigin};
use actingcommand_contract::{
    CaptureBackendName, CaptureExtent, CaptureGeometryObservation, DIRECT_TASK_RUN_CLAIM_WAIT_MS,
    DesignatedEffectTally, InstanceRunReset, SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS,
    SchedulingDrainSummary, TaskGeometryConclusion, TaskGeometryFailure, TaskGeometryFrame,
    TaskGeometryObservation, TaskGeometryPhase, TaskGeometryRecheckTrigger,
    TaskGeometryUnknownReason, TaskRunIdentity,
};
use actingcommand_execution_kernel::{
    CaptureGeometrySessionRef, CaptureLinks, ContainedTaskGuardEvaluation, DesignatedEffectCap,
    ExecutionKernelCode, FrameOwner, ListReadingDeclaration, ListReadingMiss, ListReadingRows,
    ResourceAdjustmentResult, ResourceReadingProblem, ResourceReadingValue, Scene, StepPacing,
};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_CONTAINED_TASK_OCR_FAILURE_DETAIL_BYTES: usize = 64 * 1024;
/// How often an instance pause re-reads its instance's in-flight contained runs (and, in stage
/// (c), its lease and owed client resets).
pub(super) const SCHEDULING_PAUSE_DRAIN_POLL_INTERVAL: Duration = Duration::from_millis(20);
/// #480 PG-2c fix round 1: how long a person's (`stand`) instance pause waits before it tries again
/// a session close whose lease was refused (`close_refused`) or a check of its stages that failed
/// without being fatal (`check_failed`); its other checks (lifted, shutdown, what is in the way)
/// keep [`SCHEDULING_PAUSE_DRAIN_POLL_INTERVAL`].
pub(super) const SCHEDULING_PAUSE_RETRY_INTERVAL: Duration = Duration::from_secs(10);
const CONTAINED_TASK_POST_ADMISSION_OCR_FAILED: &str =
    SharedCode::ContainedTaskPostAdmissionOcrFailed.as_str();
const PREVIOUS_EPOCH_SETTLEMENT_OPERATION: HostLocation =
    HostLocation::SettlePreviousEpochContainedRuns;
/// #411 A65 (R3): the runtime fact (Runtime scope, an integer) that names the start event
/// sequence of the start that last completed the previous-epoch settlement of direct runs.
pub(super) const CONTAINED_SETTLEMENT_FACT_KEY: &str = "host.contained_settlement";

#[cfg(test)]
thread_local! {
    /// Incident 12-27, tests: the hook around the next cancel's read of the end of its run's lease
    /// on this thread (`cancel_contained_task`).
    pub(crate) static AROUND_CANCEL_LEASE_READ: super::AroundReadForTest =
        const { std::cell::RefCell::new(None) };
}

/// #405 N-2 (0.12.25): the start anchors a start's settlement reads and records: `previous`, the
/// start `host.contained_settlement` named before this start (the last start that completed its
/// settlement; none without the fact), and `current`, this start's own start event sequence (none
/// when the ledger holds no start event). The idle record is bound to them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct StartAnchors {
    pub(super) previous: Option<u64>,
    pub(super) current: Option<u64>,
}

/// Workflow #485 START-1 (register §1.489): what one start's settlement of the direct runs of
/// earlier epochs read, printed as the developer line `actingd contained_settlement runs=<n>
/// finished=<n> read=<n> records=<n>` once the settlement has completed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ContainedSettlementReads {
    /// The runs with a record in the range, from the ledger's link rows.
    pub(crate) runs: u64,
    /// Of them, the runs with one terminal and at most one package admission in the range,
    /// finished and not read.
    pub(crate) finished: u64,
    /// The runs read: their records of the range, then those the settlement reads of them.
    pub(crate) read: u64,
    /// The payload records the settlement read: the terminals and package admissions by type,
    /// and every record of every read of the runs read (each read counted).
    pub(crate) records: u64,
}

impl std::fmt::Display for ContainedSettlementReads {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "runs={} finished={} read={} records={}",
            self.runs, self.finished, self.read, self.records
        )
    }
}

/// Workflow #485 START-1: one step of the settlement, at the ledger sequence it sorts by: a run's
/// first semantic fact, settled there; or a semantic fact of a run read that lacks the run's
/// identity, where the settlement stops (`contained_task_identity_missing`).
enum SettlementStep {
    Settle(Box<PersistedEvent>),
    IdentityMissing(u64),
}

impl SettlementStep {
    fn sequence(&self) -> u64 {
        match self {
            Self::Settle(event) => event.sequence(),
            Self::IdentityMissing(sequence) => *sequence,
        }
    }
}

/// A number of records as the settlement counts them.
fn record_count(records: usize) -> u64 {
    u64::try_from(records).unwrap_or(u64::MAX)
}

/// Workflow #369 Q-2, W-3: the run time a direct task run keeps after its wait; its wait cap is
/// min(`DIRECT_TASK_RUN_CLAIM_WAIT_MS`, the run's remaining deadline minus this).
const DIRECT_TASK_RUN_MINIMUM_RUN_MS: u64 = 30_000;

/// Workflow #369 Q-2, W-3: a direct task run's wait cap at its enqueue: min(60 s, the receipt
/// deadline's remaining time − the 30 s run budget). A remainder of 0 or less is a cap of 0.
fn direct_task_run_claim_cap_ms(receipt_deadline_monotonic_ms: u64, now_monotonic_ms: u64) -> u64 {
    receipt_deadline_monotonic_ms
        .saturating_sub(now_monotonic_ms)
        .saturating_sub(DIRECT_TASK_RUN_MINIMUM_RUN_MS)
        .min(DIRECT_TASK_RUN_CLAIM_WAIT_MS)
}

/// Workflow #463 S3-8: the refusal `code` of a direct run's given value of the variable `name` of
/// the package `package_id`, with the word `problem` when its cause has one: Denied at
/// `check_run_variables`, `invalid_request`, before any record, claim or lease.
fn run_variable_refused(
    code: HostCode,
    package_id: &str,
    name: &str,
    problem: Option<actingcommand_contract::VariableProblem>,
) -> RequestFailure {
    let error = RuntimeHostError::request(
        code,
        HostLocation::CheckRunVariables,
        RuntimeErrorCode::InvalidRequest,
    )
    .with_outcome_values(|outcome| {
        let outcome = outcome.package_id(package_id).variable_name(name);
        match problem {
            Some(problem) => outcome.variable_problem(problem),
            None => outcome,
        }
    });
    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
}

/// Reads one original run identity without creating identifiers or producer authority.
fn contained_task_recovery_identity(
    events: &[PersistedEvent],
    operation: impl Into<Location>,
) -> Result<Option<(TaskRunIdentity, Option<LeaseId>)>, RequestFailure> {
    let operation: Location = operation.into();
    let invalid = || {
        RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
            HostCode::ContainedTaskRecoveryIdentityInvalid,
            operation,
            RuntimeErrorCode::RuntimeHalted,
        ))
    };
    let mut identity = None;
    let mut lease_id = None;
    for event in events {
        if matches!(
            event.payload(),
            EventPayload::Task(TaskPayload::Semantic(_))
        ) {
            let found = TaskRunIdentity::from_semantic_event(event.payload(), event.links())
                .ok_or_else(invalid)?;
            if identity.is_some_and(|previous| previous != found) {
                return Err(invalid());
            }
            identity = Some(found);
        }
        if let Some(found) = event.links().lease_id().copied() {
            if lease_id.is_some_and(|previous| previous != found) {
                return Err(invalid());
            }
            lease_id = Some(found);
        }
    }
    if let Some(identity) = identity {
        if events
            .iter()
            .any(|event| !identity.matches_links(event.links()))
        {
            return Err(invalid());
        }
        Ok(Some((identity, lease_id)))
    } else {
        Ok(None)
    }
}
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ContainedTaskCheckpointIdentity {
    request_id: RequestId,
    instance_id: InstanceId,
    lease_id: LeaseId,
}

#[cfg(test)]
impl ContainedTaskCheckpointIdentity {
    pub(super) const fn new(
        request_id: RequestId,
        instance_id: InstanceId,
        lease_id: LeaseId,
    ) -> Self {
        Self {
            request_id,
            instance_id,
            lease_id,
        }
    }

    pub(crate) const fn request_id(&self) -> RequestId {
        self.request_id
    }

    pub(crate) const fn instance_id(&self) -> InstanceId {
        self.instance_id
    }

    pub(crate) const fn lease_id(&self) -> LeaseId {
        self.lease_id
    }
}

/// Where a contained-task checkpoint hook runs.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContainedTaskCheckpointPoint {
    /// Before the run's `PackageAdmitted` fact.
    PackageAdmitted,
    /// Workflow #369 E3 (#670 final review): a run's terminal, after the check that its lease
    /// is current and before the terminal is appended.
    BeforeTerminalAppend,
    /// Workflow #369 E3 (#670 final review M-1): a failed scheduled run's lease end, after its
    /// terminal and before the admission guard is taken.
    FailedRunLeaseEnd,
    /// #411 A64 (ruling C-43): a run's end work, after its execution ended and before the
    /// diagnostic seal, the capture summary and the terminal.
    EndWork,
    /// #419 DIAG-RUN: a run's end work, after its diagnostic was sealed, failed or aborted, and
    /// before the capture summary and the terminal.
    DiagnosticEnded,
    /// ISO-5a (#419, ISO-M row B17): a lease release (a run's own, after its terminal), after its
    /// first validation and before the admission guard is taken.
    ReleaseValidated,
    /// Workflow #429 R-6b2 (answer 8): a scheduled run's preparation, after its control entered
    /// the run registry and before its package is read.
    ScheduledPreparation,
    /// LEASE-GONE (the coordinator's ruling of 12-10, test 2): a run's execution ended, before
    /// its end phase is entered.
    ExecutionEnded,
}

#[cfg(test)]
pub(super) struct ContainedTaskCheckpointTestHook {
    pub(super) point: ContainedTaskCheckpointPoint,
    /// `None`: the run on the hook's lease, whatever its request.
    pub(super) request_id: Option<RequestId>,
    pub(super) instance_id: InstanceId,
    pub(super) lease_id: Option<LeaseId>,
    pub(super) execution_thread: std::thread::ThreadId,
    pub(super) action: Box<dyn FnOnce(ContainedTaskCheckpointIdentity) + Send>,
    pub(super) consumed: Arc<AtomicU64>,
    pub(super) observed: Arc<Mutex<Option<ContainedTaskCheckpointIdentity>>>,
}

#[cfg(test)]
pub(crate) struct ContainedTaskCheckpointTestControl {
    pub(super) consumed: Arc<AtomicU64>,
    pub(super) observed: Arc<Mutex<Option<ContainedTaskCheckpointIdentity>>>,
}

#[cfg(test)]
impl ContainedTaskCheckpointTestControl {
    pub(crate) fn consumed(&self) -> u64 {
        self.consumed.load(Ordering::Acquire)
    }

    pub(crate) fn observed(&self) -> RuntimeHostResult<Option<ContainedTaskCheckpointIdentity>> {
        Ok(*lock(
            &self.observed,
            crate::codes::test_spellings::TestLocation::ReadContainedTaskCheckpointTestControl,
        )?)
    }
}

/// RUN-SCOPE (0.12.149), tests: the hook a test runs on one contained run's run object
/// (`RuntimeHost::before_run_kernel_for_test`).
#[cfg(test)]
pub(super) type RunObjectHookForTest = Box<dyn FnOnce(&mut RunObjectForTest<'_, '_>) + Send>;

/// RUN-SCOPE (0.12.149), tests: one contained run's own run object, before its kernel's first
/// request. A test sends the run's requests on it as a kernel would; each refusal is answered as
/// the kernel would meet it ([`AnsweredForTest`]).
#[cfg(test)]
pub(crate) struct RunObjectForTest<'r, 'a> {
    run: &'r mut RuntimeContainedTask<'a>,
}

/// RUN-SCOPE (0.12.149), tests: how a request of a run, or the run's end, was refused.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AnsweredForTest {
    /// The failure's code, typed as its outcome carries it.
    pub(crate) code: CodeStr,
    pub(crate) poison_runtime: bool,
    pub(crate) fatal: bool,
    /// The task failure evidence: its outcome's code and whether it is severe.
    pub(crate) evidence: Option<(CodeStr, bool)>,
    /// Whether the failure's scope at the run's instance is `Global`.
    pub(crate) global: bool,
    /// Whether the failure is a breach of the run's own account.
    pub(crate) breach: bool,
}

#[cfg(test)]
impl RunObjectForTest<'_, '_> {
    fn answered(&self, failure: &RequestFailure) -> AnsweredForTest {
        AnsweredForTest {
            code: failure.error.outcome().code().clone(),
            poison_runtime: failure.poison_runtime,
            fatal: failure.error.is_fatal(),
            evidence: failure
                .task_failure
                .as_ref()
                .map(|evidence| (evidence.outcome.code().clone(), evidence.severe)),
            global: failure.error.scope_at(Some(self.run.token.instance_id()))
                == crate::FailureScope::Global,
            breach: failure.error.is_run_breach(),
        }
    }

    /// The run's capture of one frame.
    pub(crate) fn capture(&mut self) -> Result<(), AnsweredForTest> {
        let answer = self.run.capture().map(|_| ());
        answer.map_err(|failure| self.answered(&failure))
    }

    /// The run's input `action`, decided on no frame.
    pub(crate) fn input(&mut self, action: InputAction) -> Result<(), AnsweredForTest> {
        let answer = self.run.input(action, None);
        answer.map_err(|failure| self.answered(&failure))
    }

    /// The seed of the step `step_index` of the operation `operation_label`.
    pub(crate) fn action_seed(
        &mut self,
        step_index: u32,
        operation_label: &str,
    ) -> Result<(), AnsweredForTest> {
        let answer = self
            .run
            .action_seed(step_index, operation_label)
            .map(|_| ());
        answer.map_err(|failure| self.answered(&failure))
    }

    /// The run's record `trace`.
    pub(crate) fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), AnsweredForTest> {
        let answer = self.run.record(trace);
        answer.map_err(|failure| self.answered(&failure))
    }

    /// Workflow #526 standby: asks the run to stop at its next checkpoint, as a person's instance
    /// pause asks a run that outlived its drain timeout; whether this call set the reason.
    pub(crate) fn ask_to_pause(&self) -> bool {
        self.run.control.request_pause_cancel()
    }

    /// What the run ends with when its kernel returns a success
    /// (`RuntimeContainedTask::settle_breach`).
    pub(crate) fn settle_success(&mut self) -> Result<(), AnsweredForTest> {
        let mut execution = Ok(ContainedTaskOutcome {
            outcome: TaskOutcome::Success,
            final_page: None,
            executed_steps: 0,
            selected_scheduling_outcome: None,
            designated_effect_caps: Vec::new(),
        });
        self.run.settle_breach(&mut execution);
        self.ended(execution)
    }

    /// What the run ends with when its kernel returns another breach of the run, of `code`, met
    /// with no request in between (`RuntimeContainedTask::settle_breach`).
    pub(crate) fn settle_other_breach(&mut self, code: HostCode) -> Result<(), AnsweredForTest> {
        let mut execution = Err(ContainedTaskRunError::NonfatalOperation(run_breach(
            code,
            ContractLocation::RunContainedTask,
        )));
        self.run.settle_breach(&mut execution);
        self.ended(execution)
    }

    fn ended(
        &self,
        execution: Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
    ) -> Result<(), AnsweredForTest> {
        match execution {
            Ok(_) => Ok(()),
            Err(
                ContainedTaskRunError::Boundary(failure)
                | ContainedTaskRunError::NonfatalOperation(failure),
            ) => Err(self.answered(&failure)),
            Err(ContainedTaskRunError::Task(error)) => {
                panic!(
                    "the run ended with a kernel failure: {}",
                    error.code().as_str()
                )
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct ContainedTaskTerminalDraft {
    pub(super) task_id: IssuedTaskId,
    pub(super) run_id: IssuedRunId,
    pub(super) outcome: TaskOutcome,
    pub(super) intent_already_recorded: bool,
    pub(super) final_page: Option<String>,
    pub(super) executed_steps: Option<u32>,
    /// Workflow #411 A23: the steps the run's own package dispatched, without those of its
    /// prerequisite, return-home, navigation, entry recovery and interrupt layers; they choose
    /// the final-page rule of the scheduling outcome (with `None` the run's total chooses it).
    /// In memory only.
    pub(super) own_executed_steps: Option<u32>,
    /// A failed or cancelled run's failure: the terminal's outcome (ledger revision 3; the
    /// terminal's severity is its category, so no separate severity is kept).
    pub(super) failure: Option<Outcome>,
    /// The failure point's verdict that the failure must pause the task: the terminal's
    /// `failure_severe` (see [`terminal_failure_severe`]). Only a failed terminal sets it.
    pub(super) failure_severe: bool,
    pub(super) scheduling_outcome: Option<(String, SchedulingOutcomeDeclaration)>,
    pub(super) selected_scheduling_outcome: Option<String>,
    /// Workflow #390 OUT-2: the caps the run held its designated effect set to; empty without
    /// a set.
    pub(super) designated_effect_caps: Vec<DesignatedEffectCap>,
    pub(super) capture_summary: Option<CapturePipelineSummary>,
    pub(super) task_timing: Option<Box<actingcommand_contract::TaskTimingObservations>>,
    /// Readings a successful run took (Workflow #335 S5b, #384 D2-S2); in memory only.
    pub(super) resource_readings: Option<ContainedTaskResourceReadings>,
    /// UPD-1 (design §3.3): the instance of a run whose successful terminal first records the
    /// instance's `health.application.update_required` false: a `store_update` package's own run,
    /// or (#503 UPD-START) a run of the instance's own startup package, however it started. In
    /// memory only.
    pub(super) update_clear_alias: Option<UpdateClearAlias>,
    /// Ledger revision 14 (Workflow #501 L-1, LD4; S4): the result of the external step the run
    /// ended in, its program not having exited by itself; only a failed or cancelled terminal
    /// carries it, every other one none.
    pub(super) external_result: Option<Box<actingcommand_contract::ExternalStepResult>>,
}

/// UPD-1 (design §3.3), #503 UPD-START: whose `health.application.update_required` a successful
/// terminal first records false, and on what
/// (`HostShared::clear_application_update_before_terminal`). In memory only.
#[derive(Clone)]
pub(super) struct UpdateClearAlias {
    /// The run's registered instance alias, the fact's scope.
    pub(super) alias: String,
    /// #503 UPD-START: the run is one of the instance's own startup package, which writes only
    /// while the active record is `true` (with `false`, or none yet, it appends nothing); a
    /// `store_update` package's own run (`false` here) writes whatever the record.
    pub(super) startup: bool,
}

/// The failure point's verdict that a failed run must pause its task: the terminal's
/// `failure_severe` (Workflow #378 A3, model section 8.1; coordinator ruling 9, 2026-10-13).
/// `severe` is the verdict where the failure arose (the run poisoned the Runtime or its error
/// was fatal); a `linear_steps` main package's device backend failure that did not poison the
/// Runtime is rerun only and so not severe (R25-2). The policy class follows the verdict
/// (`actingcommand_contract::scheduled_failure_class`) in the live settlement, the startup
/// recovery and the ledger alike.
fn terminal_failure_severe(
    severe: bool,
    failure: &Outcome,
    poison_runtime: bool,
    linear_main: bool,
) -> bool {
    severe
        && !(linear_main
            && !poison_runtime
            && crate::failure_identity::RERUN_ONLY_BACKEND_FAILURES
                .contains(&failure.code().as_str()))
}

/// The resource readings a successful run took (Workflow #335 S5b; Workflow #384 D2-S2: on every
/// frame it handed to recognition), carried in memory from the kernel traces to the terminal,
/// which publishes each one as an instance fact. Never serialized.
#[derive(Clone)]
pub(super) struct ContainedTaskResourceReadings {
    /// The fact scope: the run's registered instance alias.
    pub(super) instance_alias: String,
    /// The admitted package's entry task id (`source_detector`).
    pub(super) task_label: String,
    /// The admitted package identity as SHA-256 hex (`resource_bundle_hash`).
    pub(super) resource_bundle_hash: String,
    /// The frames whose readings held, in hand-off order.
    pub(super) frames: Vec<JoinedReadingFrame>,
    /// Workflow #384 D2-S3: the frame each confirmation of an operation that declares
    /// adjustments was made on, in confirmation order.
    pub(super) confirmation_frames: Vec<IssuedFrameId>,
    /// Workflow #384 D2-S3: the plan of the run's confirmed adjustments, when it confirmed any.
    pub(super) adjustments: Option<AdjustmentPlan>,
    /// Workflow #428 S168-4: the lists the run read whole, in the order its steps read them.
    pub(super) lists: Vec<JoinedListReading>,
}

/// Workflow #384 D2-S2: the readings that held on one frame handed to recognition.
#[derive(Clone)]
pub(super) struct JoinedReadingFrame {
    /// The frame's device capture time (`observed_at_unix_ms`).
    pub(super) captured_at: SystemTime,
    pub(super) frame_id: IssuedFrameId,
    /// In mark order.
    pub(super) readings: Vec<ResourceReadingValue>,
}

/// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", "Publication"): one
/// list a `read_list` step read whole, kept in memory until the run's successful end publishes
/// it: the frame its end check passed on (its device capture time and id), the step's
/// declaration and the rows.
#[derive(Clone)]
pub(super) struct JoinedListReading {
    pub(super) captured_at: SystemTime,
    pub(super) frame_id: IssuedFrameId,
    pub(super) declaration: ListReadingDeclaration,
    pub(super) list: ListReadingRows,
}

/// Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", "Publication"): the
/// instance fact of one list read whole: one inline `record_list` record under the list's
/// `fact_key`, observed when the frame its end check passed on was captured, valid for its
/// `valid_for_ms` from the detector contract, at the lowest confidence of its rows' features;
/// its detector names the entry task and the operation, its snapshot the run, the frame and the
/// operation. `None` for a lifetime the fact record cannot hold.
fn list_reading_fact_record(
    writer: ListRecordWriter<'_>,
    joined: &JoinedListReading,
    observed_at_unix_ms: u64,
    run_text: &str,
    frame_text: &str,
) -> Option<FactRecord> {
    let declaration = &joined.declaration;
    Some(FactRecord {
        scope: FactScope::Instance {
            instance_id: writer.instance_alias.to_owned(),
        },
        key: declaration.fact_key.clone(),
        content: FactContent::Inline {
            value: ContractFactValue::RecordList(joined.list.rows.clone()),
        },
        observed_at_unix_ms,
        expires_at_unix_ms: Some(observed_at_unix_ms.checked_add(declaration.valid_for_ms)?),
        ttl_policy: Some(actingcommand_contract::FactTtlPolicy {
            minimum_ms: declaration.valid_for_ms,
            maximum_ms: declaration.valid_for_ms,
            source: actingcommand_contract::FactTtlSource::DetectorContract,
        }),
        confidence_milli: joined.list.confidence_milli,
        source_detector: format!(
            "{}{}/{}",
            actingcommand_contract::LIST_READING_DETECTOR_PREFIX,
            writer.task_label,
            declaration.operation_id
        ),
        source_snapshot_id: actingcommand_contract::list_reading_snapshot_id(
            run_text,
            frame_text,
            &declaration.operation_id,
        ),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: writer.resource_bundle_hash.to_owned(),
        invalidate_on: Vec::new(),
    })
}

/// Workflow #482 K1-L (`contracts/resource-readings.md`, "List readings", "How many were passed
/// over"): the instance fact of how many positions the list of `declaration` passed over, under
/// the key `key` its reading declares, beside the list's own record `list`: the list's scope,
/// observation, expiry, lifetime, detector, package and invalidations; the count as an inline
/// integer at the confidence 1000 (the scan's count of what it passed over, which no feature's
/// confidence lowers); the list's snapshot with `/passed_over` after it. `None` when the
/// declaration counts nothing, which admission never lets a reading that declares the key do.
fn list_passed_over_fact_record(
    list: &FactRecord,
    declaration: &ListReadingDeclaration,
    key: &str,
    run_text: &str,
    frame_text: &str,
) -> Option<FactRecord> {
    Some(FactRecord {
        scope: list.scope.clone(),
        key: key.to_owned(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(i64::from(declaration.passed_over?)),
        },
        observed_at_unix_ms: list.observed_at_unix_ms,
        expires_at_unix_ms: list.expires_at_unix_ms,
        ttl_policy: list.ttl_policy.clone(),
        confidence_milli: 1000,
        source_detector: list.source_detector.clone(),
        source_snapshot_id: actingcommand_contract::list_reading_passed_over_snapshot_id(
            run_text,
            frame_text,
            &declaration.operation_id,
        ),
        schema_version: list.schema_version.clone(),
        resource_bundle_hash: list.resource_bundle_hash.clone(),
        invalidate_on: list.invalidate_on.clone(),
    })
}

/// Workflow #428 S168-LB1a: what names the writer of a list's record: the run's instance alias,
/// its entry task and its package's `resource_bundle_hash`, as the run's end publishes it.
#[derive(Clone, Copy)]
struct ListRecordWriter<'a> {
    instance_alias: &'a str,
    task_label: &'a str,
    resource_bundle_hash: &'a str,
}

impl<'a> ListRecordWriter<'a> {
    fn of(readings: &'a ContainedTaskResourceReadings) -> Self {
        Self {
            instance_alias: &readings.instance_alias,
            task_label: &readings.task_label,
            resource_bundle_hash: &readings.resource_bundle_hash,
        }
    }
}

/// Workflow #428 S168-LB1a (LB1-5b; `contracts/resource-readings.md`, "List readings", "Rows"):
/// whether one list read whole, published as `record`, is larger than one observation holds
/// (`MAX_FACT_OBSERVATION_BYTES`, 512 KiB), measured on the observation's encoding as its check
/// measures it. Such a list is a miss of the list, `list_bytes_exceeded`; a record that does not
/// encode is left to the publication's check, which refuses it as before.
pub(crate) fn list_record_over_observation_bytes(record: &FactRecord) -> bool {
    #[cfg(test)]
    if let Some(limit) = list_observation_bytes_for_test(&record.key) {
        return serde_json::to_vec(&actingcommand_contract::FactObservation {
            records: vec![record.clone()],
        })
        .is_ok_and(|bytes| bytes.len() > limit);
    }
    serde_json::to_vec(&actingcommand_contract::FactObservation {
        records: vec![record.clone()],
    })
    .is_ok_and(|bytes| bytes.len() > actingcommand_contract::MAX_FACT_OBSERVATION_BYTES)
}

#[cfg(test)]
static LIST_OBSERVATION_BYTES_FOR_TEST: std::sync::Mutex<BTreeMap<String, usize>> =
    std::sync::Mutex::new(BTreeMap::new());

/// Workflow #428 S168-LB1a, test builds only: from now on a list of `fact_key` is measured
/// against `limit` bytes instead of the observation's 512 KiB, so a run of the fake device's small
/// list meets the bound. Keyed by the fact key, so a test of another key is untouched.
#[cfg(test)]
pub(crate) fn set_list_observation_bytes_for_test(fact_key: &str, limit: usize) {
    LIST_OBSERVATION_BYTES_FOR_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(fact_key.to_owned(), limit);
}

#[cfg(test)]
fn list_observation_bytes_for_test(fact_key: &str) -> Option<usize> {
    LIST_OBSERVATION_BYTES_FOR_TEST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(fact_key)
        .copied()
}

/// Workflow #335 S5b: the instance fact of one reading. The scope is the run's instance, the
/// observation time the terminal frame's capture time; the TTL is the declared `valid_for_ms`
/// from the detector contract. `None` for a reading the fact record cannot hold (an integer
/// beyond `i64`, an expiry beyond `u64`). Workflow #390 READ-1: the key is the reading's own,
/// so a mark's capacity is written under its `capacity_fact_key`, with the mark's detector and
/// a snapshot of its own (`resource_reading_capacity_snapshot_id`): one observation per reading,
/// as for two marks read on one frame. SCH-M CF-2: a completion-time mark (`timestamp_ms`)
/// writes the frame's capture time plus its countdown, in Unix ms, as a `timestamp_ms` value.
/// Workflow #506 S2, fix round 1 (ruling 5): the value and the expiry are the kernel's one
/// conversion of a reading ([`ResourceReadingValue::fact_value`]), which a loop's round reads too.
fn resource_reading_fact_record(
    readings: &ContainedTaskResourceReadings,
    reading: &ResourceReadingValue,
    observed_at_unix_ms: u64,
    run_text: &str,
    frame_text: &str,
) -> Option<FactRecord> {
    let declaration = &reading.declaration;
    let (value, expires_at_unix_ms) = reading.fact_value(observed_at_unix_ms)?;
    Some(FactRecord {
        scope: FactScope::Instance {
            instance_id: readings.instance_alias.clone(),
        },
        key: reading.fact_key.clone(),
        content: FactContent::Inline { value },
        observed_at_unix_ms,
        expires_at_unix_ms: Some(expires_at_unix_ms),
        ttl_policy: Some(actingcommand_contract::FactTtlPolicy {
            minimum_ms: declaration.valid_for_ms,
            maximum_ms: declaration.valid_for_ms,
            source: actingcommand_contract::FactTtlSource::DetectorContract,
        }),
        confidence_milli: reading.confidence_milli,
        source_detector: format!(
            "{}{}/{}",
            actingcommand_contract::RESOURCE_READING_DETECTOR_PREFIX,
            readings.task_label,
            declaration.id
        ),
        source_snapshot_id: if reading.fact_key == declaration.fact_key {
            actingcommand_contract::resource_reading_snapshot_id(
                run_text,
                frame_text,
                &declaration.id,
            )
        } else {
            actingcommand_contract::resource_reading_capacity_snapshot_id(
                run_text,
                frame_text,
                &declaration.id,
            )
        },
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: readings.resource_bundle_hash.clone(),
        invalidate_on: Vec::new(),
    })
}

/// Workflow #384 D2-S3 (D2 model §3.6): the instance fact of one adjustment write: the adjusted
/// value, observed when its operation was confirmed, until the adjusted record's expiry, with
/// the lower confidence of the two; its snapshot names the run, the confirmation frame and the
/// `fact.published` event of the adjusted record. `None` for a value or a lifetime the fact
/// record cannot hold.
fn resource_adjustment_fact_record(
    readings: &ContainedTaskResourceReadings,
    adjustment: &PlannedAdjustment,
    run_text: &str,
    frame_text: &str,
    base_event_text: &str,
) -> Option<FactRecord> {
    let ttl_policy = match adjustment.expires_at_unix_ms {
        None => None,
        Some(expires) => {
            let ttl_ms = expires.checked_sub(adjustment.observed_at_unix_ms)?;
            Some(actingcommand_contract::FactTtlPolicy {
                minimum_ms: ttl_ms,
                maximum_ms: ttl_ms,
                source: actingcommand_contract::FactTtlSource::DetectorContract,
            })
        }
    };
    Some(FactRecord {
        scope: FactScope::Instance {
            instance_id: readings.instance_alias.clone(),
        },
        key: adjustment.fact_key.clone(),
        content: FactContent::Inline {
            value: ContractFactValue::Integer(adjustment.value?),
        },
        observed_at_unix_ms: adjustment.observed_at_unix_ms,
        expires_at_unix_ms: adjustment.expires_at_unix_ms,
        ttl_policy,
        confidence_milli: adjustment.confidence_milli,
        source_detector: format!(
            "{}{}/{}",
            actingcommand_contract::RESOURCE_ADJUSTMENT_DETECTOR_PREFIX,
            readings.task_label,
            adjustment.adjustment_id
        ),
        source_snapshot_id: actingcommand_contract::resource_adjustment_snapshot_id(
            run_text,
            frame_text,
            &adjustment.adjustment_id,
            base_event_text,
        ),
        schema_version: "fact.v1".to_owned(),
        resource_bundle_hash: readings.resource_bundle_hash.clone(),
        invalidate_on: Vec::new(),
    })
}

/// Workflow #428 S168-4: one step of a successful terminal's publication: the planned record at
/// a position of the plan (a reading, or a Workflow #384 D2-S3 adjustment write), or a list read
/// whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicationStep {
    Planned(usize),
    List(usize),
}

/// Workflow #335 S5b: refuses a successful terminal whose record `id` (a reading, or a
/// Workflow #384 D2-S3 adjustment) the fact store refused with `refusal`:
/// `contained_task_resource_reading_rejected`, detail `<id>:<fact store code>`.
fn refuse_resource_reading(
    draft: &mut ContainedTaskTerminalDraft,
    id: &str,
    refusal: &str,
) -> RequestFailure {
    refuse_resource_readings(
        draft,
        HostCode::ContainedTaskResourceReadingRejected,
        format!("{id}:{refusal}"),
        None,
    )
}

/// Workflow #498 FACT-CAP: [`refuse_resource_reading`] for a record the fact store itself refused
/// with `refusal` (a full scope's `fact_store_capacity_exceeded` among them): the store's refusal
/// is the failure's `caused_by` link, so the run's terminal record and its answer say why, not
/// only the native detail.
fn refuse_stored_resource_reading(
    draft: &mut ContainedTaskTerminalDraft,
    id: &str,
    refusal: &RuntimeHostError,
) -> RequestFailure {
    refuse_resource_readings(
        draft,
        HostCode::ContainedTaskResourceReadingRejected,
        format!("{id}:{}", refusal.code()),
        Some(refusal.record_outcome()),
    )
}

/// Workflow #384 D2-S2: a frame's device capture time in Unix ms; a clock before the epoch or
/// beyond `u64` poisons the Runtime.
fn reading_unix_ms(at: SystemTime) -> Result<u64, RequestFailure> {
    at.duration_since(UNIX_EPOCH)
        .map_err(|_| SharedCode::SystemClockInvalid.code())
        .and_then(|elapsed| {
            u64::try_from(elapsed.as_millis()).map_err(|_| HostCode::SystemClockOverflow.code())
        })
        .map_err(|code| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                code,
                HostLocation::PublishResourceReadings,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })
}

/// Workflow #335 S5b, #336 PKG-S2 (option 丙, M-PKG D8): `resource_bundle_hash` of a reading:
/// the lowercase hex SHA-256 of `package:<package_id>`. A package changed in place keeps the
/// value; two packages never share one; no package content is hashed.
pub(crate) fn resource_reading_bundle_hash(package_id: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(format!("package:{package_id}").as_bytes())
    )
}

/// The canonical text of a typed identifier (`run_<hex>`, `frame_<hex>`). RUN-SCOPE (0.12.149): an
/// identifier of the run that has no such text is a breach of the run's own account
/// ([`run_breach`]), `runtime_identifier_issue_failed`; nothing is issued here.
fn resource_reading_identifier_text(
    identifier: &impl serde::Serialize,
) -> Result<String, RequestFailure> {
    serde_json::to_value(identifier)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| {
            run_breach(
                SharedCode::RuntimeIdentifierIssueFailed,
                ContractLocation::RunContainedTask,
            )
        })
}

/// Workflow #335 S5b: the `<id>:<reason>` of a declaration the kernel refused is the receipt's
/// native detail. A reading the kernel could not take no longer fails a run (Workflow #384
/// D2-S2).
fn resource_reading_failure_detail(code: &str, detail: Option<&str>) -> Option<String> {
    if spelled(
        code,
        &[ExecutionKernelCode::ContainedTaskResourceReadingInvalid.code()],
    ) {
        detail.map(str::to_owned)
    } else {
        None
    }
}

/// Workflow #335 S5b: rewrites a successful terminal whose readings were refused to the
/// failure `code` (as a refused settlement projection is) and returns the failure answered
/// after that terminal, with `detail` as native detail and (Workflow #498) `cause`, the refusal
/// behind it, as its `caused_by` link.
fn refuse_resource_readings(
    draft: &mut ContainedTaskTerminalDraft,
    code: impl Into<Code>,
    detail: String,
    cause: Option<Outcome>,
) -> RequestFailure {
    let error = RuntimeHostError::request(
        code,
        HostLocation::AppendContainedTaskTerminal,
        RuntimeErrorCode::BackendOperationFailed,
    );
    let error = match cause {
        Some(cause) => error.with_caused_by(cause),
        None => error,
    };
    draft.outcome = TaskOutcome::Failure;
    draft.final_page = None;
    draft.failure = Some(error.outcome());
    draft.failure_severe = false;
    draft.scheduling_outcome = None;
    draft.selected_scheduling_outcome = None;
    RequestFailure::request(
        error.with_native_detail(detail),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// RUN-SCOPE (0.12.149): the hand-over of a run's readings, adjustments and lists, or their
/// publication, out of order ([`run_breach`]).
fn resource_reading_breach(code: impl Into<Code>) -> RequestFailure {
    run_breach(code, ContractLocation::RunContainedTask)
}

/// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09; `contracts/runtime-outcomes.md`, "A
/// breach of one run's own account"): a check of what one run's kernel sent the host (the order,
/// pairing, identity, count or size of its records), or of the host's own state of that run,
/// failed with `code` at `operation`. The check guards that run's own account, not the ledger, a
/// lease or another instance, so only that run ends, with `code`, not severe: its failure terminal
/// is written and its lease ended as for any failure of a run in its course; nothing latches and
/// nothing is poisoned. The run keeps the first breach and answers it again to every later request
/// of its kernel (`RuntimeContainedTask::breach_gate`), and its end fails with it whatever its
/// kernel returned (`RuntimeContainedTask::settle_breach`). The Runtime, its other instances and
/// later runs go on.
pub(super) fn run_breach(code: impl Into<Code>, operation: impl Into<Location>) -> RequestFailure {
    run_breach_failure(RuntimeHostError::request(
        code,
        operation,
        RuntimeErrorCode::BackendOperationFailed,
    ))
}

/// REC-CONTENT: the breach of the run whose record the ledger's content check refused for what it
/// holds ([`run_breach`]: the check's own `code` at the record's `operation`). Since 0.12.200 it
/// keeps the values the check gave beside its code (`refused`, the check's failure): the target a
/// recognition record was refused for, its region and the frame's size.
fn refused_record_breach(
    refused: &RuntimeHostError,
    code: Code,
    operation: impl Into<Location>,
) -> RequestFailure {
    let operation: Location = operation.into();
    if !refused.has_outcome_values() {
        return run_breach(code, operation);
    }
    run_breach_failure(
        RuntimeHostError::request(code, operation, RuntimeErrorCode::BackendOperationFailed)
            .with_outcome_values(|_| refused.outcome().operation(operation)),
    )
}

/// RUN-SCOPE: `error`, a request error, as the failure of a breach of its run ([`run_breach`]).
fn run_breach_failure(error: RuntimeHostError) -> RequestFailure {
    let error = error.into_run_breach();
    RequestFailure {
        state: RuntimeReceiptState::Failed,
        terminal: None,
        poison_runtime: false,
        task_failure: Some(TaskFailureEvidence {
            outcome: error.outcome(),
            severe: false,
        }),
        error: Box::new(error),
    }
}

/// RUN-SCOPE: whether `failure` is a breach of its run's own account ([`run_breach`]) that
/// poisons nothing.
fn is_run_breach(failure: &RequestFailure) -> bool {
    !failure.poison_runtime && failure.error.is_run_breach()
}

/// The terminal checks under the fact write gate: an already committed terminal of the run
/// (its rejection is appended) or the open chain's summaries and settlement projection.
enum ContainedTaskTerminalCheck {
    AlreadyCommitted(Box<PersistedEvent>),
    Open {
        summary_committed: bool,
        requested_summary: Option<actingcommand_contract::CaptureSummaryRecord>,
        projection: Result<Option<SchedulingDisposition>, RequestFailure>,
    },
}

pub(super) struct ContainedRunControl {
    pub(super) request_id: RequestId,
    pub(super) instance_id: InstanceId,
    client_cancellable: bool,
    deadline_monotonic_ms: AtomicU64,
    cancellation_reason: AtomicU8,
    /// The committed `task.failed` terminal of this run (slice #316-B4 trigger input).
    failed_terminal: Mutex<Option<FailedTaskTerminal>>,
    /// Workflow #336 L2d: the prepared package's identity, set once the run executes; the
    /// stuck-recovery ladder takes the registry's return-home package of its game and server.
    package: std::sync::OnceLock<PackageIdentity>,
    /// Workflow #369 H-1 (review M-1): set only by the policy-run path; its failed lease end
    /// hands the key to a ladder.
    ladder_source: std::sync::OnceLock<super::recovery_ladder::LadderSource>,
    /// Workflow #385 MEM-1: the run's main package load, set once by its preparation.
    package_load: std::sync::OnceLock<PackageLoad>,
    /// Workflow #390 EXEC-3: set once when the host starts the run itself (a startup package,
    /// a recovery ladder rung), whose page-graph application entry runs first (R24).
    host_package: std::sync::OnceLock<()>,
    /// Workflow #526 A2 (`contracts/runtime-config.md`, "The `idle` section"): set once, before it
    /// executes, on the idle check's rest (`HostPackageRun::IdleReturnHome`): on a handset its
    /// start gate and its checks before an input wake nothing, dismiss no keyguard and hold
    /// nothing (`HostShared::device_state_gate`, `HostShared::device_state_keepalive`). Workflow
    /// #526 standby and rest here: so on a rest on the standby package and on the startup package of
    /// the member an idle device is moved to.
    idle_rest: std::sync::OnceLock<()>,
    /// Workflow #526 standby: set once beside [`Self::idle_rest`], before it executes, on a rest that
    /// runs the instance's standby package (`HostPackageRun::IdleStandby`), which is no way home
    /// ([`RuntimeContainedTask::on_the_way_home`]).
    idle_standby: std::sync::OnceLock<()>,
    /// #385 P-k (PERF v1.4.2 §5.3, Tk-10): set once when the run's execution ended with a factor
    /// segment above 1000: the wall time its budget clock did not count, the sum over its
    /// segments of wall × (f − 1000) / f. A policy run is settled on its wall time less this.
    paced_reduction: std::sync::OnceLock<Duration>,
    /// #411 B37 (A35-S1): set once when the run's committed terminal selected a `busy` mapping.
    busy_end: std::sync::OnceLock<BusyEnd>,
    /// #411 A64 (ruling C-43): set once when the run reached its deadline and entered its end
    /// phase; ISO-5a (#419): or ended otherwise while it held its lease.
    end_phase: std::sync::OnceLock<RunEndPhase>,
    /// #411 A64 (ruling C-43): whether a close of the instance's resources at a lease end in the
    /// run's end phase met the lapsed lease and closed nothing (`LAPSED_CLOSE_*`).
    lapsed_close: AtomicU8,
    /// Workflow #429 R-6 (register §1.302): where a `StopInstanceRun` of this run stands
    /// (`STOP_*`).
    runtime_stop: AtomicU8,
    /// Workflow #429 R-6: how the stop's reset went, set once: by the Runtime's own reset, or
    /// `not_needed` when the run ended without it.
    stop_reset: std::sync::OnceLock<StopReset>,
    /// Workflow #437 MAPP-2a: set once, before the run executes, when the run executes on a key
    /// another run holds and hands back (a member's startup package in the switch before its
    /// run): the run's end neither renews nor ends that key.
    borrowed_key: std::sync::OnceLock<()>,
    /// Workflow #463 U1, fix round 2 (rule 6): set once, before a scheduled run executes, when
    /// its admission carries a runtime budget: the Runtime-clock instant (ms) at which the run's
    /// own time reaches the largest runtime that budget still admits; fix round 3 (item 4): or
    /// that the budget's end could not be read.
    runtime_budget_end: std::sync::OnceLock<RuntimeBudgetEnd>,
    /// Workflow #463 U1b: set once, before a scheduled run executes, when its pair is past the
    /// break-in of the package content it runs: a linear step's closing decision that finds a
    /// screen the package never recorded ends that run with `page_confirmation_failed`.
    past_break_in: std::sync::OnceLock<()>,
    /// Workflow #463 U1b fix round 2 (review item 3): set once when the run's kernel run of its
    /// package began, its `PackageAdmitted` recorded (a layer's run records none of its own): a
    /// scheduled run counts in its pair's break-in only then.
    package_began: std::sync::OnceLock<()>,
    /// Workflow #490 ENTRY-A fix round 3 (ruling 6): set once the run recorded an
    /// `EntryRecoveryDecision` (it checked its entry), and once it recorded an
    /// `EntryTargetDisposition` `Started` (its main package started): what its failed lease end
    /// reads in memory instead of the ledger ([`RunEntry`]).
    entry_checked: std::sync::OnceLock<()>,
    entry_started: std::sync::OnceLock<()>,
    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): set once, before a run
    /// the policy dispatched executes: its package's loop takes its rounds from the dispatch.
    policy_dispatch: std::sync::OnceLock<()>,
    /// LEASE-GONE (the coordinator's ruling of 12-10, G1): the lease the run executes under, set
    /// once as it begins to execute; the lease sweep leaves that lease, lapsed, to the run while it
    /// runs (`HostShared::run_keeps_lease`).
    lease: std::sync::OnceLock<LeaseId>,
    /// Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): what the run's end
    /// books on its instance's book, noted as the run goes and taken once by its terminal
    /// (`HostShared::run_book_before_gate`); nothing fails to be noted.
    run_book: super::resource_book::RunBookCell,
    /// Workflow #501 E1 (`runner_change.rs`): the external runners the run's main package names in
    /// its external steps (no other package of a run holds one), each by its kind (External runners
    /// R2: the run uses the one of it attached to its own application), set once when that package is
    /// prepared, before the run reads any runner from the configuration; empty for a run whose
    /// package names none or is not prepared yet.
    external_runners: std::sync::OnceLock<BTreeSet<String>>,
}

/// Workflow #490 ENTRY-A fix round 3 (ruling 6; `contracts/policy-suspension.md`, "Where a block's
/// recovery starts and when"): what a run's own entry facts said, noted in memory on its control
/// as they were recorded (`RuntimeContainedTask::record_entry_fact`), which its failed lease end
/// reads with no ledger read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct RunEntry {
    /// It recorded an `EntryRecoveryDecision`: it checked its entry.
    pub(super) checked: bool,
    /// It recorded an `EntryTargetDisposition` `Started`: its main package started.
    pub(super) started: bool,
}

/// Workflow #463 U1, fix round 3 (item 4): what a scheduled run noted, before it executed, of the
/// end of its admitted runtime budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeBudgetEnd {
    /// The Runtime-clock instant (ms) at which the run's own time reaches the largest runtime its
    /// admission still admits.
    At(u64),
    /// The end could not be read: the run goes on as it would without the note, and a linear
    /// step's closing decision, which has no time left to compare with its bound, is not made in
    /// it.
    Unread,
}

/// Workflow #429 R-6 (register §1.302): how the Runtime's own reset after a `StopInstanceRun`
/// went, as the stop answers it: `done`, `failed` with the failure that fenced the run's instance
/// (the receipt's cause), or `not_needed` for a run that ended without the stop's reset.
#[derive(Debug, Clone)]
pub(super) struct StopReset {
    pub(super) reset: InstanceRunReset,
    pub(super) failure: Option<Outcome>,
}

impl StopReset {
    pub(super) const fn not_needed() -> Self {
        Self {
            reset: InstanceRunReset::NotNeeded,
            failure: None,
        }
    }
}

/// #411 A64 (ruling C-43): the end phase of a run that reached its deadline while it held its
/// lease: the lease its end runs under and the Runtime-clock instant its end grace ends.
/// LEASE-GONE fix round 1 (the coordinator's revision, V2): `lapsed_before` marks the end phase of
/// a run that ended otherwise than at its deadline with its lease already lapsed, though still
/// held by the scheduler. The phase keeps the lease from the sweep and lets the terminal through
/// as any end phase does, but a close that meets that lapsed lease is not #411 A64's
/// (`HostShared::close_lease_lapsed`): it is owed and fenced as #461 and #475 owe it, so the
/// run's hand-over of its key withholds the key until that close is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RunEndPhase {
    pub(super) lease_id: LeaseId,
    pub(super) until_monotonic_ms: u64,
    pub(super) lapsed_before: bool,
}

/// LEASE-GONE (the coordinator's ruling of 12-10, G2, G3): the lease a run's end runs under, as
/// its end found it (`HostShared::enter_run_end_phase`).
enum RunEndLease {
    /// The token the end runs under: the one the end grace renewed, or the run's own (a lease
    /// that outlasts the grace, one whose renewal was refused, a borrowed key), or the run's own
    /// left to the terminal's own check (a position the scheduler refused otherwise).
    Kept(LeaseToken),
    /// The scheduler holds the run's lease no more (`lease_missing`, `lease_mismatch`, naming the
    /// lease), a shutdown asked or not: the run ends without it
    /// (`HostShared::end_run_without_lease`).
    Gone(Box<RuntimeHostError>),
}

/// #385 P-k (PERF v1.4.2 §5.3, §5.6 item 2): the factor segments of one contained run. Each
/// `step_pacing()` answer starts a segment that lasts until the next answer or the end of the
/// run's execution; a segment's factor is the one the answer handed. Only segments above 1000
/// are timed, on the Runtime clock, so a run whose every factor is 1000 reads no clock for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RunPacing {
    /// The factor of the latest answer; 1000 before the first.
    factor_milli: u32,
    /// The Runtime-clock instant the open segment started at, while its factor is above 1000.
    open: Option<Instant>,
    /// The sum over the closed segments above 1000 of wall × (f − 1000) / f; `None` while the
    /// run had no segment above 1000.
    reduction: Option<Duration>,
}

impl RunPacing {
    const UNPACED: Self = Self {
        factor_milli: actingcommand_contract::MIN_PACING_FACTOR_MILLI,
        open: None,
        reduction: None,
    };

    /// Whether an answer of `factor_milli` needs the Runtime clock's reading: it opens a segment
    /// above 1000 or closes one.
    fn reads_clock(self, factor_milli: u32) -> bool {
        self.open.is_some() || factor_milli > actingcommand_contract::MIN_PACING_FACTOR_MILLI
    }

    /// A `step_pacing()` answer of `factor_milli` at `now` (read when [`Self::reads_clock`]):
    /// the open segment closes and the answer's segment opens.
    fn hand(&mut self, factor_milli: u32, now: Option<Instant>) {
        if let Some(now) = now {
            self.close(now);
            if factor_milli > actingcommand_contract::MIN_PACING_FACTOR_MILLI {
                self.open = Some(now);
                self.reduction = Some(self.reduction.unwrap_or_default());
            }
        }
        self.factor_milli = factor_milli;
    }

    /// Closes the open segment at `now`: its wall time less its budget time, wall × 1000 / f
    /// as the kernel's budget clock counts it, is added to the reduction.
    fn close(&mut self, now: Instant) {
        if let Some(started) = self.open.take() {
            let wall = now.saturating_duration_since(started);
            let budget = Duration::from_nanos(
                u64::try_from(
                    wall.as_nanos() * u128::from(actingcommand_contract::MIN_PACING_FACTOR_MILLI)
                        / u128::from(self.factor_milli),
                )
                .unwrap_or(u64::MAX),
            );
            let reduction = self.reduction.get_or_insert(Duration::ZERO);
            *reduction = reduction.saturating_add(wall.saturating_sub(budget));
        }
    }
}

/// Workflow #336 L2d: a prepared package's `control.json` game, server and resolution, which a
/// return-home package of the registry (Workflow #373 NAV-3a) must share to stand in for it.
#[derive(Clone)]
pub(super) struct PackageIdentity {
    pub(super) game: String,
    pub(super) server: String,
    pub(super) resolution: (u32, u32),
}

impl PackageIdentity {
    pub(super) fn of(package: &PreparedContainedTask) -> Self {
        Self {
            game: package.game().to_owned(),
            server: package.server().to_owned(),
            resolution: package.resolution(),
        }
    }
}

/// Workflow #336 L2d: on a ladder rung run of the registry's return-home package (Workflow #373
/// NAV-3a), the failed package it must match and the `package_id` the registry named for it.
#[derive(Clone)]
pub(super) struct ConfiguredReturnHome {
    pub(super) failed: PackageIdentity,
    pub(super) package_id: String,
}

/// A committed `task.failed` terminal: the run it ended and the code of its outcome.
#[derive(Clone)]
pub(super) struct FailedTaskTerminal {
    pub(super) task_id: IssuedTaskId,
    pub(super) run_id: IssuedRunId,
    pub(super) failure_code: CodeStr,
}

/// #411 B37 (A35-S1, design §2.2): a committed successful terminal whose scheduling disposition
/// selected a mapping its package marks `busy`: the run ended on a page that shows an activity
/// still in progress. Memory only; the recovery ladder reads it after its rung run and never
/// counts the run as recovered.
#[derive(Clone, Debug)]
pub(super) struct BusyEnd {
    /// The selected mapping's outcome key.
    pub(super) outcome_key: String,
    /// The run's final page.
    pub(super) page_id: Option<String>,
}

/// #411 B37 (A35-S1): the busy end of a terminal whose disposition selected the mapping of
/// `disposition`'s outcome key (keys are unique in a declaration), when that mapping is `busy`.
fn busy_end_of(
    contract: Option<&(String, SchedulingOutcomeDeclaration)>,
    disposition: &SchedulingDisposition,
    final_page: Option<&str>,
) -> Option<BusyEnd> {
    let (_, declaration) = contract?;
    declaration
        .mappings()
        .iter()
        .find(|mapping| mapping.outcome_key() == disposition.outcome_key())
        .filter(|mapping| mapping.busy())
        .map(|mapping| BusyEnd {
            outcome_key: mapping.outcome_key().to_owned(),
            page_id: final_page.map(str::to_owned),
        })
}

/// #411 B37 (A35-S4, design §2.2 "Entry extension"): the `contained_task_entry_busy` outcome of
/// an entry layer of `package` (a home entry's return-home layer, a navigation recovery chain
/// step) whose run completed on `final_page`, when that page is a terminal page of exactly one of
/// the package's `no_designated_effect` mappings (a layer declares no designated operation, so
/// its run reaches no other condition) and that mapping is `busy`; `None` otherwise.
pub(super) fn entry_busy_outcome(
    package: &PreparedContainedTask,
    final_page: &str,
) -> Option<Outcome> {
    let declaration = package.scheduling_outcome()?;
    let mut mapped = declaration.mappings().iter().filter(|mapping| {
        mapping.effect() == actingcommand_contract::SchedulingEffectCondition::NoDesignatedEffect
            && mapping
                .terminal_pages()
                .iter()
                .any(|page| page_anchor_matches(package.game(), final_page, page))
    });
    let mapping = mapped.next().filter(|mapping| mapping.busy())?;
    if mapped.next().is_some() {
        return None;
    }
    Some(
        Outcome::new(HostCode::ContainedTaskEntryBusy)
            .package_id(package.package_label())
            .page_id(final_page)
            .outcome_key(mapping.outcome_key()),
    )
}

impl ContainedRunControl {
    const NONE: u8 = 0;
    const CLIENT_REQUESTED: u8 = 1;
    const DEADLINE_EXCEEDED: u8 = 2;
    const PAUSE_REQUESTED: u8 = 3;
    /// #411 A64: no close in the run's end phase met its lapsed lease.
    const LAPSED_CLOSE_NONE: u8 = 0;
    /// #411 A64: a close met the lapsed lease and closed nothing; the session is still to close.
    const LAPSED_CLOSE_OWED: u8 = 1;
    /// #411 A64: the owed close was settled (`HostShared::close_lapsed_run_session_guarded`).
    const LAPSED_CLOSE_SETTLED: u8 = 2;
    /// Workflow #429 R-6: no `StopInstanceRun` asked the run to stop, and its reset point is ahead.
    const STOP_NONE: u8 = 0;
    /// Workflow #429 R-6: a `StopInstanceRun` asked the run to stop; the Runtime owes its reset.
    const STOP_REQUESTED: u8 = 1;
    /// Workflow #429 R-6: the run passed its reset point with no stop asked; a later stop finds
    /// it ending on its own.
    const STOP_PASSED: u8 = 2;

    const fn new(request_id: RequestId, instance_id: InstanceId, client_cancellable: bool) -> Self {
        Self {
            request_id,
            instance_id,
            client_cancellable,
            deadline_monotonic_ms: AtomicU64::new(0),
            cancellation_reason: AtomicU8::new(Self::NONE),
            failed_terminal: Mutex::new(None),
            package: std::sync::OnceLock::new(),
            ladder_source: std::sync::OnceLock::new(),
            package_load: std::sync::OnceLock::new(),
            host_package: std::sync::OnceLock::new(),
            idle_rest: std::sync::OnceLock::new(),
            idle_standby: std::sync::OnceLock::new(),
            paced_reduction: std::sync::OnceLock::new(),
            busy_end: std::sync::OnceLock::new(),
            end_phase: std::sync::OnceLock::new(),
            lapsed_close: AtomicU8::new(Self::LAPSED_CLOSE_NONE),
            runtime_stop: AtomicU8::new(Self::STOP_NONE),
            stop_reset: std::sync::OnceLock::new(),
            borrowed_key: std::sync::OnceLock::new(),
            runtime_budget_end: std::sync::OnceLock::new(),
            past_break_in: std::sync::OnceLock::new(),
            package_began: std::sync::OnceLock::new(),
            entry_checked: std::sync::OnceLock::new(),
            entry_started: std::sync::OnceLock::new(),
            policy_dispatch: std::sync::OnceLock::new(),
            lease: std::sync::OnceLock::new(),
            run_book: super::resource_book::RunBookCell::new(),
            external_runners: std::sync::OnceLock::new(),
        }
    }

    /// Workflow #501 E1: notes the external runners the run's main package names, once; a second
    /// note keeps the first. Only `HostShared::note_run_runners` calls it, under the gate that
    /// orders it with a change of the runners.
    pub(super) fn note_external_runners(&self, runners: BTreeSet<String>) {
        let _ = self.external_runners.set(runners);
    }

    /// Workflow #501 E1: whether the run's main package names the external runner `runner`, a kind
    /// (External runners R2), as [`Self::note_external_runners`] noted it.
    pub(super) fn names_external_runner(&self, runner: &str) -> bool {
        self.external_runners
            .get()
            .is_some_and(|runners| runners.contains(runner))
    }

    /// Workflow #522 BOOK-B2: what the run notes for its end's book as it goes.
    pub(super) fn run_book(&self) -> &super::resource_book::RunBookCell {
        &self.run_book
    }

    /// Workflow #522 BOOK-B2: what the run noted for its end's book, taken once by its terminal;
    /// `None` when it noted no package. A run that checked its entry and whose main package never
    /// started failed at its entry (RR3d's reading, [`RunEntry`]); a run submitted from outside
    /// that the policy did not dispatch is of no catalog task (ruling 3). The coordinator's rulings
    /// of 12-20, the second fix round's ruling 12: a run the host starts itself (a startup package,
    /// a return home, a ladder's rung) is `None`, as a layer of a scheduled run is: it books
    /// nothing and stops nothing.
    pub(super) fn take_run_book(&self) -> Option<super::resource_book::RunBookNotes> {
        if self.is_host_package() {
            return None;
        }
        self.run_book
            .take(self.failed_at_entry(), !self.policy_dispatch())
    }

    /// Workflow #522 BOOK-B4b-4a (`contracts/resource-readings.md`, "Bookings", *Stopping*): the
    /// instance's alias and the run's identifier's text, for a run that ends without its terminal once
    /// its own package's run began and did not end at its entry: answered once. `None` for one that has its
    /// terminal, for a run the host starts itself, which stops nothing, and for one that noted no package.
    pub(super) fn end_book_without_terminal(&self) -> Option<(String, Option<String>)> {
        if self.is_host_package() || !self.package_began() || self.failed_at_entry() {
            return None;
        }
        self.run_book.end_without_terminal()
    }

    /// Whether the run checked its entry and its main package never started.
    fn failed_at_entry(&self) -> bool {
        let entry = self.run_entry();
        entry.checked && !entry.started
    }

    /// Workflow #429 R-6 (register §1.302) and R-6b2 (§1.314 R6B-1, §1.316): who started a run
    /// that `StopInstanceRun` refuses: only the Runtime itself (a startup package, a ladder rung,
    /// an idle action's rest), marked before the run enters the registry. `None` for every run it
    /// stops: a client's direct run and, since 0.12.55, a policy run (a fact refresh read
    /// included), which settles as a stop. A client's own `CancelContainedTask` still refuses
    /// every run that is not its direct run (`client_cancellable`).
    pub(super) fn stop_refused_origin(&self) -> Option<RunOrigin> {
        self.is_host_package().then_some(RunOrigin::Host)
    }

    /// Workflow #429 R-6: a `StopInstanceRun` asks the run to stop at its next checkpoint, as its
    /// client's cancel does (`ClientRequested`, a reason a run already ending keeps its own
    /// against), and the Runtime then owes the device's reset. `false` when the run had already
    /// passed its reset point: it ends on its own and needs no reset.
    pub(super) fn request_runtime_stop(&self) -> bool {
        match self.runtime_stop.compare_exchange(
            Self::STOP_NONE,
            Self::STOP_REQUESTED,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => {
                self.request_cancel();
                true
            }
            Err(current) => current == Self::STOP_REQUESTED,
        }
    }

    /// Workflow #429 R-6: at the reset point of a run a `ClientRequested` cancel ended, before its
    /// lease ends: whether a `StopInstanceRun` asked for the stop, so that the Runtime resets the
    /// device with the run's lease (a direct run's, and since R-6b2 a policy run's, on which only
    /// that stop asks it). A direct run no stop asked for passes the point: the client that
    /// cancelled it resets the device, as before R-6, and a later stop finds the run ending on
    /// its own.
    fn take_runtime_stop(&self) -> bool {
        match self.runtime_stop.compare_exchange(
            Self::STOP_NONE,
            Self::STOP_PASSED,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => false,
            Err(current) => current == Self::STOP_REQUESTED,
        }
    }

    /// Workflow #429 R-6: notes how the Runtime's reset after the stop went, once.
    pub(super) fn note_stop_reset(&self, reset: StopReset) {
        let _ = self.stop_reset.set(reset);
    }

    /// Workflow #429 R-6: a stopped run that ends without the Runtime's reset (it ended on its own,
    /// or its deadline or a pause ended it, before its check saw the stop) needed none.
    fn settle_unreset_stop(&self) {
        if self.runtime_stop.load(Ordering::Acquire) == Self::STOP_REQUESTED {
            let _ = self.stop_reset.set(StopReset::not_needed());
        }
    }

    /// Workflow #429 R-6: whether the Runtime reset the device after this run's stop (the reset
    /// done or failed): the run's client owes no `SafeReset` then.
    fn reset_by_runtime(&self) -> bool {
        self.stop_reset
            .get()
            .is_some_and(|stopped| stopped.reset != InstanceRunReset::NotNeeded)
    }

    /// Workflow #429 R-6: how the stop's reset went, once the run ended (`None` before, and for a
    /// run no stop asked for).
    pub(super) fn stop_reset(&self) -> Option<StopReset> {
        self.stop_reset.get().cloned()
    }

    /// Workflow #429 R-6 tests: the control of a run of `instance_id` that no client's own cancel
    /// may end: a host run (`host`), which `StopInstanceRun` refuses too, or a policy run, which
    /// it stops (R-6b2).
    #[cfg(test)]
    pub(super) fn not_client_cancellable_for_test(
        request_id: RequestId,
        instance_id: InstanceId,
        host: bool,
    ) -> Self {
        let control = Self::new(request_id, instance_id, false);
        if host {
            control.note_host_package();
        }
        control
    }

    /// Workflow #429 R-6 tests: whether anything asked the run to stop.
    #[cfg(test)]
    pub(super) fn stop_asked_for_test(&self) -> bool {
        self.cancellation_reason.load(Ordering::Acquire) != Self::NONE
    }

    /// #411 A64 (ruling C-43): notes the run's end phase, once; a second note keeps the first.
    fn enter_end_phase(&self, phase: RunEndPhase) {
        let _ = self.end_phase.set(phase);
    }

    /// #411 A64 (ruling C-43): the run's end phase, once it reached its deadline.
    pub(super) fn end_phase(&self) -> Option<RunEndPhase> {
        self.end_phase.get().copied()
    }

    /// #411 A64 (ruling C-43): notes that a close at a lease end in the run's end phase met the
    /// lapsed lease and closed nothing. `true` only for the first such close of the run, whose
    /// refusal alone is recorded.
    pub(super) fn note_lapsed_close(&self) -> bool {
        self.lapsed_close
            .compare_exchange(
                Self::LAPSED_CLOSE_NONE,
                Self::LAPSED_CLOSE_OWED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// #411 A64 (ruling C-43): whether the session of a close that met the lapsed lease is still
    /// to close.
    pub(super) fn lapsed_close_owed(&self) -> bool {
        self.lapsed_close.load(Ordering::Acquire) == Self::LAPSED_CLOSE_OWED
    }

    /// #411 A64 (ruling C-43): takes the owed close once; `false` when none is owed.
    pub(super) fn take_lapsed_close(&self) -> bool {
        self.lapsed_close
            .compare_exchange(
                Self::LAPSED_CLOSE_OWED,
                Self::LAPSED_CLOSE_SETTLED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    /// #411 B37 (A35-S1): notes the run's busy end, once; a second note keeps the first.
    fn note_busy_end(&self, end: BusyEnd) {
        let _ = self.busy_end.set(end);
    }

    /// #411 B37 (A35-S1): the run's busy end, when its committed terminal selected a `busy`
    /// mapping; `None` for every other run.
    pub(super) fn busy_end(&self) -> Option<BusyEnd> {
        self.busy_end.get().cloned()
    }

    /// Workflow #390 EXEC-3: marks the run as one the host starts itself, before it executes.
    fn note_host_package(&self) {
        let _ = self.host_package.set(());
    }

    /// Workflow #390 EXEC-3: whether the host started the run itself. MAINT-HOLD: `pub(super)` for
    /// the maintenance fact's set-back (`maintenance_hold.rs`).
    pub(super) fn is_host_package(&self) -> bool {
        self.host_package.get().is_some()
    }

    /// Workflow #526 A2: marks the run as the idle check's rest, before it executes.
    fn note_idle_rest(&self) {
        let _ = self.idle_rest.set(());
    }

    /// Workflow #526 A2: whether the run is the idle check's rest.
    fn is_idle_rest(&self) -> bool {
        self.idle_rest.get().is_some()
    }

    /// Workflow #526 standby: marks the idle check's rest as one on the standby package, before it
    /// executes.
    fn note_idle_standby(&self) {
        let _ = self.idle_standby.set(());
    }

    /// Workflow #526 standby: whether the run is a rest on the instance's standby package.
    fn is_idle_standby(&self) -> bool {
        self.idle_standby.get().is_some()
    }

    /// Workflow #463 U1, fix round 2 (rule 6): the Runtime-clock instant (ms) at which a
    /// scheduled run's own time reaches its admitted runtime budget, noted before it executes;
    /// fix round 3 (item 4): or that it could not be read.
    fn note_runtime_budget_end(&self, end: RuntimeBudgetEnd) {
        let _ = self.runtime_budget_end.set(end);
    }

    /// Workflow #463 U1, fix round 2: what [`Self::note_runtime_budget_end`] noted.
    fn runtime_budget_end(&self) -> Option<RuntimeBudgetEnd> {
        self.runtime_budget_end.get().copied()
    }

    /// Workflow #463 U1b: notes, before a scheduled run executes, that its pair is past the
    /// break-in of the package content it runs.
    fn note_past_break_in(&self) {
        let _ = self.past_break_in.set(());
    }

    /// Workflow #506 S1: notes, before a run the policy dispatched executes, that it is one.
    fn note_policy_dispatch(&self) {
        let _ = self.policy_dispatch.set(());
    }

    /// Workflow #506 S1: what [`Self::note_policy_dispatch`] noted.
    fn policy_dispatch(&self) -> bool {
        self.policy_dispatch.get().is_some()
    }

    /// LEASE-GONE (G1): notes the lease the run executes under, once; a second note keeps the
    /// first (a renewal keeps the lease's identifier).
    fn note_lease(&self, lease_id: LeaseId) {
        let _ = self.lease.set(lease_id);
    }

    /// LEASE-GONE (G1): what [`Self::note_lease`] noted; `None` before the run executes.
    fn lease(&self) -> Option<LeaseId> {
        self.lease.get().copied()
    }

    /// Workflow #522 BOOK-B4b-4b: the lease the run executes under while its instance's resource book does
    /// not say yet what the run's end does to it (`RunBookCell::is_on_the_book`); `None` before the run
    /// executes, when it has pressed nothing, and once the book says it.
    pub(super) fn lease_off_the_book(&self) -> Option<LeaseId> {
        self.lease().filter(|_| !self.run_book.is_on_the_book())
    }

    /// Workflow #463 U1b fix round 2 (review item 3): notes that the run's kernel run of its
    /// package began, once its `PackageAdmitted` is recorded.
    fn note_package_began(&self) {
        let _ = self.package_began.set(());
    }

    /// Workflow #463 U1b fix round 2: what [`Self::note_package_began`] noted.
    fn package_began(&self) -> bool {
        self.package_began.get().is_some()
    }

    /// Workflow #490 ENTRY-A fix round 3 (ruling 6): notes, once recorded, that the run checked its
    /// entry (`checked`) or that its main package started (`started`).
    fn note_entry_fact(&self, checked: bool, started: bool) {
        if checked {
            let _ = self.entry_checked.set(());
        }
        if started {
            let _ = self.entry_started.set(());
        }
    }

    /// Workflow #490 ENTRY-A fix round 3 (ruling 6): what [`Self::note_entry_fact`] noted.
    fn run_entry(&self) -> RunEntry {
        RunEntry {
            checked: self.entry_checked.get().is_some(),
            started: self.entry_started.get().is_some(),
        }
    }

    /// Workflow #463 U1b: the code an unrecorded verdict of a linear step's closing decision ends
    /// the run with: `page_confirmation_failed` for a scheduled run noted past its break-in, the
    /// dedicated code for every other run (a run in its break-in, a direct run, a Lab run).
    fn unrecorded_screen_end(&self) -> actingcommand_execution_kernel::UnrecordedScreenEnd {
        if self.past_break_in.get().is_some() {
            actingcommand_execution_kernel::UnrecordedScreenEnd::PageConfirmation
        } else {
            actingcommand_execution_kernel::UnrecordedScreenEnd::Dedicated
        }
    }

    /// Workflow #437 MAPP-2a: marks the run as one on a borrowed key, before it executes.
    fn note_borrowed_key(&self) {
        let _ = self.borrowed_key.set(());
    }

    /// Workflow #437 MAPP-2a: whether the run executes on a borrowed key, which its end neither
    /// renews nor ends.
    fn borrows_key(&self) -> bool {
        self.borrowed_key.get().is_some()
    }

    /// Workflow #385 MEM-1: the run's main package load, noted once after its preparation; a
    /// second note keeps the first.
    pub(super) fn note_package_load(&self, load: PackageLoad) {
        let _ = self.package_load.set(load);
    }

    /// Workflow #385 MEM-1: the run's main package load, when its preparation measured it.
    pub(super) fn package_load(&self) -> Option<&PackageLoad> {
        self.package_load.get()
    }

    /// #385 P-k (Tk-10): the wall time the run's budget clock did not count, noted once when
    /// its execution ended with a segment above 1000; a second note keeps the first.
    fn note_paced_reduction(&self, reduction: Duration) {
        let _ = self.paced_reduction.set(reduction);
    }

    /// #385 P-k (Tk-10): the wall time the run's budget clock did not count; `None` when every
    /// factor the run was handed was 1000.
    pub(super) fn paced_reduction(&self) -> Option<Duration> {
        self.paced_reduction.get().copied()
    }

    /// Workflow #369 H-1: marks this run as a policy run whose failed lease end may hand the
    /// key to a ladder; set once, before the run executes.
    pub(super) fn note_ladder_source(
        &self,
        source: super::recovery_ladder::LadderSource,
    ) -> RuntimeHostResult<()> {
        // RUN-SCOPE (0.12.149; H2): the host's state of this run alone, a breach of the run.
        self.ladder_source.set(source).map_err(|_| {
            RuntimeHostError::request(
                HostCode::ContainedTaskLadderSourceStateInvalid,
                HostLocation::NoteContainedTaskLadderSource,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .into_run_breach()
        })
    }

    /// Workflow #369 H-1: a policy run's ladder trigger, taken with its committed `task.failed`
    /// terminal; `None` for every other run and for a run that committed no failure.
    pub(super) fn ladder_trigger(
        &self,
    ) -> RuntimeHostResult<Option<super::recovery_ladder::LadderTrigger>> {
        let Some(source) = self.ladder_source.get() else {
            return Ok(None);
        };
        Ok(self.take_failed_terminal()?.map(|terminal| {
            super::recovery_ladder::LadderTrigger::new(
                terminal,
                source,
                self.package().cloned(),
                self.run_entry(),
            )
        }))
    }

    /// The run's committed `task.failed` terminal, taken once.
    pub(super) fn take_failed_terminal(&self) -> RuntimeHostResult<Option<FailedTaskTerminal>> {
        Ok(lock(&self.failed_terminal, HostLocation::TakeFailedTaskTerminal)?.take())
    }

    /// Workflow #336 L2d: notes the prepared package's identity, once per run.
    fn note_package(&self, package: &PreparedContainedTask) -> RuntimeHostResult<()> {
        self.package.set(PackageIdentity::of(package)).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::ContainedTaskPackageStateInvalid,
                HostLocation::NoteContainedTaskPackage,
                RuntimeErrorCode::RuntimeHalted,
            )
        })
    }

    /// Workflow #336 L2d: the prepared package's identity, once the run executed.
    pub(super) fn package(&self) -> Option<&PackageIdentity> {
        self.package.get()
    }

    /// RUN-SCOPE (0.12.149; H2): a deadline of none, or one set meanwhile by another, is the
    /// host's state of this run alone, a breach of the run.
    fn set_deadline(&self, deadline_monotonic_ms: u64) -> RuntimeHostResult<()> {
        let invalid = || {
            RuntimeHostError::request(
                HostCode::ContainedTaskDeadlineStateInvalid,
                HostLocation::ConfigureContainedTaskDeadline,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .into_run_breach()
        };
        if deadline_monotonic_ms == 0 {
            return Err(invalid());
        }
        let current = self.deadline_monotonic_ms.load(Ordering::Acquire);
        if current == 0 {
            self.deadline_monotonic_ms
                .compare_exchange(
                    0,
                    deadline_monotonic_ms,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .map(|_| ())
                .map_err(|_| invalid())
        } else {
            self.deadline_monotonic_ms
                .store(current.min(deadline_monotonic_ms), Ordering::Release);
            Ok(())
        }
    }

    /// Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): the run's
    /// deadline moved on by `by_ms`, the time the switch before it took, before the run executes,
    /// so the switch's time is not taken from the run's own. The caller bounds it by the key
    /// again ([`Self::set_deadline`] keeps the earlier). A run with no deadline yet keeps none.
    fn postpone_deadline(&self, by_ms: u64) {
        let current = self.deadline_monotonic_ms.load(Ordering::Acquire);
        if current != 0 {
            self.deadline_monotonic_ms
                .store(current.saturating_add(by_ms), Ordering::Release);
        }
    }

    fn request_cancel(&self) {
        let _ = self.cancellation_reason.compare_exchange(
            Self::NONE,
            Self::CLIENT_REQUESTED,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// ISO-2b (#419) tests: the control of a run of `instance_id` whose deadline is
    /// `deadline_monotonic_ms`; with `cancelled`, its client asked it to stop.
    #[cfg(test)]
    pub(super) fn for_test(
        request_id: RequestId,
        instance_id: InstanceId,
        deadline_monotonic_ms: u64,
        cancelled: bool,
    ) -> RuntimeHostResult<Self> {
        let control = Self::new(request_id, instance_id, true);
        control.set_deadline(deadline_monotonic_ms)?;
        if cancelled {
            control.request_cancel();
        }
        Ok(control)
    }

    /// Workflow #191 ps1 (b): a person's instance pause whose drain timeout expired asks the run
    /// to stop at its next checkpoint (HOLD-WAIT: a tool's hold never does). Returns whether this
    /// call set the reason; a run already ending for another reason keeps that reason.
    pub(super) fn request_pause_cancel(&self) -> bool {
        self.cancellation_reason
            .compare_exchange(
                Self::NONE,
                Self::PAUSE_REQUESTED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    pub(super) fn cancellation_reason(
        &self,
        now_monotonic_ms: u64,
    ) -> Option<ContainedTaskCancellationReason> {
        let deadline = self.deadline_monotonic_ms.load(Ordering::Acquire);
        if deadline != 0 && now_monotonic_ms >= deadline {
            let _ = self.cancellation_reason.compare_exchange(
                Self::NONE,
                Self::DEADLINE_EXCEEDED,
                Ordering::AcqRel,
                Ordering::Acquire,
            );
        }
        match self.cancellation_reason.load(Ordering::Acquire) {
            Self::CLIENT_REQUESTED => Some(ContainedTaskCancellationReason::ClientRequested),
            Self::DEADLINE_EXCEEDED => Some(ContainedTaskCancellationReason::DeadlineExceeded),
            Self::PAUSE_REQUESTED => Some(ContainedTaskCancellationReason::PausedByOperator),
            _ => None,
        }
    }

    pub(super) fn deadline(&self) -> u64 {
        self.deadline_monotonic_ms.load(Ordering::Acquire)
    }
}

fn pause_drain_fatal(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
        code,
        HostLocation::DrainPausedInstance,
        RuntimeErrorCode::RuntimeHalted,
    ))
}

/// The two deadlines of one instance pause, fixed when it starts: runs still in flight at `drain`
/// are asked to stop by a person's pause (HOLD-WAIT: never by a tool's hold), and the request
/// answers by `grace` (`drain` plus `SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS`): a tool's hold whose
/// drain or device hand-back (Workflow #191 ps2) has not finished by then fails.
#[derive(Clone, Copy)]
pub(super) struct SchedulingPauseDeadlines {
    pub(super) drain: Instant,
    pub(super) grace: Instant,
}

impl SchedulingPauseDeadlines {
    pub(super) fn after(drain_timeout_ms: u64) -> Result<Self, RequestFailure> {
        let overflow = || pause_drain_fatal(HostCode::SchedulingPauseDrainDeadlineOverflow);
        let drain = Instant::now()
            .checked_add(Duration::from_millis(drain_timeout_ms))
            .ok_or_else(overflow)?;
        let grace = drain
            .checked_add(Duration::from_millis(SCHEDULING_PAUSE_CHECKPOINT_GRACE_MS))
            .ok_or_else(overflow)?;
        Ok(Self { drain, grace })
    }
}

/// #480 PG-2c: how a pause's drain ended short of a fatal failure, with the runs it counted so far
/// (`finished` ended on their own, `cancelled` were asked to stop by it).
pub(super) enum PauseDrainEnd {
    /// No run of the instance is in flight any more.
    Drained(SchedulingDrainSummary),
    /// The Runtime was asked to stop.
    Interrupted(SchedulingDrainSummary),
    /// Runs of the instance were still in flight at the grace, how many the second member says: a
    /// run a person's pause asked to stop had not reached its next checkpoint, or (HOLD-WAIT) a run
    /// a tool's hold waited for, asking it nothing, had not ended.
    PastGrace(SchedulingDrainSummary, usize),
    /// A person's resume lifted the watched pause.
    Lifted(SchedulingDrainSummary),
}

/// Workflow #191 ps1: a shutdown during a tool's hold's drain fails it (`Failed`) and lifts it.
pub(super) fn pause_drain_interrupted() -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            HostCode::SchedulingPauseDrainInterrupted,
            HostLocation::DrainPausedInstance,
            RuntimeErrorCode::RuntimeUnavailable,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

/// Workflow #191 ps1: a tool's hold whose drain has not ended by the grace fails (`Failed`) and is
/// lifted. HOLD-WAIT (`contracts/scheduling-pause.md`, "Two modes"): the hold asks no run to stop,
/// so its one cause is runs of the instance still in flight at the end of its caller's time;
/// `count` is how many, and they go on as if no hold had been asked.
pub(super) fn pause_drain_incomplete(runs_in_flight: usize) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            HostCode::SchedulingPauseDrainIncomplete,
            HostLocation::DrainPausedInstance,
            RuntimeErrorCode::ContainedTaskBusy,
        )
        .with_outcome_values(|outcome| outcome.count(runs_in_flight)),
        RuntimeReceiptState::Failed,
        None,
    )
}

struct ActiveContainedRun<'a> {
    active: &'a Mutex<BTreeMap<RequestId, Arc<ContainedRunControl>>>,
    request_id: RequestId,
    control: Arc<ContainedRunControl>,
}

/// The original request's identity, as a resubmission of it would arrive: only its request,
/// correlation and causation reach the recovery links of what a restart writes for it (Workflow
/// #338 R3; #369 E3). `None` when the identity does not form a request.
pub(super) fn recovery_request_identity(
    request_id: RequestId,
    correlation_id: CorrelationId,
    causation_id: Option<&actingcommand_contract::CausationId>,
    submitted_at_unix_ms: u64,
) -> Option<RuntimeRequest> {
    let mut identity = serde_json::Map::new();
    identity.insert(
        "schema_version".to_owned(),
        serde_json::Value::from(actingcommand_contract::RUNTIME_REQUEST_SCHEMA_VERSION),
    );
    identity.insert(
        "request_id".to_owned(),
        serde_json::to_value(request_id).ok()?,
    );
    identity.insert(
        "correlation_id".to_owned(),
        serde_json::to_value(correlation_id).ok()?,
    );
    if let Some(causation_id) = causation_id {
        identity.insert(
            "causation_id".to_owned(),
            serde_json::to_value(causation_id).ok()?,
        );
    }
    identity.insert(
        "actor".to_owned(),
        serde_json::to_value(EventActor::Cli).ok()?,
    );
    identity.insert(
        "source".to_owned(),
        serde_json::to_value(EventSource::Cli).ok()?,
    );
    identity.insert(
        "submitted_at_unix_ms".to_owned(),
        serde_json::Value::from(submitted_at_unix_ms),
    );
    identity.insert(
        "operation".to_owned(),
        serde_json::to_value(RuntimeOperation::Health).ok()?,
    );
    serde_json::from_value::<RuntimeRequest>(serde_json::Value::Object(identity)).ok()
}

/// Workflow #369 S3a: the lease a host package run executes under, which its caller holds.
pub(super) struct HeldPackageLease {
    pub(super) token: LeaseToken,
    pub(super) connection_id: ConnectionId,
}

/// Workflow #369 S3a: a host package run prepared before its lease (`prepare_package_run`).
pub(super) struct PreparedPackageRun<'a> {
    instance_id: InstanceId,
    instance_alias: String,
    task_request: ContainedTaskRequest,
    task_request_message: RuntimeRequest,
    prepared: PreparedContainedTask,
    prerequisites: Vec<PreparedContainedTask>,
    standard_pack: super::standard_pack::RunStandardPack,
    task_id: IssuedTaskId,
    run_id: IssuedRunId,
    run_links: RuntimeRunLinks,
    execution_provenance: ExecutionBackendProvenance,
    active_run: ActiveContainedRun<'a>,
    control_request_id: RequestId,
    /// Workflow #429 R-0b: whether the run holds its own claim's key (a startup package) or the
    /// ladder's (a rung's run), for the instance's `activity`.
    activity_key: super::instance_activity::KeyHold,
}

impl ActiveContainedRun<'_> {
    fn control(&self) -> Arc<ContainedRunControl> {
        Arc::clone(&self.control)
    }
}

impl PreparedPackageRun<'_> {
    /// #411 B37 (A35-S1): the run's control, which keeps what its terminal notes (its busy end)
    /// after the run released it.
    pub(super) fn control(&self) -> Arc<ContainedRunControl> {
        self.active_run.control()
    }
}

impl Drop for ActiveContainedRun<'_> {
    fn drop(&mut self) {
        // Workflow #429 R-6: a run a stop asked to end that ends without the Runtime's reset
        // needed none; the stop answers so once the run is gone.
        self.control.settle_unreset_stop();
        let mut active = self
            .active
            .lock()
            .expect("active contained-run registry poisoned");
        assert!(
            active.remove(&self.request_id).is_some(),
            "active contained-run identity missing during cleanup"
        );
    }
}

#[derive(Default)]
struct CaptureEvidenceAccumulator {
    pipeline: Option<CapturePipeline>,
    frame_store: Option<actingcommand_artifact_store::FrameStore>,
    pipeline_failure: Option<ArtifactStoreError>,
    counts: CapturePipelineCounts,
    next_frame_index: usize,
    last_frame_index: Option<usize>,
    frames: Vec<PersistedFrameEvidence>,
    pinned: BTreeMap<(Option<usize>, PinnedFrameReason), Option<ArtifactReference>>,
    pending_post_input: bool,
}

// RUN-SCOPE (0.12.149): every check of the run's capture summary below (its counts, its frames,
// its pins and its phase) guards the run's own account: a failed one is a breach of the run
// ([`run_breach`]), never the Runtime's.
impl CaptureEvidenceAccumulator {
    fn captured(&mut self) -> Result<usize, RequestFailure> {
        let frame_index = self.next_frame_index;
        self.next_frame_index = self.next_frame_index.checked_add(1).ok_or_else(|| {
            run_breach(
                SharedCode::CaptureSummaryCountOverflow,
                HostLocation::RecordContainedTaskCapture,
            )
        })?;
        self.counts.captured = self.counts.captured.checked_add(1).ok_or_else(|| {
            run_breach(
                SharedCode::CaptureSummaryCountOverflow,
                HostLocation::RecordContainedTaskCapture,
            )
        })?;
        Ok(frame_index)
    }

    fn persisted(
        &mut self,
        frame_index: usize,
        artifact: &ArtifactReference,
    ) -> Result<(), RequestFailure> {
        if self
            .frames
            .iter()
            .any(|frame| frame.frame_index == frame_index)
        {
            return Err(run_breach(
                SharedCode::CaptureSummaryFrameConflict,
                HostLocation::RecordContainedTaskCapture,
            ));
        }
        self.counts.persisted = self.counts.persisted.checked_add(1).ok_or_else(|| {
            run_breach(
                SharedCode::CaptureSummaryCountOverflow,
                HostLocation::RecordContainedTaskCapture,
            )
        })?;
        self.frames.push(PersistedFrameEvidence {
            frame_index,
            pinned_reason: None,
            artifact: artifact.clone(),
        });
        self.last_frame_index = Some(frame_index);
        if self.pending_post_input {
            self.pin_frame(frame_index, PinnedFrameReason::PostInput)?;
            self.pending_post_input = false;
        }
        Ok(())
    }

    fn effect_completed(&mut self) -> Result<(), RequestFailure> {
        if self.pending_post_input {
            return Err(run_breach(
                HostCode::CaptureSummaryPhaseConflict,
                HostLocation::RecordContainedTaskEffect,
            ));
        }
        self.pending_post_input = true;
        Ok(())
    }

    fn pin_last(&mut self, reason: PinnedFrameReason) -> Result<(), RequestFailure> {
        match self.last_frame_index {
            Some(frame_index) => self.pin_frame(frame_index, reason),
            None => self.pin(None, reason, None),
        }
    }

    fn pin_frame(
        &mut self,
        frame_index: usize,
        reason: PinnedFrameReason,
    ) -> Result<(), RequestFailure> {
        let artifact = self
            .frames
            .iter()
            .find(|frame| frame.frame_index == frame_index)
            .map(|frame| frame.artifact.clone())
            .ok_or_else(|| {
                run_breach(
                    HostCode::CaptureSummaryFrameMissing,
                    HostLocation::RecordContainedTaskPin,
                )
            })?;
        self.pin(Some(frame_index), reason, Some(artifact))
    }

    fn pin(
        &mut self,
        frame_index: Option<usize>,
        reason: PinnedFrameReason,
        artifact: Option<ArtifactReference>,
    ) -> Result<(), RequestFailure> {
        let key = (frame_index, reason);
        if let Some(existing) = self.pinned.get(&key) {
            if existing == &artifact {
                return Ok(());
            }
            return Err(run_breach(
                SharedCode::CaptureSummaryPinConflict,
                HostLocation::RecordContainedTaskPin,
            ));
        }
        self.pinned.insert(key, artifact);
        Ok(())
    }

    fn finalize(
        mut self,
        outcome: TaskOutcome,
        host: &HostShared,
    ) -> Result<CapturePipelineSummary, RequestFailure> {
        if self.pending_post_input {
            self.pin(None, PinnedFrameReason::PostInput, None)?;
        }
        self.pin_last(PinnedFrameReason::Terminal)?;
        if outcome == TaskOutcome::Failure {
            self.pin_last(PinnedFrameReason::Failure)?;
        }
        if let Some(pipeline) = self.pipeline.as_mut() {
            if let Some(error) = self.pipeline_failure.take() {
                return Err(online_observation::observation_artifact_failure(error));
            }
            let mut sink = online_observation::ObservationArtifactSink {
                ledger: &host.ledger,
                events: &host.events,
                verified: None,
                frame_retention: Some((
                    host.owner_epoch,
                    actingcommand_contract::ArtifactPinReason::Explicit,
                )),
            };
            let mut events = RuntimeArtifactEventSink {
                ledger: &host.ledger,
                events: &host.events,
            };
            let mut publish = |store: &ArtifactStore, input: ArtifactWriteRequest<'_>| {
                sink.publish_frame(store, input, None)
            };
            for ((index, reason), original) in &self.pinned {
                if let Some(index) = index {
                    let material = pipeline
                        .pin_frame_with_publisher(*index, *reason, &mut events, Some(&mut publish))
                        .map_err(online_observation::observation_artifact_failure)?;
                    if original.as_ref() != Some(&material) {
                        return Err(online_observation::observation_integrity_failure(
                            HostCode::CapturePinMaterialChanged,
                        ));
                    }
                }
            }
            let summary = pipeline
                .finish_with_publisher(&mut events, Some(&mut publish))
                .map_err(online_observation::observation_artifact_failure)?;
            pipeline
                .cleanup_spills()
                .map_err(online_observation::observation_artifact_failure)?;
            self.counts = summary.counts;
            self.frames = summary.frames;
        }
        let pinned = self
            .pinned
            .into_iter()
            .map(|((frame_index, reason), artifact)| PinnedFrameEvidence {
                frame_index,
                reason,
                artifact,
            })
            .collect();
        // RUN-SCOPE (0.12.149): a summary its own counts, frames and pins do not make is the run's
        // breach, which ends the run with its terminal and no summary
        // (`summary_unless_capacity_refused`).
        build_capture_pipeline_summary(self.counts, pinned, self.frames).map_err(|error| {
            run_breach_failure(RuntimeHostError::relayed_request(
                error.code(),
                HostLocation::FinalizeContainedTaskCaptureSummary.as_str(),
                RuntimeErrorCode::BackendOperationFailed,
            ))
        })
    }
}

/// #411 A64 (ruling C-43): whether the run's execution ended because the run reached its deadline.
fn reached_deadline(
    execution: &Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
) -> bool {
    matches!(
        execution,
        Err(ContainedTaskRunError::Boundary(failure) | ContainedTaskRunError::NonfatalOperation(failure))
            if failure.error.projection().code == RuntimeErrorCode::ContainedTaskDeadlineExceeded
    )
}

/// #411 A34: the capture summary of a run that ends failed or cancelled. A capacity refusal that
/// left it unfinished (the run's refused frame write, or a refused pin or summary write) does
/// not keep the run from its terminal: the run commits its terminal without a summary and keeps
/// the refusal (`Ok(Err(refusal))`) for a `cleanup` link of its own failure. RUN-SCOPE
/// (0.12.149): so does a breach of the run's own summary ([`run_breach`]: its counts, frames or
/// pins), told once by `warn` (`HostShared::warn_run_breach`); a successful run's terminal fails
/// with it. Every other failure ends the run as before, without a terminal (`Err`), and so does a
/// warning the ledger refused.
fn summary_unless_capacity_refused(
    summary: Result<CapturePipelineSummary, RequestFailure>,
    warn: &dyn Fn(&RuntimeHostError) -> Result<(), RequestFailure>,
) -> Result<Result<CapturePipelineSummary, RuntimeHostError>, RequestFailure> {
    match summary {
        Ok(summary) => Ok(Ok(summary)),
        Err(failure)
            if !failure.poison_runtime
                && !failure.error.is_fatal()
                && failure.error.code() == SharedCode::CapacityAdmissionRefused.as_str() =>
        {
            Ok(Err(*failure.error))
        }
        Err(failure) if is_run_breach(&failure) => {
            warn(&failure.error)?;
            Ok(Err(*failure.error))
        }
        Err(failure) => Err(failure),
    }
}

/// Workflow #457: how a direct run's lease ends when its terminal step returned a failure, as the
/// branch that wrote the terminal would end it (`HostShared::execute_contained_task_with_lease`).
#[derive(Clone, Copy)]
enum TerminalStepEnd {
    /// A failed run's lease end (`cleanup_composite_failure_with_run_links`).
    FailedRun,
    /// A cancelled run's: the backend-failure lease end when the Runtime's reset failed, else the
    /// release.
    CancelledRun { reset_failed: bool },
}

/// Workflow #522 S4c: the input boxes (base pixels) of a step's effect intent and the anchor each
/// carries, as `actingcommand_display_adapter::sampled_input_boxes` reads them.
type InputBoxes = (
    Vec<actingcommand_display_adapter::Rect>,
    Vec<Option<actingcommand_display_adapter::Anchor>>,
);

pub(super) struct RuntimeContainedTask<'a> {
    pub(super) host: &'a HostShared,
    pub(super) request: &'a ValidatedRuntimeRequest<'a>,
    pub(super) token: &'a LeaseToken,
    pub(super) instance_alias: &'a str,
    /// MAINT-HOLD: `pub(super)` for the stop of the instance's application at a maintenance page
    /// (`standard_pack.rs`, `end_by_maintenance`).
    pub(super) connection_id: ConnectionId,
    pub(super) task_id: IssuedTaskId,
    pub(super) run_id: IssuedRunId,
    execution_provenance: ExecutionBackendProvenance,
    pub(super) control: Arc<ContainedRunControl>,
    /// The admitted package's `control.json` `game` / `server`, published as `task.game` /
    /// `task.server` once `task.package_admitted` is appended.
    pub(super) declared_game_server: (String, String),
    /// Workflow #463 CH-1 (register §1.455): what the run's admission record carries beside its
    /// package's label: the content hash its admission measured on the bytes it read
    /// (`PackageLoad::content_hash`) and the values handed to the run from outside, sorted by
    /// name. Only recorded; nothing of the run reads them.
    admitted_content_hash: Option<String>,
    admitted_variables: Option<Vec<actingcommand_contract::AdmittedVariable>>,
    pub(super) last_frame_id: Option<IssuedFrameId>,
    /// The device capture time of the frame `last_frame_id` names.
    last_frame_captured_at: Option<SystemTime>,
    /// Workflow #384 D2-S2: the frames the run handed to recognition, in hand-off order: each
    /// frame's device capture time and id.
    reading_frames: Vec<(SystemTime, IssuedFrameId)>,
    /// How many of `reading_frames` the run has joined, in order.
    joined_reading_frames: usize,
    /// Workflow #522 BOOK-RB: how many of `reading_frames` the run had handed over when its last effect
    /// completed: every later one was taken after it.
    reading_frames_before_effect: usize,
    /// The readings that held on the joined frames, accepted before `Finalizing` (Workflow #335
    /// S5b, #384 D2-S2).
    taken_resource_readings: Vec<JoinedReadingFrame>,
    /// Workflow #428 S168-4: the frame a `read_list` step's end check passed on (its device
    /// capture time and id), bound by `ListReadingFrame` until the step's `ListReading`.
    list_end_frame: Option<(SystemTime, IssuedFrameId)>,
    /// Workflow #428 S168-4: the lists the run's steps read whole, accepted before `Finalizing`.
    taken_list_readings: Vec<JoinedListReading>,
    /// Workflow #482 6b: the miss found here of the list the step recorded last whole and not
    /// kept (`list_bytes_exceeded`), until the kernel asks for it
    /// (`ContainedTaskRuntime::list_reading_unkept`); each `ListReading` record sets it anew.
    unkept_list: Option<ListReadingMiss>,
    /// MARK-LOUD: what the run judged of each of its readings (a mark, an adjustment's amount, a
    /// list), read or not, which a successful run's end compares with what the host holds of them
    /// (`HostShared::record_run_readings`).
    run_readings: RunReadings,
    /// Workflow #428 S168-LB1a: the admitted package's `resource_bundle_hash`, which a list's
    /// record names; a list is measured on that record when its step ends.
    list_bundle_hash: String,
    /// Workflow #384 D2-S3: the admitted package's entry task id.
    entry_task_label: String,
    /// Workflow #384 D2-S3: the operation and the ledger sequence of the `task.step_finished` of
    /// the step finished last.
    last_step_finished: Option<(String, u64)>,
    /// Workflow #384 D2-S3: the confirmations of operations that declare adjustments, in order:
    /// the frame's device capture time and id and the sequence of the step's
    /// `task.step_finished`.
    adjustment_confirmations: Vec<(SystemTime, IssuedFrameId, u64)>,
    /// How many of `adjustment_confirmations` the run has joined, in order.
    joined_adjustment_confirmations: usize,
    /// The adjustments of the joined confirmations, in confirmation order.
    taken_adjustments: Vec<Vec<ResourceAdjustmentResult>>,
    /// The plan of the run's adjustments, made once its last confirmation is joined.
    adjustment_plan: Option<AdjustmentPlan>,
    /// Workflow #384 D2-S2: the frame the diagnostic rows now written belong to, when it is not
    /// the last captured one (a joined reading's evaluation and miss).
    pub(super) diagnostic_frame: Option<IssuedFrameId>,
    geometry_session: Option<CaptureGeometrySessionRef>,
    geometry_frame: Option<TaskGeometryFrame>,
    /// The frame extent and the display geometry the run's input prerequisite holds to: the
    /// first frame's, and (Workflow #392 DA-2a, model 392 v1.2 §0.2 C2) each changed frame's once
    /// its geometry was read again and its map rebuilt.
    geometry_current: Option<(CaptureExtent, CaptureGeometryObservation)>,
    /// Workflow #392 DA-2a: what the run's display map was last built on (the frame's size and
    /// its producer's geometry), and that map; `None` before the first frame, and the map `None`
    /// when the adapter could not build one (the kernel's frame gate then refuses the frame).
    geometry_basis: Option<actingcommand_display_adapter::DisplayObservation>,
    geometry_map: Option<actingcommand_display_adapter::DisplayMap>,
    /// Workflow #392 DA-3: the input boxes (base pixels) the step's effect intent drew its points
    /// in, kept for its input only while the run's map is not the plain identity; the input takes
    /// them. Under the identity nothing is kept. Workflow #522 S4c: with the anchor each box's
    /// sampling region carries (`display_anchor`), in the same order.
    input_boxes: Option<InputBoxes>,
    /// The game's declaration or the instance's effective rule. With a calibrated
    /// instance this is the factor resolved on the frame before it reaches the gate.
    pub(super) display_layout: Option<actingcommand_contract::StandardPackDisplayLayout>,
    pub(super) display_calibration: Option<Box<super::display_calibration::RunCalibration>>,
    pub(super) display_base: Option<CaptureExtent>,
    geometry_deadline: Option<Instant>,
    geometry_rechecked: bool,
    /// Workflow #479 IOS-ENTRY (0.12.119): how many frames of the run (every layer's) reached its
    /// geometry, so that its end can tell a refusal of its first frame.
    frames_retained: u32,
    /// Workflow #479 IOS-ENTRY: whether an application effect of the run came before its first
    /// frame (an application entry's, which runs before any capture): the main package started.
    effect_before_first_frame: bool,
    /// Workflow #479 IOS-BLACK (since 0.12.135): the failure of the run's latest capture when it
    /// saw no picture (`saw_no_picture`), until a capture of the run takes a picture again; a
    /// task failure that ends the run meanwhile names it as its cause.
    last_no_picture: Option<Outcome>,
    /// Since 0.12.188: how many captures of the run saw no picture so ([`ScreenMoment`]).
    captures_without_picture: u32,
    /// Workflow #522 (since 0.12.205): the failure of the run's latest capture when its frame gave
    /// a calibrated instance no factor and another frame might
    /// (`display_calibration::may_retry_at_arrival`), until a capture of the run ends otherwise; a
    /// task failure that ends the run meanwhile names it as its cause.
    last_unmeasured: Option<Outcome>,
    /// Workflow #522 (since 0.12.205): the entry pages the run's entry check asked its first frame
    /// for, read only when that frame ended the run as one on a page no package knows, since it gave
    /// no factor or was of the other orientation ([`Self::close_first_entry_check`]); `None` for a
    /// run that checks no entry.
    pub(super) first_entry_pages: Option<Vec<String>>,
    input_step_action_id: Option<ActionId>,
    post_input_action_id: Option<ActionId>,
    /// Since 0.12.181 (the coordinator's ruling of 12-19): the backend's span of the last input
    /// committed since the run's latest `StepStarted` (its own or a layer's), as its
    /// `input.committed` records it; `None` while the step committed none (a wait or application
    /// step, a step that ended before its input) or its last one was not measured. Unlike
    /// `post_input_action_id` it outlives the step's `StepFinished`, which comes before the
    /// failure the step ends with; a run that ends `contained_task_step_unconfirmed` or
    /// `page_confirmation_failed` names it (`touch_response_us`).
    step_touch_response_us: Option<u64>,
    /// #398 R1 §5.2 (RD-3i): when the last input completed; the next capture's floor. Unlike
    /// `post_input_action_id` it outlives the step, because the first frame after an input may
    /// be the next step's.
    pending_input_floor: Option<Instant>,
    /// #398 R1 §5.2 (RD-3i): the stream sequence of the frame delivered last (none for a
    /// snapshot backend); a capture without a new input must deliver a newer frame.
    last_frame_sequence: Option<u64>,
    last_capture_input_action_id: Option<ActionId>,
    /// Backend acquisition span of the last successful capture, consumed by its `CaptureCompleted` trace.
    last_capture_acquire_us: Option<u64>,
    /// Workflow #531: what the run's captures so far measured of their own parts, for the one record
    /// of it at the run's end (`record_capture_timings`).
    pub(super) capture_timings: super::capture_timing::CaptureTimings,
    expected_stability_declaration: Option<StabilityTerminationDeclaration>,
    stability: Option<RuntimeContainedTaskStability>,
    expects_post_admission_ocr: bool,
    /// Workflow #390 OUT-1 (FCM O-05): the package collects OCR fields, so a success that
    /// passed no field page ends with no OCR observation and no fields report.
    collects_ocr_fields: bool,
    post_admission_ocr_observations: u32,
    post_admission_ocr_comparison_recorded: bool,
    pub(super) current_recognition_id: Option<IssuedRecognitionId>,
    pub(super) step_actions: BTreeMap<u32, (IssuedActionId, String)>,
    pub(super) step_index_offset: u32,
    pub(super) executed_steps: Option<u32>,
    /// Workflow #411 A23: the steps the run's own package dispatched, recorded where its layer
    /// ends (`layer_end`); `None` before.
    pub(super) own_executed_steps: Option<u32>,
    /// Workflow #373 NAV-6: the run's shared interrupt pages, read in its preparation; taken
    /// out while one is handled.
    pub(super) interrupts: Option<Box<super::standard_pack::RunInterrupts>>,
    /// Workflow #357 DB-2 (TB7, K4): the shared tables the run bound; evaluation reads no file.
    pub(super) tables: actingcommand_execution_kernel::RunTables,
    /// Workflow #373 NAV-6: the steps the interrupt layers of the run executed.
    pub(super) interrupt_steps: u32,
    /// Workflow #373 NAV-6: the effective configuration records of interrupt layer packages,
    /// one per distinct package, beyond the seven of the run (M-373 §8.3).
    pub(super) interrupt_configurations: u8,
    /// Workflow #373 NAV-6: the most steps the run's own layers can execute (its prerequisite
    /// chain and package, or its entry recovery package and package); interrupt layers fit
    /// within 1000 beside them.
    pub(super) planned_steps: u32,
    /// Workflow #373 NAV-6: one more than the highest step index recorded so far.
    pub(super) next_free_step_index: u32,
    /// Workflow #373 NAV-6: the steps of interrupt layers since the running layer began, which
    /// its later steps follow.
    pub(super) step_shift: u32,
    /// Workflow #373 NAV-6: the running layer's step that an interrupt layer ran inside: its own
    /// index and the index it keeps.
    pub(super) pinned_step: Option<(u32, u32)>,
    /// Workflow #373 NAV-6: whether the traces now recorded are an interrupt layer's.
    pub(super) interrupt_layer: bool,
    pub(super) entry_preflight_recorded: bool,
    /// Workflow #373 NAV-5 (M-373 §5.2 item 1): while the entry gate checks the run's own
    /// entry, the scene of each frame it offers to the shared interrupt pages is kept, so the
    /// first locate takes the check's last frame (`entry_scene`) instead of a new one.
    pub(super) retain_entry_scene: bool,
    pub(super) entry_scene: Option<Scene>,
    /// The coordinator's rulings of 12-25 on the unknown screen, item 4 (since 0.12.186): whether
    /// the layer or the recheck running now leads to the home page by its place in the run: a
    /// request's own home recovery package, a recovery chain step, the recheck of an entry a gate
    /// or a navigation makes after a return home. Set on entering it, put back on leaving.
    pub(super) way_home: bool,
    /// The `package_id` of the run's own package, which a run the host starts itself takes to the
    /// home page whether or not the game's bundle registers it (the same item).
    own_package_label: String,
    /// How many effects the run sent to its instance so far: its committed inputs and its
    /// application effects, every layer's. A frame after one is compared with no frame before it.
    effects_sent: u32,
    sampling_run_seed: Option<u64>,
    used_action_seeds: BTreeSet<u64>,
    /// ACT-2: how many gaps the run has drawn.
    action_gap_draws: u64,
    finalizing: Option<TaskOutcome>,
    capture_evidence: CaptureEvidenceAccumulator,
    pub(super) configuration_records: u8,
    configuration_capture_recorded: bool,
    configuration_input_recorded: bool,
    pub(super) diagnostic_stream: Option<actingcommand_artifact_store::ArtifactStream>,
    pub(super) diagnostic_records: u64,
    pub(super) task_timing: task_timing::TaskTimingObserver,
    pub(super) diagnostic_step: Option<task_diagnostic::DiagnosticStep>,
    pub(super) diagnostic_physical: Option<ActionId>,
    /// Workflow #308: a `run_ending` select record that could not be written. Its failure is
    /// recorded in the ledger when it happens; this keeps that failure when it poisons the runtime
    /// (RUN-SCOPE fix round 1, U4: the failure itself, so that a run whose kernel returned no
    /// failure stops the Runtime with the record's own code), and the failure when the ledger
    /// refused that record too, for the run to join to its own failure.
    unwritten_selection_record: Option<(Option<RuntimeHostError>, Option<RuntimeHostError>)>,
    /// Workflow #384 D2-S4 (D2 model §3.4): a fact refresh run's requested key set: the run reads
    /// only those keys' marks and runs only the segments that reach them. `None` reads every mark.
    reading_keys: Option<BTreeSet<String>>,
    /// Test plan E-3 (EXEC-I3): the first failed read of the kernel's Runtime clock; the run's
    /// next capture, input or record ends the run with it.
    kernel_clock_failure: Option<RuntimeHostError>,
    /// #385 P-k: the factor segments of the run's `step_pacing()` answers.
    pacing: RunPacing,
    /// Workflow #411 B15 R5 (contracts/remedies.md section 4): the run's read-only parameters,
    /// overlaid on every instance fact snapshot the run takes and never stored: its dispatch's
    /// `policy_dispatch_parameters`, else its package's declared defaults.
    run_parameters: actingcommand_execution_kernel::RunParameters,
    /// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P2): the run's first breach of its
    /// own account ([`run_breach`]), once one was met; every later request of the run's kernel
    /// answers it again, and the run ends with it ([`Self::settle_breach`]).
    breach: Option<RuntimeHostError>,
    /// RUN-SCOPE (P4): whether the run's warning of a breach was written; one per run.
    breach_told: bool,
    /// RUN-SCOPE fix round 1 (U3): the ledger's refusal of the run's breach warning, a failure of
    /// the Runtime's; once it is met, every later request of the run and the run's end answer it
    /// before the breach it was refused for ([`Self::breach_gate`], [`Self::settle_breach`]).
    breach_refusal: Option<RuntimeHostError>,
    /// Workflow #501 S4 (ledger revision 14, LD2): the run's own package's external steps, each
    /// its operation id and its runner's identifier (`PreparedContainedTask::external_steps`),
    /// whose starts the run tags with their runner.
    external_steps: Vec<(String, String)>,
    /// Workflow #501 S4 (LD4): the result of an external step whose program exited by itself after
    /// its handshake, with its operation id, until that step's `task.effect_completed` carries it.
    pending_external_effect: Option<(String, Box<actingcommand_contract::ExternalStepResult>)>,
    /// Workflow #501 S4 (LD4 and its fix round): the result of an external step whose program
    /// did not exit by itself (it did not start, its handshake failed, it reached its limit, it
    /// was stopped, its tree was not confirmed empty, its file did not pass its check), which the
    /// run's failed or cancelled terminal carries.
    external_terminal_result: Option<Box<actingcommand_contract::ExternalStepResult>>,
}

/// Since 0.12.186: where a run's captures and effects stood when it took a frame, so that two
/// frames offered one after the other are told from two with something in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScreenMoment {
    /// The frames the run took so far, every layer's.
    frames: u32,
    effects: u32,
    /// The captures that saw no picture so far (since 0.12.188): each stood for a frame of one colour
    /// alone, which no wait offers.
    without_picture: u32,
}

impl ScreenMoment {
    /// Whether the frame of this moment came right after the frame of `earlier`: no effect of the
    /// run in between and no capture that saw no picture, and at most `observation` frames on (the
    /// frames one observation takes).
    pub(super) fn follows(self, earlier: Self, observation: u32) -> bool {
        self.effects == earlier.effects
            && self.without_picture == earlier.without_picture
            && self.frames.saturating_sub(earlier.frames) <= observation
    }
}

/// Since 0.12.186: where a tap no package declares goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreenPlace {
    /// A box seen on the frame as it was read (the scale frame).
    Seen(actingcommand_display_adapter::Rect),
    /// A box in base pixels, with the anchor it moves with when it declares one.
    Declared(
        actingcommand_display_adapter::Rect,
        Option<actingcommand_display_adapter::Anchor>,
    ),
}

pub(super) struct EntryRecoveryRuntime<'a, 'host> {
    pub(super) inner: &'a mut RuntimeContainedTask<'host>,
}

// STORE-FG-2 (review L5): a layer (an entry recovery, prerequisite, navigation or interrupt
// package) never asks a store's admission (the kernel asks only a package's own run, and a store
// update package is never a layer), so this runtime does not override `admit_store_foreground`.
// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P2): every request of a layer that can
// fail is the run's own request (`RuntimeContainedTask::within_run`), so the run's breach answers
// it first and a breach it meets is the run's.
impl ContainedTaskRuntime for EntryRecoveryRuntime<'_, '_> {
    type Error = RequestFailure;

    /// Test plan E-3 (EXEC-I3): the run's own clock.
    fn monotonic_now(&mut self) -> Instant {
        self.inner.monotonic_now()
    }

    /// Workflow #392 DA-2a: an entry recovery layer maps its frames under the run's declaration.
    fn display_layout(&self) -> Option<&actingcommand_contract::StandardPackDisplayLayout> {
        self.inner.display_layout()
    }

    /// Test plan E-3: the run's own waits.
    fn pause(&mut self, duration: Duration) {
        self.inner.pause(duration);
    }

    fn supports_application_effect(&self) -> bool {
        self.inner.supports_application_effect()
    }

    fn control_application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<actingcommand_execution_kernel::ApplicationEffectSupport, Self::Error> {
        self.inner.control_application(action)
    }

    /// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): a layer's key step is sent
    /// on the run's instance, so the run's capability table answers.
    fn key_input_support(
        &mut self,
        key: actingcommand_execution_kernel::StepKey,
    ) -> Result<actingcommand_execution_kernel::KeyInputSupport, Self::Error> {
        self.inner.key_input_support(key)
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps"): no layer holds an external
    /// step (fix round 1: such a package is refused as a layer before it runs); were one to reach
    /// here, it would run on the run's instance, the run's configuration answering for its runner.
    fn external_runner_support(
        &mut self,
        runner: &str,
    ) -> Result<actingcommand_execution_kernel::ExternalRunnerSupport, Self::Error> {
        self.inner.external_runner_support(runner)
    }

    fn run_external(
        &mut self,
        request: &actingcommand_execution_kernel::ExternalStepRequest,
    ) -> Result<actingcommand_execution_kernel::ExternalStepAnswer, Self::Error> {
        self.inner.run_external(request)
    }

    fn update_run_progress(&mut self, executed_steps: u32) {
        self.inner.update_run_progress(executed_steps);
    }

    fn observe_task_timing(&mut self, context: ContainedTaskTimingContext) {
        self.inner.task_timing.replace_context(Some(context));
    }

    fn task_boundary_identity(
        &self,
        boundary: TaskTimingBoundary,
    ) -> task_timing::BoundaryIdentity {
        self.inner.timing_identity(boundary)
    }

    fn observe_task_boundary(
        &mut self,
        timing: actingcommand_execution_kernel::ContainedTaskBoundaryTiming,
    ) {
        self.inner.task_timing.kernel_boundary(timing);
    }

    fn record_page_evaluations(
        &mut self,
        phase: &'static str,
        results: &actingcommand_page_detector::PageBatchResult,
        timing: Option<ContainedTaskEvaluationTiming>,
    ) -> Result<(), Self::Error> {
        // RUN-SCOPE (0.12.149, P2): a layer's request is the run's own.
        self.inner.within_run(|run| {
            if let Some(timing) = timing {
                run.task_timing.record_evaluation(
                    timing,
                    run.last_frame_id.map(|id| *id.transport()),
                    run.current_recognition_id.map(|id| *id.transport()),
                );
            }
            run.diagnostic_pages(phase, results)?;
            run.record_capture_recognition(results)
        })
    }

    /// LOAD-3 (Workflow #407, register §1.260): an entry recovery layer's loading records are the
    /// run's.
    fn record_loading(
        &mut self,
        record: actingcommand_execution_kernel::LoadingRecord<'_>,
    ) -> Result<(), Self::Error> {
        self.inner.record_loading(record)
    }
    /// Workflow #386 SR-1 (scheduling model §2.2): the Runtime samples.
    fn sampling_supported(&self) -> bool {
        true
    }

    /// Workflow #386 SR-1: a cancellation (deadline, client, operator pause) under its own code.
    fn candidate_sampling_checkpoint(&mut self) -> Result<(), Self::Error> {
        self.inner.candidate_sampling_checkpoint()
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 item 4): the run's step pacing.
    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.inner.step_pacing()
    }

    /// #385 P-k: the run's extra wait rounds count in its own evidence.
    fn observe_extra_wait_round(&mut self) {
        self.inner.observe_extra_wait_round();
    }

    /// ACT-2: the run's draws and diagnostics, as for its own steps.
    fn step_action_gap(&mut self) -> Result<std::time::Duration, Self::Error> {
        self.inner.step_action_gap()
    }

    /// ACT-1: the Runtime's holds, as for the run's own steps.
    fn settled_path_held(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<bool, Self::Error> {
        self.inner.settled_path_held(package_id, operation_label)
    }

    /// ACT-1: recorded in the run's own diagnostics.
    fn settled_path_fell_back(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<(), Self::Error> {
        self.inner
            .settled_path_fell_back(package_id, operation_label)
    }

    fn record_candidate_evaluation(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::TargetEvaluation,
        >,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.inner
            .record_candidate_evaluation(target_id, result, timing)
    }

    /// Workflow #503 LIST-B: as the run's own ([`RuntimeContainedTask`]).
    fn record_candidate_pool(
        &mut self,
        feature: &str,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.inner.record_candidate_pool(feature, timing)
    }

    /// ACT-4: recorded as for the run's own steps.
    fn record_expected_target(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::TargetEvaluation,
        >,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.inner.record_expected_target(target_id, result, timing)
    }

    fn record_guard_evaluation(
        &mut self,
        target: Option<&str>,
        result: Option<
            &actingcommand_recognition_pack::RecognitionPackResult<
                actingcommand_recognition_pack::TargetEvaluation,
            >,
        >,
        evaluation: ContainedTaskGuardEvaluation,
    ) -> Result<(), Self::Error> {
        self.inner
            .record_guard_evaluation(target, result, evaluation)
    }
    fn record_ocr_evaluation(
        &mut self,
        target: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.inner.record_ocr_evaluation(target, result)
    }

    fn classify_error(error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
        RuntimeContainedTask::classify_error(error)
    }

    /// Workflow #479 IOS-BLACK (since 0.12.135): as the run's own.
    fn capture_saw_no_picture(error: &Self::Error) -> bool {
        RuntimeContainedTask::capture_saw_no_picture(error)
    }

    fn capture_uncalibrated(error: &Self::Error) -> bool {
        RuntimeContainedTask::capture_uncalibrated(error)
    }

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        self.inner.capture()
    }

    fn committed_input_frame(
        &mut self,
        reference: actingcommand_contract::InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        self.inner.committed_input_frame(reference)
    }

    fn action_seed(
        &mut self,
        step_index: u32,
        operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        self.inner.action_seed(step_index, operation_label)
    }

    /// Workflow #406 T12: the run's touch keys, as its own steps read them.
    fn touch_sampling(
        &mut self,
    ) -> Result<Option<actingcommand_execution_kernel::TouchSampling>, Self::Error> {
        self.inner.touch_sampling()
    }

    /// Workflow #406 T12: the run's instance's landing history chooses, as for its own steps.
    fn choose_touch_candidate(
        &mut self,
        region: &actingcommand_contract::InputSamplingRegion,
        candidates: &[(i32, i32)],
    ) -> Result<usize, Self::Error> {
        self.inner.choose_touch_candidate(region, candidates)
    }

    fn selection_state(
        &mut self,
        request: actingcommand_execution_kernel::SelectionStateRequest,
    ) -> Result<actingcommand_execution_kernel::SelectionState, Self::Error> {
        self.inner.selection_state(request)
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.inner.input(action, frame)
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        if matches!(
            &trace,
            ContainedTaskTrace::PackageAdmitted { .. }
                | ContainedTaskTrace::RunStarted
                | ContainedTaskTrace::Finalizing { .. }
        ) {
            Ok(())
        } else {
            self.inner.record(trace)
        }
    }

    /// Workflow #373 NAV-6: a layer of the run looks at the run's shared interrupt pages too.
    fn shared_interrupt(
        &mut self,
        frame: actingcommand_execution_kernel::SharedInterruptFrame<'_>,
    ) -> Result<
        actingcommand_execution_kernel::SharedInterruptVerdict,
        ContainedTaskRunError<Self::Error>,
    > {
        self.inner.shared_interrupt(frame)
    }

    /// Workflow #463 U1, fix round 2: and recognises them as the run does, handling none.
    fn shared_interrupt_shown(
        &mut self,
        frame: actingcommand_execution_kernel::SharedInterruptFrame<'_>,
    ) -> Result<
        actingcommand_execution_kernel::SharedInterruptShown<Self::Error>,
        ContainedTaskRunError<Self::Error>,
    > {
        self.inner.shared_interrupt_shown(frame)
    }

    /// Workflow #357 DB-2: a layer of the run reads the tables the run bound.
    fn standard_pack_table(
        &mut self,
        path: &str,
    ) -> Option<Arc<actingcommand_execution_kernel::LoadedTable>> {
        self.inner.tables.table(path)
    }
}

fn fail_contained_task_entry(
    runtime: &RuntimeContainedTask<'_>,
    code: &'static str,
) -> Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>> {
    runtime
        .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
            disposition: TaskEntryTargetDisposition::FailClosed,
            outcome: Some(Outcome::relayed(code)),
        })
        .map_err(ContainedTaskRunError::Boundary)?;
    Err(ContainedTaskRunError::task(code))
}

/// Workflow #411 A1: [`fail_contained_task_entry`] whose failure carries `outcome`, the outcome
/// of `code` with the values that code declares, on the fail-closed disposition and on the
/// error, so the run's terminal and receipt carry them too.
fn fail_contained_task_entry_with(
    runtime: &RuntimeContainedTask<'_>,
    code: impl Into<Code>,
    outcome: Outcome,
) -> Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>> {
    runtime
        .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
            disposition: TaskEntryTargetDisposition::FailClosed,
            outcome: Some(outcome.clone()),
        })
        .map_err(ContainedTaskRunError::Boundary)?;
    Err(ContainedTaskRunError::task_with_outcome(code, outcome))
}

struct RuntimeContainedTaskStability {
    declaration: StabilityTerminationDeclaration,
    previous_frame_id: IssuedFrameId,
    last_step_index: u32,
    consecutive_unchanged: u32,
    pending_terminal: Option<RuntimeContainedTaskStabilityTerminal>,
    terminal_recorded: bool,
}

struct RuntimeContainedTaskStabilityTerminal {
    step_index: u32,
    operation_label: String,
    reason: StabilityTerminalReason,
}

struct RuntimeContainedTaskStabilityComparison {
    step_index: u32,
    operation_label: String,
    declaration: StabilityTerminationDeclaration,
    result: StabilityComparisonResult,
    prior_consecutive_unchanged: u32,
    new_consecutive_unchanged: u32,
    terminal_reason: Option<StabilityTerminalReason>,
}

#[derive(serde::Serialize)]
struct RuntimeContainedTaskStabilityDiagnostic<'a> {
    schema_version: &'static str,
    task_id: &'a TaskId,
    run_id: &'a RunId,
    action_id: &'a ActionId,
    step_index: u32,
    operation_label: &'a str,
    previous_frame_id: &'a FrameId,
    current_frame_id: &'a FrameId,
    region: &'a actingcommand_execution_kernel::StabilityRegion,
    comparison_mode: actingcommand_execution_kernel::StabilityComparisonMode,
    comparison_parameters: &'a actingcommand_execution_kernel::StabilityComparisonParameters,
    result: StabilityComparisonResult,
    prior_consecutive_unchanged: u32,
    new_consecutive_unchanged: u32,
    consecutive_unchanged_threshold: u32,
    max_steps: u32,
    terminal_reason: Option<StabilityTerminalReason>,
}

#[derive(serde::Serialize)]
struct RuntimeContainedTaskOcrObservationDiagnostic<'a> {
    schema_version: &'static str,
    task_id: &'a TaskId,
    run_id: &'a RunId,
    frame_id: &'a FrameId,
    frame_index: u32,
    frame_artifact: &'a actingcommand_contract::ArtifactReference,
    observation: &'a PostAdmissionOcrObservation,
}

#[derive(serde::Serialize)]
struct RuntimeContainedTaskOcrComparisonDiagnostic<'a, T: serde::Serialize> {
    schema_version: &'static str,
    task_id: &'a TaskId,
    run_id: &'a RunId,
    final_frame_id: &'a FrameId,
    report: &'a T,
}

#[derive(serde::Serialize)]
struct RuntimeContainedTaskOcrFailureDiagnostic<'a> {
    schema_version: &'static str,
    request_id: RequestId,
    correlation_id: CorrelationId,
    instance_id: InstanceId,
    lease_id: LeaseId,
    task_id: &'a TaskId,
    run_id: &'a RunId,
    frame_id: &'a FrameId,
    failure_code: &'static str,
    detail: &'a str,
    detail_utf8_bytes: usize,
    detail_sha256: String,
}

/// The registered code of a frame whose page recognition failed (Workflow #378 A2-P): the
/// recognition pack's code of the failed target's cause, else
/// `contained_task_recognition_failed`.
fn recognition_failure_code(error: &actingcommand_page_detector::PageDetectorError) -> Code {
    match &error.failed_target {
        Some(target) => target.cause.code().code(),
        None => SharedCode::ContainedTaskRecognitionFailed.code(),
    }
}

/// A failure of the run's task geometry that no lost device link explains
/// ([`RuntimeHostError::into_display_failure`]): the device delivered its frame, and the frame, its
/// display's declaration or the run's own account of them is at fault.
pub(super) fn task_geometry_error(code: impl Into<Code>) -> RuntimeHostError {
    unread_geometry_error(code).into_display_failure()
}

/// Since 0.12.197: a read of the device's own geometry that failed, or that found the producer of
/// the frame gone. The device may have left between the frame and the read, so this is a failure
/// of the device, as a failed capture is.
fn unread_geometry_error(code: impl Into<Code>) -> RuntimeHostError {
    RuntimeHostError::request(
        code,
        HostLocation::ObserveTaskGeometry,
        RuntimeErrorCode::CaptureFailed,
    )
}

fn task_geometry_failure_ref(error: &RuntimeHostError) -> TaskGeometryFailure {
    TaskGeometryFailure {
        outcome: error.outcome(),
        event_id: error.diagnostics().recorded_event().get().copied(),
    }
}

/// Workflow #392 DA-2a (register §1.25 X8): what changed between the display the run's map was
/// built on and the frame's: its size (the frame's, its display's or its crop), else its rotation,
/// else its insets.
fn display_change(
    before: &actingcommand_display_adapter::DisplayObservation,
    after: &actingcommand_display_adapter::DisplayObservation,
) -> TaskGeometryRecheckTrigger {
    if before.frame != after.frame || before.display != after.display || before.crop != after.crop {
        TaskGeometryRecheckTrigger::ExtentChanged
    } else if before.rotation != after.rotation {
        TaskGeometryRecheckTrigger::RotationChanged
    } else {
        TaskGeometryRecheckTrigger::InsetsChanged
    }
}

pub(super) fn task_geometry_conclusion_error(
    conclusion: TaskGeometryConclusion,
) -> RuntimeHostError {
    match conclusion {
        TaskGeometryConclusion::AspectMismatch { .. } => {
            task_geometry_error(HostCode::ContainedTaskGeometryFrameDisplayMismatch)
        }
        // The stream or the process that made the frame was gone when its display was read.
        TaskGeometryConclusion::Unknown {
            reason: TaskGeometryUnknownReason::ProducerUnavailable,
        } => unread_geometry_error(HostCode::ContainedTaskGeometryUnknown),
        TaskGeometryConclusion::Unknown { .. } => {
            task_geometry_error(HostCode::ContainedTaskGeometryUnknown)
        }
        TaskGeometryConclusion::Unavailable => {
            unread_geometry_error(HostCode::ContainedTaskGeometryUnavailable)
        }
        TaskGeometryConclusion::Pass | TaskGeometryConclusion::FixtureNotApplicable => {
            task_geometry_error(HostCode::ContainedTaskGeometryProducerBindingMismatch)
        }
    }
}

/// ISO-2 (#419 R1, ISO-M rows A03, E07): a geometry read or check of the run's own capture
/// producer that failed fatally with its resources confirmed (the emulator died between the
/// run's capture and the read) fails only the run, as a task-geometry failure:
/// `contained_task_geometry_unavailable`, caused by the read's failure. An unconfirmed close
/// (its fence is the instance's) and a `Global` failure keep their fatality.
pub(super) fn geometry_read_failure(
    error: RuntimeHostError,
    instance_id: InstanceId,
) -> RuntimeHostError {
    if !error.is_fatal()
        || error.lifecycle.resource_quiescence == Some(ResourceQuiescence::Unconfirmed)
        || error.scope_at(Some(instance_id)) == crate::FailureScope::Global
    {
        return error;
    }
    unread_geometry_error(HostCode::ContainedTaskGeometryUnavailable)
        .with_caused_by(error.outcome())
}

/// Workflow #479 IOS-ENTRY (0.12.119): whether `error` is the frame gate's refusal of a frame of
/// the other orientation than its package's: `display_map_unresolved` with `display_problem`
/// `orientation_mismatch` at stage `display_map_build`. Since 0.12.186 the handling of a screen no
/// page is recognised on asks it of its own looks.
pub(super) fn orientation_refusal(
    error: &actingcommand_execution_kernel::ContainedTaskError,
) -> bool {
    use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
    let outcome = error.outcome();
    let says = |key: &str, word: &str| {
        outcome.value(key).and_then(serde_json::Value::as_str) == Some(word)
    };
    error.code().as_str() == DisplayCode::MapUnresolved.as_str()
        && says(
            "display_problem",
            DisplayProblem::OrientationMismatch.as_str(),
        )
        && says("stage", DisplayLocation::MapBuild.as_str())
}

/// Workflow #522 (since 0.12.205): whether `error` names `cause` as one of its causes already.
fn names_cause(
    error: &actingcommand_execution_kernel::ContainedTaskError,
    cause: &Outcome,
) -> bool {
    error
        .outcome()
        .causes()
        .iter()
        .any(|link| link.outcome() == cause)
}

/// Workflow #392 DA-4b-D: a declared safe area the frame cannot have, as `display_map_unresolved`
/// at stage `display_map_build` with the frame's size and its `display_problem`: the file and the
/// JSON pointer of a broken declaration, the two files of a repeated model, the setting whose model
/// no file declares (and the directory), or the file of the model that has no form for the frame.
/// Workflow #392 (`runtime-client` 22; the coordinator's rulings of 12-05, item 19): also the
/// refusal a `DisplayRuleView` answers for such a frame (`standard_pack.rs`).
pub(super) fn safe_area_refusal(
    refusal: crate::display_safe_area::SafeAreaRefusal,
    model_key: &str,
    width: u32,
    height: u32,
) -> RuntimeHostError {
    use crate::display_safe_area::SafeAreaRefusal;
    use actingcommand_display_adapter::{DisplayCode, DisplayLocation, DisplayProblem};
    task_geometry_error(DisplayCode::MapUnresolved).with_outcome_values(|outcome| {
        let outcome = outcome
            .stage(DisplayLocation::MapBuild)
            .frame_width(width)
            .frame_height(height);
        match refusal {
            SafeAreaRefusal::DeclarationInvalid { path, json_pointer } => outcome
                .display_problem(DisplayProblem::SafeAreaDeclarationInvalid)
                .path(path)
                .json_pointer(json_pointer),
            SafeAreaRefusal::ModelRepeated { path, other_path } => outcome
                .display_problem(DisplayProblem::SafeAreaModelRepeated)
                .path(path)
                .other_path(other_path),
            SafeAreaRefusal::ModelUndeclared { directory } => outcome
                .display_problem(DisplayProblem::SafeAreaModelUndeclared)
                .config_key(model_key)
                .path(directory),
            SafeAreaRefusal::FormUndeclared { path } => outcome
                .display_problem(DisplayProblem::SafeAreaFormUndeclared)
                .path(path),
        }
    })
}

pub(super) fn task_geometry_request_failure(
    error: RuntimeHostError,
    event: Option<&PersistedEvent>,
) -> RequestFailure {
    if let Some(event) = event {
        let _ = error.diagnostics().recorded_event().set(*event.event_id());
    }
    RequestFailure {
        state: RuntimeReceiptState::Failed,
        terminal: event.map(terminal),
        poison_runtime: error.is_fatal(),
        task_failure: Some(TaskFailureEvidence {
            outcome: error.outcome(),
            severe: error.is_fatal(),
        }),
        error: Box::new(error),
    }
}

/// Workflow #392 DA-3 (DA-5ab: a Lab operation's input too): an input the display map does not
/// send (`DisplayMap::send_input`), as the request's failure; nothing was sent.
/// `display_map_unresolved` with its `display_problem`, `stage` and the frame's and the base's
/// sizes; `display_map_stale` at `display_input_map`; a point outside the device frame or its box,
/// `contained_task_input_out_of_bounds`. None is a failure of the device
/// ([`RuntimeHostError::into_display_failure`]).
pub(super) fn input_send_failure(
    error: actingcommand_display_adapter::InputSendError,
) -> RequestFailure {
    use actingcommand_display_adapter::{DisplayCode, DisplayLocation, InputSendError};
    let refused = match error {
        InputSendError::Unresolved(refusal) => RuntimeHostError::request(
            DisplayCode::MapUnresolved,
            HostLocation::ValidateTaskGeometryInput,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| {
            outcome
                .display_problem(refusal.problem)
                .stage(refusal.stage)
                .frame_width(refusal.frame.width())
                .frame_height(refusal.frame.height())
                .base_width(refusal.base.width())
                .base_height(refusal.base.height())
        }),
        InputSendError::Stale(_) => RuntimeHostError::request(
            DisplayCode::MapStale,
            HostLocation::ValidateTaskGeometryInput,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| outcome.stage(DisplayLocation::InputMap)),
        InputSendError::OutOfBounds => RuntimeHostError::request(
            ExecutionKernelCode::ContainedTaskInputOutOfBounds.code(),
            HostLocation::ValidateTaskGeometryInput,
            RuntimeErrorCode::BackendOperationFailed,
        ),
    };
    task_geometry_request_failure(refused.into_display_failure(), None)
}

impl RuntimeContainedTask<'_> {
    /// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P2): every request of the run's
    /// kernel (its own steps' and its layers', [`EntryRecoveryRuntime`] too) and every record the
    /// run's layers write ([`Self::append_task`]) first meets the run's breach: once a check of the
    /// run's own account failed ([`run_breach`]), each later one answers that first failure again,
    /// before anything is sent to the device, captured or recorded. A kernel that took the failure
    /// and went on (a linear step's closing decision ends with no classification on a failure that
    /// is not its bookkeeping's) meets it again at its next request. RUN-SCOPE fix round 1 (U3):
    /// once the ledger refused the run's breach warning, that refusal, the Runtime's failure,
    /// answers first, so the breach never covers it.
    pub(super) fn breach_gate(&self) -> Result<(), RequestFailure> {
        if let Some(refusal) = &self.breach_refusal {
            return Err(RequestFailure::poison_without_terminal(refusal.clone()));
        }
        match &self.breach {
            Some(error) => Err(run_breach_failure(error.clone())),
            None => Ok(()),
        }
    }

    /// RUN-SCOPE (P2): one request of the run's kernel, `request`: the run's breach answers it
    /// first ([`Self::breach_gate`]); otherwise it runs, and a breach it meets is kept for the run
    /// ([`Self::note_breach`]).
    pub(super) fn within_run<T>(
        &mut self,
        request: impl FnOnce(&mut Self) -> Result<T, RequestFailure>,
    ) -> Result<T, RequestFailure> {
        self.breach_gate()?;
        let answer = request(self);
        self.note_breach(answer)
    }

    /// RUN-SCOPE (P2, P4): `result`, the answer of one request of the run's kernel. The first
    /// breach of the run it carries is kept for the run ([`Self::keep_breach`]); a later one, and
    /// every other answer, passes as it is.
    pub(super) fn note_breach<T>(
        &mut self,
        result: Result<T, RequestFailure>,
    ) -> Result<T, RequestFailure> {
        result.map_err(|failure| self.noted(failure))
    }

    /// RUN-SCOPE (P2, P4): [`Self::note_breach`] of one failure: the failure itself, or the
    /// ledger's refusal of its warning.
    fn noted(&mut self, failure: RequestFailure) -> RequestFailure {
        if !is_run_breach(&failure) {
            return failure;
        }
        match self.keep_breach(&failure.error) {
            Ok(()) => failure,
            Err(warning) => warning,
        }
    }

    /// RUN-SCOPE (P2): [`Self::within_run`] of a request that answers the kernel's run error (the
    /// shared interrupt pages): the run's breach answers it first as the kernel takes a failure
    /// its owner calls nonfatal.
    fn within_run_kernel<T>(
        &mut self,
        request: impl FnOnce(&mut Self) -> Result<T, ContainedTaskRunError<RequestFailure>>,
    ) -> Result<T, ContainedTaskRunError<RequestFailure>> {
        self.breach_gate()
            .map_err(ContainedTaskRunError::NonfatalOperation)?;
        request(self).map_err(|error| match error {
            ContainedTaskRunError::Boundary(failure) => {
                ContainedTaskRunError::Boundary(self.noted(failure))
            }
            ContainedTaskRunError::NonfatalOperation(failure) => {
                ContainedTaskRunError::NonfatalOperation(self.noted(failure))
            }
            ContainedTaskRunError::Task(error) => ContainedTaskRunError::Task(error),
        })
    }

    /// RUN-SCOPE (P2, P4): keeps `error` as the run's breach when the run has none yet, and tells
    /// it once (`HostShared::warn_run_breach`); a run that has one already keeps the first. A
    /// warning the ledger refused is that refusal, which stops the Runtime as any refused record
    /// does.
    fn keep_breach(&mut self, error: &RuntimeHostError) -> Result<(), RequestFailure> {
        if self.breach.is_some() {
            return Ok(());
        }
        self.breach = Some(error.clone());
        self.tell_breach(error)
    }

    /// RUN-SCOPE (P4): tells `error`, a breach met by the run, once per run
    /// (`HostShared::warn_run_breach`); the run's first one is told, a later one is not.
    /// RUN-SCOPE fix round 1 (U3): a warning the ledger refused is kept as the run's
    /// `breach_refusal`, which every later request of the run and the run's end answer first.
    fn tell_breach(&mut self, error: &RuntimeHostError) -> Result<(), RequestFailure> {
        if std::mem::replace(&mut self.breach_told, true) {
            return Ok(());
        }
        let told = self.host.warn_run_breach(
            error,
            self.instance_alias,
            self.control.request_id,
            self.links(),
        );
        if let Err(refusal) = &told
            && self.breach_refusal.is_none()
        {
            self.breach_refusal = Some(refusal.error.as_ref().clone());
        }
        told
    }

    /// RUN-SCOPE (P2, P3; P5 B5): what the run ends with once its kernel returned `execution`.
    /// A failure that poisons stays as it is (the ledger, a clock, an identifier: the Runtime's).
    /// A breach the run's layers returned without a request of the kernel in between is kept as
    /// the run's, and so is a success the run's `Finalizing` did not announce with its outcome
    /// (`contained_task_finalizing_state_invalid`; the success terminal is not written yet). Then
    /// a run that holds a breach ends failed with it, whatever its kernel returned (a success, a
    /// failure of its own after it took the breach and went on): its terminal is `task.failed`
    /// with the first breach's code, not severe, and its lease ends as for any failure of a run
    /// in its course. RUN-SCOPE fix round 1 (U3): a run whose breach warning the ledger refused
    /// ends with that refusal instead, which stops the Runtime at once, before any terminal.
    fn settle_breach(
        &mut self,
        execution: &mut Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
    ) {
        let returned = match &*execution {
            Err(
                ContainedTaskRunError::Boundary(failure)
                | ContainedTaskRunError::NonfatalOperation(failure),
            ) => {
                if failure.poison_runtime {
                    return;
                }
                is_run_breach(failure).then(|| failure.error.as_ref().clone())
            }
            Ok(outcome) if self.finalizing != Some(outcome.outcome) => Some(
                RuntimeHostError::request(
                    HostCode::ContainedTaskFinalizingStateInvalid,
                    ContractLocation::RunContainedTask,
                    RuntimeErrorCode::BackendOperationFailed,
                )
                .into_run_breach(),
            ),
            _ => None,
        };
        if let Some(error) = returned
            && let Err(warning) = self.keep_breach(&error)
        {
            *execution = Err(ContainedTaskRunError::Boundary(warning));
            return;
        }
        if let Some(refusal) = &self.breach_refusal {
            *execution = Err(ContainedTaskRunError::Boundary(
                RequestFailure::poison_without_terminal(refusal.clone()),
            ));
            return;
        }
        if let Some(error) = &self.breach {
            *execution = Err(ContainedTaskRunError::NonfatalOperation(
                run_breach_failure(error.clone()),
            ));
        }
    }

    /// Workflow #522 (since 0.12.205; `contracts/display-adapter.md` section 15, "A first frame
    /// that gives no factor"): a run that ended on its first frame because that frame gave its
    /// calibrated instance no factor and another frame might
    /// (`display_calibration::may_retry_at_arrival`), before its main package started, met a
    /// screen nothing of it is known of, as a run on a page no package knows has: it ends with
    /// `contained_task_page_unknown`, the refusal whole as its cause. Where that frame was asked
    /// for by the run's entry check, the check is recorded as any that matched no page and closed
    /// with that failure, so the run failed at its entry. Every other end stays as it is.
    fn end_unmeasured_first_frame(
        &mut self,
        execution: &mut Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
    ) {
        if self.frames_retained != 0
            || self.effect_before_first_frame
            || self.control.run_entry().started
        {
            return;
        }
        let Err(ContainedTaskRunError::NonfatalOperation(refused)) = &*execution else {
            return;
        };
        if !super::display_calibration::may_retry_at_arrival(refused) {
            return;
        }
        let outcome =
            Outcome::new(SharedCode::ContainedTaskPageUnknown).caused_by(refused.error.outcome());
        // The cause is named above, once; and the run kept no frame whose geometry its end could
        // check again.
        self.last_unmeasured = None;
        self.geometry_rechecked = true;
        *execution = Err(match self.close_first_entry_check(&outcome) {
            Ok(()) => ContainedTaskRunError::task_with_outcome(
                SharedCode::ContainedTaskPageUnknown,
                outcome,
            ),
            Err(failure) => ContainedTaskRunError::Boundary(failure),
        });
    }

    /// The facts of the entry check the run's first frame was asked for
    /// (`first_entry_pages`), which matched no page and ended the run with `outcome`; none for a
    /// run that checks no entry.
    fn close_first_entry_check(&mut self, outcome: &Outcome) -> Result<(), RequestFailure> {
        let Some(required_pages) = self.first_entry_pages.take() else {
            return Ok(());
        };
        for fact in [
            TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages,
                matched_page: None,
                matched: false,
            },
            TaskSemanticFact::EntryRecoveryDecision { required: true },
            TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::FailClosed,
                outcome: Some(outcome.clone()),
            },
        ] {
            self.record_entry_fact(fact)?;
        }
        Ok(())
    }

    /// Workflow #428 S168-LB1a (LB1-5b): whether the list `joined`, read whole, is larger than one
    /// observation holds, measured on the record the run's end would publish for it: its instance,
    /// entry task and package, the run, the frame its end check passed on and that frame's capture
    /// time.
    fn list_over_observation_bytes(
        &self,
        joined: &JoinedListReading,
    ) -> Result<bool, RequestFailure> {
        let run_text = resource_reading_identifier_text(self.run_id.transport())?;
        let frame_text = resource_reading_identifier_text(joined.frame_id.transport())?;
        let writer = ListRecordWriter {
            instance_alias: self.instance_alias,
            task_label: &self.entry_task_label,
            resource_bundle_hash: &self.list_bundle_hash,
        };
        Ok(list_reading_fact_record(
            writer,
            joined,
            reading_unix_ms(joined.captured_at)?,
            &run_text,
            &frame_text,
        )
        .is_some_and(|record| list_record_over_observation_bytes(&record)))
    }

    /// Workflow #384 D2-S4: runs the run's own package: for its requested key set when the run
    /// is a fact refresh, otherwise whole.
    pub(super) fn run_main(
        &mut self,
        prepared: &PreparedContainedTask,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>> {
        match self.reading_keys.clone() {
            Some(keys) => prepared.run_for_reading_keys(self, &keys),
            None => prepared.run(self),
        }
    }

    fn geometry_operation_deadline(&self) -> Result<Instant, RequestFailure> {
        let deadline = self
            .host
            .package_material_deadline(self.control.deadline())?;
        let Some(context) = self.task_timing.context() else {
            return Ok(deadline);
        };
        // #385 P-k (PERF v1.4.2 §5.3): once the run had a factor segment above 1000 the
        // kernel's deadline lies on its budget clock, later on the Runtime clock than its
        // reading; the run's wall ceiling, the host's deadline, bounds the read alone.
        if self.pacing.reduction.is_some() {
            return Ok(deadline);
        }
        // Test plan E-3 (EXEC-I3): the kernel's deadline is an instant of the Runtime clock and
        // the geometry read compares with the process clock, so the time it leaves is carried
        // over; on the system clock the two are one clock.
        let left = context.deadline().saturating_duration_since(
            self.host
                .kernel_instant()
                .map_err(RequestFailure::poison_without_terminal)?,
        );
        Ok(Instant::now()
            .checked_add(left)
            .map_or(deadline, |kernel| deadline.min(kernel)))
    }

    /// The gates a request the kernel did not make meets before it is asked of the run's exit
    /// (which reads the run's stop and its key again): an external step's proxy request, and since
    /// 0.12.186 a look at or a press on a screen no page is recognised on. Once the run's stop, its
    /// deadline, a pause or a key no longer its own came, or its instance is fenced, nothing more is
    /// asked: no capture, no input.
    pub(super) fn exit_gates(&self) -> Result<(), RequestFailure> {
        self.ensure_active()?;
        let instance_id = self.control.instance_id;
        if self
            .host
            .resource_fenced(instance_id)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Err(RequestFailure::fence_without_terminal(
                super::resource_fence::resource_fence_error(
                    instance_id,
                    RuntimeErrorCode::BackendOperationFailed,
                ),
            ));
        }
        match self.host.external_key_lost(self.token) {
            Some(lost) => Err(lost),
            None => Ok(()),
        }
    }

    /// #385 P-k2 (register §1.108 PK2-4; PERF v1.4.2 §5.3, §5.6): the kernel's wait `wait`, cut
    /// to the Runtime-clock time left before the run's host deadline; none once the deadline
    /// has passed, and whole for a run without one. A failed clock read is kept, as the
    /// kernel's own reads keep theirs, so the run's next capture, input or record ends it with
    /// that failure; the wait is then none.
    pub(super) fn wait_within_host_deadline(&mut self, wait: Duration) -> Duration {
        let deadline_ms = self.control.deadline();
        if deadline_ms == 0 {
            return wait;
        }
        match self.host.monotonic_ms() {
            Ok(now_ms) => wait.min(Duration::from_millis(deadline_ms.saturating_sub(now_ms))),
            Err(error) => {
                if self.kernel_clock_failure.is_none() {
                    self.kernel_clock_failure = Some(error);
                }
                Duration::ZERO
            }
        }
    }

    /// Test plan E-3 (EXEC-I3): the failed read of the kernel's Runtime clock, if one was kept.
    fn kernel_clock_read(&self) -> Result<(), RequestFailure> {
        match &self.kernel_clock_failure {
            Some(error) => Err(RequestFailure::poison_without_terminal(error.clone())),
            None => Ok(()),
        }
    }

    fn read_task_geometry(
        &self,
        reuse_frame: bool,
    ) -> RuntimeHostResult<CaptureGeometryObservation> {
        let deadline = self
            .geometry_deadline
            .ok_or_else(|| task_geometry_error(HostCode::ContainedTaskGeometryBudgetUnavailable))?;
        let now = self.host.monotonic_ms()?;
        if Instant::now() >= deadline || self.control.cancellation_reason(now).is_some() {
            return Err(task_geometry_error(
                HostCode::ContainedTaskGeometryBudgetUnavailable,
            ));
        }
        let session = self.geometry_session.as_ref().ok_or_else(|| {
            task_geometry_error(HostCode::ContainedTaskGeometrySessionUnavailable)
        })?;
        let frame = self
            .geometry_frame
            .as_ref()
            .ok_or_else(|| task_geometry_error(HostCode::ContainedTaskGeometryFrameUnavailable))?;
        // This checks the original session; it cannot create or reopen a producer.
        self.host
            .execution()?
            .validate_capture_geometry_session(session, deadline)
            .map_err(|error| {
                RuntimeHostError::execution(HostLocation::ValidateTaskGeometrySession, &error)
            })?;
        if frame.backend == CaptureBackendName::FixtureSimulation
            || reuse_frame && frame.backend == CaptureBackendName::NemuIpc
        {
            return Ok(frame.producer.clone());
        }
        self.host
            .execution()?
            .observe_capture_geometry(session, deadline)
            .map_err(|error| RuntimeHostError::execution(HostLocation::ObserveTaskGeometry, &error))
    }

    /// Records one task geometry observation. Workflow #392 DA-2a (register §1.25 X7): a passed
    /// observation names `display_map`, the map its frame was built under, when that map is not
    /// the plain identity; the identity leaves the record as it was, byte for byte.
    fn record_task_geometry(
        &self,
        phase: TaskGeometryPhase,
        trigger: Option<TaskGeometryRecheckTrigger>,
        original_failure: Option<TaskGeometryFailure>,
        result: &RuntimeHostResult<CaptureGeometryObservation>,
        display_map: Option<&actingcommand_display_adapter::DisplayMap>,
    ) -> Result<(TaskGeometryConclusion, PersistedEvent), RequestFailure> {
        if let Err(error) = result {
            // Preserve the original fatal/Unconfirmed boundary before attempting another fact.
            if error.projection().code == RuntimeErrorCode::LedgerFailure {
                return Err(RequestFailure::poison_without_terminal(error.clone()));
            }
            let settled = self
                .host
                .settle_unconfirmed_resources(error, Some(self.token.instance_id()), self.links())
                .map_err(|failure| {
                    RequestFailure::poison_without_terminal(
                        failure.with_related_failure("geometry_observation", error),
                    )
                })?;
            match settled {
                // Workflow #403: the instance is fenced; the run fails non-fatally.
                UnconfirmedResources::Fenced(fence) => {
                    return Err(RequestFailure::fence_without_terminal(fence));
                }
                UnconfirmedResources::Retained => {
                    return Err(RequestFailure::poison_without_terminal(error.clone()));
                }
                // ISO-2 (#419, ISO-M rows A03, E07): a read of the run's own producer that
                // failed fatally with its resources confirmed is recorded as the geometry
                // observation below and fails only the run; a `Global` failure poisons.
                UnconfirmedResources::Confirmed
                    if error.is_fatal()
                        && error.scope_at(Some(self.token.instance_id()))
                            == crate::FailureScope::Global =>
                {
                    return Err(RequestFailure::poison_without_terminal(error.clone()));
                }
                UnconfirmedResources::Confirmed => {}
            }
        }
        let conclusion = match result {
            Ok(observation) => TaskGeometryObservation::assess(
                self.geometry_frame.as_ref().ok_or_else(|| {
                    RequestFailure::poison_without_terminal(task_geometry_error(
                        HostCode::ContainedTaskGeometryFrameUnavailable,
                    ))
                })?,
                observation,
            ),
            Err(_) => TaskGeometryConclusion::Unavailable,
        };
        let display_map = display_map
            .filter(|map| {
                !map.is_plain_identity()
                    && matches!(
                        conclusion,
                        TaskGeometryConclusion::Pass | TaskGeometryConclusion::FixtureNotApplicable
                    )
            })
            .map(actingcommand_display_adapter::DisplayMap::record);
        let mut links = self.links();
        if let Some(frame) = self.last_frame_id {
            links = links.with_frame_id(frame);
        }
        // Failure finalization may record this observation after the execution deadline.
        // It deliberately does not pass through record_entry_fact / ensure_active.
        // REC-CONTENT (C5): the geometry is the device's report, so an observation the content
        // check refuses (insets that leave no safe area, an inconsistent source) is the run's
        // breach, nothing of it written.
        let event = self
            .append_run_record(
                (
                    if matches!(
                        conclusion,
                        TaskGeometryConclusion::Pass | TaskGeometryConclusion::FixtureNotApplicable
                    ) {
                        EventSeverity::Info
                    } else {
                        EventSeverity::Warning
                    },
                    EventSource::Runtime,
                    OriginModule::Runtime,
                ),
                links.clone(),
                TaskPayloadDraft::semantic(
                    TaskSemanticFact::GeometryObserved {
                        observation: Box::new(TaskGeometryObservation {
                            phase,
                            frame: self.geometry_frame.clone(),
                            observation: result.as_ref().ok().cloned(),
                            conclusion,
                            trigger,
                            original_failure,
                            unavailable: result.as_ref().err().map(task_geometry_failure_ref),
                            display_map,
                        }),
                    },
                    AuditInput::new(),
                ),
                HostLocation::ObserveTaskGeometry,
                None,
            )
            .map_err(|mut failure| {
                if is_run_breach(&failure) {
                    return failure;
                }
                if let Err(observation_error) = result {
                    failure.error = Box::new(
                        failure
                            .error
                            .as_ref()
                            .clone()
                            .with_related_failure("geometry_observation", observation_error),
                    );
                }
                failure
            })?;
        if let Err(error) = result {
            self.host
                .record_required_failure(error, &event, links)
                .map_err(|failure| {
                    RequestFailure::poison_without_terminal(
                        failure.with_related_failure("geometry_observation", error),
                    )
                })?;
        }
        Ok((conclusion, event))
    }

    /// Workflow #392 DA-4b-D (Alice's ruling 69 of 2026-10-26; `contracts/display-adapter.md`
    /// section 9): the declared safe area of a frame. Only a run whose game's display declaration
    /// measures the scale or the anchors on the safe area asks; a `screen` declaration, a run
    /// without one and a frame without its producer's geometry are never touched. The insets are
    /// stamped on the frame's own geometry (`safe_insets`), where the run's display map and the
    /// kernel's frame gate read them, so a change of them is the map's `insets_changed` rebuild
    /// (DA-2a's C2 path) from the next frame:
    ///
    /// - an instance that declares a device model (`instance.<id>.display_safe_area.model`, read
    ///   at every frame) takes the insets its declaration file gives the frame's display size and
    ///   rotation (Workflow #522 S5b: from a source that records no rotation, the file's one form
    ///   of that size), from the directory as last read (`display_safe_area.check_interval_ms`); a
    ///   broken directory, a model in two files or in none, or no form for the frame ends the run
    ///   before any input, `display_map_unresolved` with its `display_problem`;
    /// - an emulator that declares none needs no file: its insets are 0;
    /// - a handset that declares none keeps no insets, and DA-2a's check ends the run
    ///   `contained_task_geometry_unavailable` (`safe_area_unavailable`).
    ///
    /// The Runtime never reads the device's cutout and never guesses its model.
    fn declare_safe_area(&self, frame: &mut Frame) -> Result<(), RequestFailure> {
        let safe_area = actingcommand_contract::DisplayArea::SafeArea;
        if !self
            .display_layout
            .as_ref()
            .is_some_and(|layout| layout.scale.area == safe_area || layout.anchor_area == safe_area)
            && !self
                .display_calibration
                .as_ref()
                .is_some_and(|c| c.rule.anchor_area == safe_area)
        {
            return Ok(());
        }
        let (width, height) = (frame.width, frame.height);
        let CaptureGeometryObservation::Observed(geometry) = &mut frame.geometry else {
            return Ok(());
        };
        let failure = |error: RuntimeHostError| task_geometry_request_failure(error, None);
        let instance_id = self.token.instance_id();
        let settings = self
            .host
            .display_safe_area_settings(instance_id)
            .map_err(failure)?;
        let Some(model) = settings.model.as_deref() else {
            let handset = lock(
                &self.host.registered_instances,
                HostLocation::ReadPreparationInstance,
            )
            .map_err(failure)?
            .get(&instance_id)
            .and_then(RegisteredInstance::bound_adb_endpoint)
            .and_then(ResolvedAdbEndpoint::handset)
            .is_some();
            if !handset {
                geometry.safe_insets = Some(crate::display_safe_area::EMULATOR_INSETS);
            }
            return Ok(());
        };
        let rotation = match geometry.rotation {
            actingcommand_contract::CaptureRotationObservation::Observed { rotation, .. } => {
                Some(rotation)
            }
            actingcommand_contract::CaptureRotationObservation::NotProvidedBySource => None,
        };
        let now_ms = self.host.monotonic_ms().map_err(failure)?;
        let insets = lock(
            &self.host.display_safe_area,
            HostLocation::ObserveTaskGeometry,
        )
        .map_err(failure)?
        .insets(
            &settings.directory,
            now_ms,
            settings.check_interval_ms,
            model,
            geometry.logical_display_extent,
            rotation,
        );
        match insets {
            Ok(insets) => {
                geometry.safe_insets = Some(insets);
                Ok(())
            }
            Err(refusal) => Err(failure(safe_area_refusal(
                refusal,
                &settings.model_key,
                width,
                height,
            ))),
        }
    }

    fn retain_task_geometry(
        &mut self,
        frame: &Frame,
        frame_id: IssuedFrameId,
        session: CaptureGeometrySessionRef,
    ) -> Result<(), RequestFailure> {
        // Workflow #479 IOS-ENTRY: counted before anything of the frame is judged.
        self.frames_retained = self.frames_retained.saturating_add(1);
        #[cfg(test)]
        let width = if self
            .host
            .frame_extent_fault_for_test
            .swap(false, Ordering::AcqRel)
        {
            0
        } else {
            frame.width
        };
        #[cfg(not(test))]
        let width = frame.width;
        // Workflow #387 D1c-G: a frame without an extent ends this run only, with its code, as
        // the other task geometry failures do (class 5, so it counts toward direction ①); the
        // Runtime and the other instances go on.
        let extent = CaptureExtent::new(width, frame.height).ok_or_else(|| {
            task_geometry_request_failure(
                task_geometry_error(HostCode::ContainedTaskGeometryFrameExtentInvalid),
                None,
            )
        })?;
        self.geometry_frame = Some(TaskGeometryFrame {
            frame_id: *frame_id.transport(),
            extent,
            backend: frame.backend_name,
            captured_at: frame.captured_at,
            producer: frame.geometry.clone(),
        });
        if session.instance_id() != self.token.instance_id()
            || self
                .geometry_session
                .as_ref()
                .is_some_and(|original| !original.same_session(&session))
            || (frame.backend_name == CaptureBackendName::FixtureSimulation)
                != (self.execution_provenance == ExecutionBackendProvenance::FixtureSimulation)
        {
            return Err(task_geometry_request_failure(
                task_geometry_error(HostCode::ContainedTaskGeometryProducerBindingMismatch),
                None,
            ));
        }
        if self.geometry_session.is_none() {
            self.geometry_session = Some(session);
        }
        // Workflow #392 DA-2a (model 392 v1.2 §0.2 C2, §6.6, §7): the run's display map holds
        // while its frame's size and its producer's rotation, crop and insets hold. A frame that
        // changes any of them reads the display's geometry again, records the change (`changed`,
        // its trigger the first change of size, rotation or insets) and rebuilds the map; the run
        // goes on.
        let basis =
            actingcommand_display_adapter::DisplayObservation::of_frame(extent, &frame.geometry);
        let (phase, trigger) = match &self.geometry_basis {
            None => (TaskGeometryPhase::Initial, None),
            Some(current) if *current == basis => return Ok(()),
            Some(current) => (
                TaskGeometryPhase::Changed,
                Some(display_change(current, &basis)),
            ),
        };
        // Workflow #392 DA-A: no frame is refused for its aspect ratio, so every first frame
        // reads its display's geometry.
        let result = self.read_task_geometry(true);
        let map = self.display_base.map(|base| {
            actingcommand_display_adapter::DisplayMap::build(
                base,
                basis,
                self.display_layout
                    .as_ref()
                    .map(actingcommand_display_adapter::DisplayRule::from),
            )
        });
        let (conclusion, event) = self.record_task_geometry(
            phase,
            trigger,
            None,
            &result,
            map.as_ref().and_then(|map| map.as_ref().ok()),
        )?;
        match (conclusion, result) {
            (
                TaskGeometryConclusion::Pass | TaskGeometryConclusion::FixtureNotApplicable,
                Ok(value),
            ) => {
                // Workflow #392 DA-2a (model 392 v1.2 §4.5): a declaration that measures on the
                // safe area needs insets, which no capture backend reads before DA-4b.
                if matches!(
                    map,
                    Some(Err(
                        actingcommand_display_adapter::DisplayMapError::SafeAreaUnavailable
                    ))
                ) {
                    return Err(task_geometry_request_failure(
                        task_geometry_error(HostCode::ContainedTaskGeometryUnavailable)
                            .with_outcome_values(|outcome| {
                                outcome.display_problem(
                                    actingcommand_display_adapter::DisplayProblem::SafeAreaUnavailable,
                                )
                            }),
                        Some(&event),
                    ));
                }
                if conclusion == TaskGeometryConclusion::Pass {
                    self.host
                        .publish_display_facts(
                            self.token.instance_id(),
                            self.instance_alias,
                            extent,
                            &value,
                        )
                        .map_err(|error| task_geometry_request_failure(error, Some(&event)))?;
                }
                // Only a confirmed GlobalLedger commit opens the input prerequisite.
                self.geometry_current = Some((extent, value));
                self.geometry_basis = Some(basis);
                self.geometry_map = map.and_then(Result::ok);
                Ok(())
            }
            (_, Err(error)) => Err(task_geometry_request_failure(
                geometry_read_failure(error, self.token.instance_id()),
                Some(&event),
            )),
            (conclusion, Ok(_)) => Err(task_geometry_request_failure(
                task_geometry_conclusion_error(conclusion),
                Some(&event),
            )),
        }
    }

    /// The input prerequisite. Workflow #392 DA-3: its answer is the run's display map when that
    /// map maps the input (it is not the plain identity), `None` under the plain identity, whose
    /// input leaves as the kernel made it.
    fn require_task_geometry_for_input(
        &self,
    ) -> Result<Option<actingcommand_display_adapter::DisplayMap>, RequestFailure> {
        let failure = || {
            task_geometry_request_failure(
                task_geometry_error(HostCode::ContainedTaskGeometryInputPrerequisiteMissing),
                None,
            )
        };
        // Workflow #392 DA-2a (model 392 v1.2 §0.2 C2): the current geometry is the last one the
        // run's map was rebuilt on, so a frame of a changed size no longer fails here.
        let (current_extent, current_observation) =
            self.geometry_current.as_ref().ok_or_else(failure)?;
        let frame = self.geometry_frame.as_ref().ok_or_else(failure)?;
        let session = self.geometry_session.as_ref().ok_or_else(failure)?;
        if self.last_frame_id.map(|id| *id.transport()) != Some(frame.frame_id)
            || frame.extent != *current_extent
        {
            return Err(failure());
        }
        // Workflow #392 DA-3 (`contracts/display-adapter.md` section 10): the plain identity's
        // input leaves as the kernel made it (the one check DA-2a made here stays); any other map
        // maps the input once the prerequisite holds (`device_input`).
        let map = self.geometry_map.as_ref().ok_or_else(failure)?;
        let mapped = if map.is_plain_identity() {
            None
        } else {
            Some(*map)
        };
        let conclusion = TaskGeometryObservation::assess(frame, current_observation);
        if !matches!(
            (self.execution_provenance, conclusion),
            (
                ExecutionBackendProvenance::PhysicalDevice,
                TaskGeometryConclusion::Pass
            ) | (
                ExecutionBackendProvenance::FixtureSimulation,
                TaskGeometryConclusion::FixtureNotApplicable
            )
        ) {
            return Err(task_geometry_request_failure(
                task_geometry_conclusion_error(conclusion),
                None,
            ));
        }
        self.host
            .execution()?
            .validate_capture_geometry_session(session, self.geometry_deadline.ok_or_else(failure)?)
            .map_err(|error| {
                task_geometry_request_failure(
                    geometry_read_failure(
                        RuntimeHostError::execution(
                            HostLocation::ValidateTaskGeometryInput,
                            &error,
                        ),
                        self.token.instance_id(),
                    ),
                    None,
                )
            })?;
        Ok(mapped)
    }

    /// Workflow #392 DA-3 (`contracts/display-adapter.md` section 10; model 392 v1.2 §6): the
    /// run's input under `map`, a map that is not the plain identity, as it leaves for the
    /// device, at the one place every input of the run leaves (`input`). The input side sends
    /// under the maps the capture side admits, the identity and a pure scale; any other map is
    /// refused with the frame gate's token (`admit_input`). An input decided on a frame of
    /// another size than the one `map` was built for is `display_map_stale` and is not sent
    /// (`current_for`). Each point then goes to the nearest device pixel and must lie in the device
    /// frame and in the device box of the input box it was drawn in (the step's effect intent's
    /// sampling regions, `input_boxes`; Workflow #392 DA-NEAREST: a point of its box whose pixel
    /// falls outside goes to the device box's nearest pixel), else
    /// `contained_task_input_out_of_bounds`; lengths scale,
    /// durations do not. The effect intent keeps the input the package asked for, in base pixels;
    /// the input intent records what is sent, in device pixels. Workflow #392 DA-3b: under such a
    /// map, a scale, a vertical-brake drag is sent as a drag with a pause and a brake, its brake
    /// scaled; the effect intent keeps the package's kind and the input intent names the kind sent.
    fn device_input(
        &mut self,
        map: &actingcommand_display_adapter::DisplayMap,
        action: &InputAction,
        decided: Option<actingcommand_contract::InputFrameReference>,
    ) -> Result<InputAction, RequestFailure> {
        let (boxes, anchors) = self.input_boxes.take().unwrap_or_default();
        // Workflow #392 DA-5ab: the exit a Lab operation's input takes too. Workflow #522 S4c: each
        // box with the anchor its sampling region carries; none carries one, as before.
        map.send_input_anchored(
            action,
            &boxes,
            &anchors,
            decided.and_then(|frame| CaptureExtent::new(frame.width, frame.height)),
        )
        .map_err(input_send_failure)
    }

    fn recheck_task_geometry(
        &mut self,
        execution: &mut Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
    ) {
        if self.geometry_rechecked {
            return;
        }
        let (trigger, primary) = match execution {
            Err(ContainedTaskRunError::Task(error)) => {
                let trigger = match error.code().as_str() {
                    code if spelled(code, &[SharedCode::ContainedTaskRecognitionFailed.code()]) => {
                        TaskGeometryRecheckTrigger::RecognitionFailed
                    }
                    code if spelled(code, &[SharedCode::ContainedTaskPageUnknown.code()]) => {
                        TaskGeometryRecheckTrigger::PageUnknown
                    }
                    _ => return,
                };
                let mut primary = RuntimeHostError::relayed_request(
                    error.code().as_str(),
                    ContractLocation::RunContainedTask.as_str(),
                    RuntimeErrorCode::BackendOperationFailed,
                );
                if let Some(detail) = error.detail() {
                    primary = primary.with_native_detail(detail.to_owned());
                }
                (trigger, primary)
            }
            Err(ContainedTaskRunError::NonfatalOperation(failure))
                if !failure.poison_runtime
                    && !failure.error.is_fatal()
                    && spelled(
                        failure.error.code(),
                        &[
                            SharedCode::InputBackendOperationFailed.code(),
                            DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                        ],
                    ) =>
            {
                (
                    TaskGeometryRecheckTrigger::InputFailed,
                    failure.error.as_ref().clone(),
                )
            }
            // In particular, record/ledger errors and fatal exits authorize no new observation.
            _ => return,
        };
        self.geometry_rechecked = true;
        let result = self.read_task_geometry(false);
        if let Err(mut failure) = self.record_task_geometry(
            TaskGeometryPhase::Recheck,
            Some(trigger),
            Some(task_geometry_failure_ref(&primary)),
            &result,
            None,
        ) {
            // REC-CONTENT (C5; the coordinator's revision of 12-10, W4): a recheck whose
            // observation the content check refused, met after the run's kernel returned, is
            // dropped and told once; it does not take the place of the run's own failure, which
            // asked for the recheck: the run ends with that failure, its terminal's code and the
            // recovery it starts unchanged, as a failure diagnostic of the run that could not be
            // written is. A recheck follows a failure only, so no run that succeeded meets this. A
            // warning the ledger refused is that refusal, the Runtime's (U3).
            if is_run_breach(&failure) {
                if let Err(warning) = self.tell_breach(&failure.error) {
                    *execution = Err(ContainedTaskRunError::Boundary(warning));
                }
                return;
            }
            let observation_context = failure.error.lifecycle.as_ref();
            let mut preserved_primary = primary.clone();
            // A newly unconfirmed producer still belongs to the original close owner.
            // Keep that lifecycle boundary when retaining the execution error as primary.
            if observation_context.resource_quiescence == Some(ResourceQuiescence::Unconfirmed) {
                preserved_primary.lifecycle.resource_quiescence =
                    observation_context.resource_quiescence;
                preserved_primary.lifecycle.instance_id = observation_context.instance_id;
                preserved_primary = preserved_primary.with_related_causes(&failure.error);
            }
            failure.error = Box::new(
                if failure.error.projection().code == RuntimeErrorCode::LedgerFailure {
                    failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("prior_task", &primary)
                } else {
                    preserved_primary
                        .with_related_failure("geometry_recheck", &failure.error)
                        .into_fatal()
                },
            );
            *execution = Err(ContainedTaskRunError::Boundary(failure));
        }
    }

    fn record_geometry_triggered_recovery_failure(
        &self,
        package_label: String,
        role: Option<actingcommand_contract::TaskEntryRecoveryRole>,
        primary: &RuntimeHostError,
    ) -> Result<(), RequestFailure> {
        // Preserve the two original recovery failure facts after a classified failure,
        // even when the operation has consumed its last remaining execution budget.
        for fact in [
            TaskSemanticFact::EntryRecoveryFailed {
                package_label: Some(package_label),
                outcome: primary.outcome(),
                role,
            },
            TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::FailClosed,
                outcome: Some(primary.outcome()),
            },
        ] {
            self.append_task(
                EventSeverity::Warning,
                self.links(),
                TaskPayloadDraft::semantic(fact, AuditInput::new()),
                ContractLocation::RunContainedTask,
            )
            .map_err(|mut failure| {
                // REC-CONTENT (C4): a fact the content check refused is the run's breach, as it is.
                if is_run_breach(&failure) {
                    return failure;
                }
                failure.error = Box::new(
                    failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("prior_task", primary),
                );
                failure
            })?;
        }
        Ok(())
    }

    /// Workflow #336 L2b: the same facts for a prerequisite gate, one `EntryRecoveryFailed` per
    /// open prerequisite package (innermost first) and one `FailClosed`, written even when the
    /// operation consumed its last remaining execution budget.
    pub(super) fn record_geometry_triggered_prerequisite_failure(
        &self,
        open_packages: &[(String, actingcommand_contract::TaskEntryRecoveryRole)],
        primary: &RuntimeHostError,
    ) -> Result<(), RequestFailure> {
        let outcome = primary.outcome();
        for fact in open_packages
            .iter()
            .rev()
            .map(
                |(package_label, role)| TaskSemanticFact::EntryRecoveryFailed {
                    package_label: Some(package_label.clone()),
                    outcome: outcome.clone(),
                    role: Some(*role),
                },
            )
            .chain([TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::FailClosed,
                outcome: Some(outcome.clone()),
            }])
        {
            self.append_task(
                EventSeverity::Warning,
                self.links(),
                TaskPayloadDraft::semantic(fact, AuditInput::new()),
                ContractLocation::RunContainedTask,
            )
            .map_err(|mut failure| {
                // REC-CONTENT (C4): a fact the content check refused is the run's breach, as it is.
                if is_run_breach(&failure) {
                    return failure;
                }
                failure.error = Box::new(
                    failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("prior_task", primary),
                );
                failure
            })?;
        }
        Ok(())
    }

    fn record_initial_configuration(
        &mut self,
        request: &ContainedTaskRequest,
        prepared: &PreparedContainedTask,
    ) -> Result<(), RequestFailure> {
        let resolved = self
            .host
            .execution()?
            .resolve(self.instance_alias)
            .map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::execution(
                    HostLocation::ResolveContainedTaskConfiguration,
                    &error,
                ))
            })?;
        let observed_at = self
            .host
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        self.record_configuration(
            EffectiveConfigurationFacts::Initial {
                device: resolved.configuration().cloned(),
                timing: prepared.effective_timing(),
                request_timeout_ms: request.response_deadline_ms(),
                host_deadline_monotonic_ms: self.control.deadline(),
                observed_at_monotonic_ms: observed_at,
                host_remaining_ms: self.control.deadline().saturating_sub(observed_at),
                capture_observed: false,
                input_observed: false,
            },
            None,
            None,
            None,
        )
    }

    pub(super) fn record_configuration(
        &mut self,
        facts: EffectiveConfigurationFacts,
        frame_id: Option<IssuedFrameId>,
        action_id: Option<ActionId>,
        source_sequence: Option<u64>,
    ) -> Result<(), RequestFailure> {
        // Initial, at most one EntryRecovery per prerequisite package (three declared, Workflow
        // #336 L2b, and one return-home, L2c), Capture and Input; Workflow #373 NAV-6: and one
        // per distinct interrupt layer package.
        if self.configuration_records >= 7_u8.saturating_add(self.interrupt_configurations) {
            return Err(RequestFailure::poison_without_terminal(
                artifact_store_error(HostLocation::EffectiveConfigurationLimitExceeded),
            ));
        }
        let record = EffectiveConfigurationRecord {
            schema_version: EFFECTIVE_CONFIGURATION_SCHEMA.to_owned(),
            request_id: self.control.request_id,
            task_id: *self.task_id.transport(),
            run_id: *self.run_id.transport(),
            frame_id: frame_id.map(|id| *id.transport()),
            action_id,
            source_sequence,
            facts,
        };
        let bytes = serde_json::to_vec(&record).map_err(|_| {
            RequestFailure::poison_without_terminal(artifact_store_error(
                HostLocation::EncodeEffectiveConfiguration,
            ))
        })?;
        if bytes.len() as u64 > MAX_EFFECTIVE_CONFIGURATION_BYTES {
            return Err(RequestFailure::poison_without_terminal(
                artifact_store_error(HostLocation::EffectiveConfigurationSizeCheck),
            ));
        }
        let mut event_links = self
            .host
            .events
            .request_links(
                self.request,
                Some(self.token.instance_id()),
                Some(self.token.lease_id()),
                action_id,
            )
            .with_task_id(self.task_id)
            .with_run_id(self.run_id);
        let mut artifact_links = self.request.task_artifact_links(self.run_id);
        if let Some(frame_id) = frame_id {
            event_links = event_links.with_frame_id(frame_id);
            artifact_links = artifact_links.with_frame_id(frame_id);
        }
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.host.ledger,
            events: &self.host.events,
        };
        self.host
            .artifacts
            .put(
                ArtifactWriteRequest::new(
                    ArtifactKind::DiagnosticJson,
                    &bytes,
                    ArtifactWriteContext::new(
                        artifact_links,
                        event_links,
                        unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
                    ),
                    ArtifactIssuePolicy::new(
                        ArtifactProducer::ArtifactStore,
                        RetentionClass::DebugFull,
                        ArtifactRedactionState::NotRequired,
                    ),
                ),
                &mut sink,
            )
            .map_err(online_observation::observation_artifact_failure)?;
        self.configuration_records += 1;
        Ok(())
    }

    /// Workflow #384 D2-S3: the frame of the next confirmation to join, which must be the one
    /// captured at `captured_at`; the kernel joins confirmations in order.
    fn joined_adjustment_frame(
        &self,
        captured_at: SystemTime,
    ) -> Result<IssuedFrameId, RequestFailure> {
        match self
            .adjustment_confirmations
            .get(self.joined_adjustment_confirmations)
        {
            None => Err(resource_reading_breach(
                HostCode::ContainedTaskResourceReadingFrameMissing,
            )),
            Some((confirmed, _, _)) if *confirmed != captured_at => Err(resource_reading_breach(
                HostCode::ContainedTaskResourceReadingFrameMismatch,
            )),
            Some((_, frame_id, _)) => Ok(*frame_id),
        }
    }

    /// Workflow #384 D2-S3 (D2 model §3.6): once the run's last confirmation is joined, plans
    /// its adjustments from its readings, its adjustments and each adjusted key's current record
    /// (read under `fact_write_gate`), and writes each adjustment's outcome as a row of the
    /// task diagnostic on its confirmation frame.
    fn plan_resource_adjustments(&mut self) -> Result<(), RequestFailure> {
        let scope = FactScope::Instance {
            instance_id: self.instance_alias.to_owned(),
        };
        let keys = self
            .taken_adjustments
            .iter()
            .flatten()
            .map(|adjustment| adjustment.declaration.fact_key.clone())
            .collect::<BTreeSet<_>>();
        let mut pre_run = BTreeMap::new();
        for key in keys {
            if let Some((record, sequence, event_id)) = self
                .host
                .active_fact_revision(&scope, &key)
                .map_err(RequestFailure::poison_without_terminal)?
            {
                pre_run.insert(
                    key,
                    PreRunRecord {
                        record,
                        sequence,
                        event_id,
                    },
                );
            }
        }
        let now_unix_ms = self
            .host
            .clock
            .sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        let plan = {
            let frames = self
                .taken_resource_readings
                .iter()
                .map(|frame| {
                    Ok(ReadingFrameInput {
                        captured_at: frame.captured_at,
                        observed_at_unix_ms: reading_unix_ms(frame.captured_at)?,
                        readings: &frame.readings,
                    })
                })
                .collect::<Result<Vec<_>, RequestFailure>>()?;
            let confirmations = self
                .adjustment_confirmations
                .iter()
                .zip(&self.taken_adjustments)
                .map(|((captured_at, _, step_sequence), adjustments)| {
                    Ok(ConfirmationInput {
                        captured_at: *captured_at,
                        observed_at_unix_ms: reading_unix_ms(*captured_at)?,
                        step_sequence: *step_sequence,
                        adjustments,
                    })
                })
                .collect::<Result<Vec<_>, RequestFailure>>()?;
            crate::resource_adjustment::plan_resource_adjustments(
                self.instance_alias,
                &self.entry_task_label,
                now_unix_ms,
                &frames,
                &confirmations,
                &pre_run,
            )
        };
        for planned in plan.outcomes.clone() {
            let frame_id = self
                .adjustment_confirmations
                .get(planned.confirmation)
                .map(|(_, frame_id, _)| *frame_id)
                .ok_or_else(|| {
                    resource_reading_breach(HostCode::ContainedTaskResourceReadingFrameMissing)
                })?;
            let recorded =
                self.diagnostic_adjustment(frame_id, planned.target_id.as_deref(), planned.outcome);
            self.diagnostic_frame = None;
            recorded?;
        }
        self.adjustment_plan = Some(plan);
        Ok(())
    }

    /// Workflow #522 BOOK-RB: the id of the frame an operation was confirmed on, captured at
    /// `captured_at`: the frame captured last, or, where the page the step arrived on carries a mark
    /// whose `agreement` took more frames of it after the arrival's before the step finished, a frame
    /// handed to recognition since the run's last effect. `None` for any other: the confirmation is no
    /// frame's of this step.
    fn confirmed_frame(&self, captured_at: SystemTime) -> Option<IssuedFrameId> {
        if self.last_frame_captured_at == Some(captured_at) {
            return self.last_frame_id;
        }
        self.reading_frames
            .iter()
            .skip(self.reading_frames_before_effect)
            .find(|(handed_off, _)| *handed_off == captured_at)
            .map(|(_, frame_id)| *frame_id)
    }

    /// Workflow #384 D2-S2: the id of the next handed-off frame to join, which must be the one
    /// captured at `captured_at`; the kernel joins frames in hand-off order.
    fn joined_reading_frame(
        &self,
        captured_at: SystemTime,
    ) -> Result<IssuedFrameId, RequestFailure> {
        match self.reading_frames.get(self.joined_reading_frames) {
            None => Err(resource_reading_breach(
                HostCode::ContainedTaskResourceReadingFrameMissing,
            )),
            Some((handed_off, _)) if *handed_off != captured_at => Err(resource_reading_breach(
                HostCode::ContainedTaskResourceReadingFrameMismatch,
            )),
            Some((_, frame_id)) => Ok(*frame_id),
        }
    }

    pub(super) fn ensure_active(&self) -> Result<(), RequestFailure> {
        let Some(reason) = self.control.cancellation_reason(
            self.host
                .monotonic_ms()
                .map_err(RequestFailure::poison_without_terminal)?,
        ) else {
            return Ok(());
        };
        let (code, projection) = match reason {
            ContainedTaskCancellationReason::DeadlineExceeded => (
                RuntimeErrorCode::ContainedTaskDeadlineExceeded.code(),
                RuntimeErrorCode::ContainedTaskDeadlineExceeded,
            ),
            ContainedTaskCancellationReason::ClientRequested => (
                RuntimeErrorCode::ContainedTaskCancelled.code(),
                RuntimeErrorCode::ContainedTaskCancelled,
            ),
            ContainedTaskCancellationReason::PausedByOperator => (
                RuntimeErrorCode::ContainedTaskPaused.code(),
                RuntimeErrorCode::ContainedTaskPaused,
            ),
            // No control asks for a blackout stop or a performance yield before SR-4b and P-k /
            // P-h write them (register S2, P7): a run's control holding one is invalid state.
            // RUN-SCOPE (0.12.149): the host's state of this run alone, so a breach of the run.
            ContainedTaskCancellationReason::RecoveredAfterRestart
            | ContainedTaskCancellationReason::BlackoutStop
            | ContainedTaskCancellationReason::PerformanceYield => {
                return Err(run_breach(
                    HostCode::ContainedTaskCancellationStateInvalid,
                    HostLocation::CheckContainedTaskDeadline,
                ));
            }
        };
        Err(RequestFailure::request(
            RuntimeHostError::request(code, ContractLocation::RunContainedTask, projection),
            RuntimeReceiptState::Failed,
            None,
        ))
    }

    fn poll_capture_pressure(&mut self) -> Result<(), RequestFailure> {
        if !self
            .capture_evidence
            .pipeline
            .as_ref()
            .is_some_and(CapturePipeline::is_paused)
        {
            return Ok(());
        }
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.host.ledger,
            events: &self.host.events,
        };
        let context = ArtifactWriteContext::new(
            self.request.task_artifact_links(self.run_id),
            self.links(),
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
        );
        let mut frame_sink = online_observation::ObservationArtifactSink {
            ledger: &self.host.ledger,
            events: &self.host.events,
            verified: None,
            frame_retention: Some((
                self.host.owner_epoch,
                frame_retention::capture_pin_reason(self.request),
            )),
        };
        let mut publish = |store: &ArtifactStore, input: ArtifactWriteRequest<'_>| {
            frame_sink.publish_frame(store, input, None)
        };
        loop {
            self.ensure_active()?;
            self.host.ledger.check_writer_health().map_err(|error| {
                RequestFailure::poison_without_terminal(
                    RuntimeHostError::relayed_fatal(
                        error.code(),
                        error.operation(),
                        RuntimeErrorCode::LedgerFailure,
                    )
                    .with_native_detail(error.to_string()),
                )
            })?;
            let pipeline = self
                .capture_evidence
                .pipeline
                .as_mut()
                .expect("paused pipeline exists");
            pipeline
                .poll_pressure_with_publisher(&context, &mut sink, Some(&mut publish))
                .map_err(|error| {
                    let links = pipeline
                        .failure_context(&error)
                        .unwrap_or(&context)
                        .event_links()
                        .clone();
                    self.host.capture_material_failure(error, links)
                })?;
            if !pipeline.is_paused() || self.finalizing.is_some() {
                return Ok(());
            }
            // The original run deadline/cancellation bounds the pause before any capture effect.
            if self.control.deadline() == 0 || self.host.fatal.is_shutdown_requested() {
                return Err(RequestFailure::request(
                    RuntimeHostError::request(
                        HostCode::CapturePressurePauseStopped,
                        HostLocation::AdmitContainedTaskCapture,
                        RuntimeErrorCode::CaptureFailed,
                    )
                    .into_run_verdict(),
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn record_capture_recognition(
        &mut self,
        results: &actingcommand_page_detector::PageBatchResult,
    ) -> Result<(), RequestFailure> {
        let frame_id = self.last_frame_id.map(|id| *id.transport());
        let recognition_id = self.current_recognition_id.map(|id| *id.transport());
        let started = Instant::now();
        let budget_before = self.task_timing.budget_at(started);
        let result = (|| {
            let Some(index) = self.capture_evidence.last_frame_index else {
                return Ok(());
            };
            let state = match results {
                Ok(outcomes) => {
                    if let Some(error) = outcomes
                        .iter()
                        .find_map(|outcome| outcome.result.as_ref().err())
                    {
                        RecognitionState::Failed {
                            code: recognition_failure_code(error),
                        }
                    } else {
                        let mut matches = outcomes
                            .iter()
                            .filter_map(|outcome| outcome.result.as_ref().ok())
                            .filter(|evaluation| evaluation.matched);
                        let first = matches.next();
                        if matches.next().is_some() {
                            // No unique page relation is available to the frame cache.
                            return Ok(());
                        }
                        RecognitionState::from_matched_page(
                            first.map(|evaluation| evaluation.page_id.clone()),
                        )
                    }
                }
                Err(error) => RecognitionState::Failed {
                    code: recognition_failure_code(&error.cause),
                },
            };
            let mut sink = RuntimeArtifactEventSink {
                ledger: &self.host.ledger,
                events: &self.host.events,
            };
            if let Some(pipeline) = self.capture_evidence.pipeline.as_mut() {
                let mut frame_sink = online_observation::ObservationArtifactSink {
                    ledger: &self.host.ledger,
                    events: &self.host.events,
                    verified: None,
                    frame_retention: Some((
                        self.host.owner_epoch,
                        frame_retention::capture_pin_reason(self.request),
                    )),
                };
                let mut publish = |store: &ArtifactStore, input: ArtifactWriteRequest<'_>| {
                    frame_sink.publish_frame(store, input, None)
                };
                pipeline
                    .record_recognition_with_publisher(index, state, &mut sink, Some(&mut publish))
                    .map_err(|error| {
                        let context = pipeline
                            .failure_context(&error)
                            .or_else(|| pipeline.frame_context(index));
                        let Some(context) = context else {
                            return RequestFailure::poison_without_terminal(
                                RuntimeHostError::artifact(error).with_related_failure(
                                    "capture_frame_context",
                                    &RuntimeHostError::fatal(
                                        HostCode::ObservationFrameContextMissing,
                                        ContractLocation::RecordCaptureRecognition,
                                        RuntimeErrorCode::RuntimeHalted,
                                    ),
                                ),
                            );
                        };
                        self.host
                            .capture_material_failure(error, context.event_links().clone())
                    })?;
            }
            Ok(())
        })();
        let elapsed_us =
            actingcommand_execution_kernel::observe_instant_span(started, Instant::now());
        self.task_timing
            .capture_recognition(actingcommand_contract::TaskTimingSample {
                elapsed_us,
                budget_before,
                result: if result.is_ok() {
                    actingcommand_contract::TaskTimingResult::Ok
                } else {
                    actingcommand_contract::TaskTimingResult::Err
                },
                record_index: None,
                frame_id,
                recognition_id,
            });
        result
    }

    fn timing_identity(
        &self,
        boundary: actingcommand_contract::TaskTimingBoundary,
    ) -> task_timing::BoundaryIdentity {
        use actingcommand_contract::TaskTimingBoundary as Boundary;
        let before_capture = matches!(
            boundary,
            Boundary::Capture | Boundary::CapturePage | Boundary::CaptureActivePressure
        );
        let before_recognition = before_capture
            || matches!(
                boundary,
                Boundary::CaptureBackend
                    | Boundary::CaptureMaterial
                    | Boundary::CaptureCompletedRecord
                    | Boundary::RecognitionStartedRecord
            );
        task_timing::BoundaryIdentity {
            frame_id: (!before_capture)
                .then(|| self.last_frame_id.map(|id| *id.transport()))
                .flatten(),
            recognition_id: (!before_recognition)
                .then(|| self.current_recognition_id.map(|id| *id.transport()))
                .flatten(),
            step_index: self.diagnostic_step.as_ref().map(|step| step.index),
            action_id: if boundary == Boundary::Input {
                self.input_step_action_id
            } else {
                self.diagnostic_step.as_ref().map(|step| step.action_id)
            },
        }
    }

    const fn capture_origin(&self) -> (EventSource, OriginModule) {
        match self.execution_provenance {
            ExecutionBackendProvenance::PhysicalDevice => {
                (EventSource::Device, OriginModule::Capture)
            }
            ExecutionBackendProvenance::FixtureSimulation => {
                (EventSource::Lab, OriginModule::Actinglab)
            }
        }
    }

    pub(super) fn links(&self) -> EventLinksDraft {
        self.host
            .events
            .request_links(
                self.request,
                Some(self.token.instance_id()),
                Some(self.token.lease_id()),
                None,
            )
            .with_task_id(self.task_id)
            .with_run_id(self.run_id)
    }

    /// Workflow #308: the interpreter returns the run-ending capture error, not the failure of
    /// a `run_ending` select record, so that failure is recorded here as it happens: one
    /// `runtime.failed` lifecycle record (stage `runtime_lifecycle_selection_record`, the
    /// failure's own code and detail) linked to the run, before the run's terminal events and
    /// without touching the run's failure. When the ledger refuses that record as well, the
    /// failure is kept for the run to join to its own failure, which then poisons the runtime.
    fn record_unwritten_selection(&mut self, failure: &RequestFailure) {
        let error = failure
            .error
            .as_ref()
            .clone()
            .with_failure_stage(HostLocation::RuntimeLifecycleSelectionRecord);
        let unrecorded = self
            .host
            .append_lifecycle_failure(
                RuntimeLifecycleFailureStage::OperationCleanup,
                RuntimeLifecycleFailure::Host(&error),
                self.links(),
                None,
            )
            .err()
            .map(|ledger| {
                error
                    .clone()
                    .with_related_failure("selection_record_ledger", &ledger)
            });
        let poisoned = failure.poison_runtime.then_some(error);
        self.unwritten_selection_record = Some((poisoned, unrecorded));
    }

    /// A task fact of the run, written through the run's own exit ([`Self::append_run_record`]); a
    /// fact whose content the ledger's check refuses is a breach of the run at `location`.
    fn append_task(
        &self,
        severity: EventSeverity,
        links: EventLinksDraft,
        payload: TaskPayloadDraft,
        location: impl Into<Location>,
    ) -> Result<(), RequestFailure> {
        // RUN-SCOPE (P2): a run that met a breach records nothing more of its own.
        self.breach_gate()?;
        self.append_run_record(
            (severity, EventSource::Runtime, OriginModule::Runtime),
            links,
            payload,
            location,
            None,
        )
        .map(|_| ())
    }

    /// REC-CONTENT (the coordinator's ruling of 12-10, C1; `contracts/runtime-outcomes.md`, "A
    /// breach of one run's own account"): the run's one exit for a record of its own path. Under
    /// the fact write gate, as for every record, its draft is made and checked by the ledger's
    /// content check once ([`HostShared::draft_under_fact_gate`]). A draft the check refuses for
    /// what the record itself holds (`crate::events::record_content_refusal`) is a breach of the
    /// run ([`run_breach`], the check's own code at `location`): nothing is written, and the run
    /// ends failed with it. A draft not made (an identifier, the clock) or refused for what is not
    /// its content (`crate::events::NOT_RECORD_CONTENT`) is the Runtime's. A passed draft is
    /// written as it is, not checked again ([`HostShared::append_sanitized_under_fact_gate`]), the
    /// fact store synchronized and the pipeline told, as `HostShared::append_event_observed` does
    /// for every record: the same records, in the same order, with the same sequence numbers; a
    /// failure of the write (the ledger's own rules of a run among them) or of anything after it
    /// is the Runtime's, as before. `observation`, when given, observes each stage.
    fn append_run_record(
        &self,
        (severity, source, module): (EventSeverity, EventSource, OriginModule),
        links: EventLinksDraft,
        payload: impl Into<actingcommand_contract::EventPayloadDraft>,
        location: impl Into<Location>,
        mut observation: Option<&mut task_timing::AppendObservation>,
    ) -> Result<PersistedEvent, RequestFailure> {
        let gate = self
            .host
            .fact_write_gate_observed(observation.as_deref_mut())
            .map_err(RequestFailure::poison_without_terminal)?;
        let draft = self
            .host
            .draft_under_fact_gate(
                severity,
                source,
                module,
                EventActor::Runtime,
                links,
                (payload, observation.as_deref_mut()),
            )
            .map_err(
                |error| match crate::events::record_content_refusal(&error) {
                    Some(code) => refused_record_breach(&error, code, location),
                    None => RequestFailure::poison_without_terminal(error),
                },
            )?;
        let event = self
            .host
            .append_sanitized_under_fact_gate(draft, observation.as_deref_mut())
            .map_err(RequestFailure::poison_without_terminal)?;
        self.host
            .synchronize_after_append(gate, observation.as_deref_mut())
            .map_err(RequestFailure::poison_without_terminal)?;
        self.host
            .observe_appended(&event, observation)
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(event)
    }

    pub(super) fn record_entry_fact(&self, fact: TaskSemanticFact) -> Result<(), RequestFailure> {
        self.ensure_active()?;
        // REC-CONTENT (test 5), tests only: a route the run's navigation plans is recorded from an
        // empty page, which the ledger's content check refuses.
        #[cfg(test)]
        let fact = match fact {
            TaskSemanticFact::NavigationRoutePlanned { hops, .. }
                if self
                    .host
                    .route_refusal_for_test
                    .swap(false, Ordering::AcqRel) =>
            {
                TaskSemanticFact::NavigationRoutePlanned {
                    from_page: String::new(),
                    hops,
                }
            }
            fact => fact,
        };
        let severity = if matches!(
            &fact,
            TaskSemanticFact::EntryRecoveryFailed { .. }
                | TaskSemanticFact::EntryTargetDisposition {
                    disposition: TaskEntryTargetDisposition::FailClosed,
                    ..
                }
        ) {
            EventSeverity::Warning
        } else {
            EventSeverity::Info
        };
        // Workflow #490 ENTRY-A fix round 3 (ruling 6): what the run's failed lease end reads of its
        // entry, noted in memory once recorded.
        let checked = matches!(&fact, TaskSemanticFact::EntryRecoveryDecision { .. });
        let started = matches!(
            &fact,
            TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::Started,
                ..
            }
        );
        // REC-CONTENT (C4): the entry facts of the run's layers (navigation, standard packs,
        // prerequisite gates) take this exit too, so a fact the content check refuses is the run's
        // breach, which each layer hands on as its boundary failure.
        self.append_task(
            severity,
            self.links(),
            TaskPayloadDraft::semantic(fact, AuditInput::new()),
            ContractLocation::RunContainedTask,
        )?;
        self.control.note_entry_fact(checked, started);
        Ok(())
    }

    /// ACT-2 (Workflow #407, register §1.250): the seed of the run's next drawn gap, from the seed
    /// its action seeds come from and the number of the draw.
    fn action_gap_seed(&mut self) -> Result<u64, RequestFailure> {
        let run_seed = self.run_seed()?;
        let draw = self.action_gap_draws;
        self.action_gap_draws += 1;
        contained_task_sampling_seed(&("action_gap_v1/draw", run_seed, draw))
            .map_err(|_| sampling_seed_unencoded())
    }

    /// RUN-SCOPE (0.12.149): the run's own seed, which its preparation set; a run without one is a
    /// breach of the run ([`run_breach`], `contained_task_sampling_seed_missing`).
    fn run_seed(&self) -> Result<u64, RequestFailure> {
        require_contained_task_sampling_run_seed(self.sampling_run_seed).map_err(|_| {
            run_breach(
                HostCode::ContainedTaskSamplingSeedMissing,
                HostLocation::DeriveContainedTaskActionSeed,
            )
        })
    }

    fn absolute_step_index(&self, step_index: u32) -> Result<u32, RequestFailure> {
        self.layer_step_index(step_index).ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskStepIndexOverflow,
                ContractLocation::RunContainedTask,
            )
        })
    }

    fn offset_trace(
        &self,
        trace: ContainedTaskTrace,
    ) -> Result<ContainedTaskTrace, RequestFailure> {
        Ok(match trace {
            ContainedTaskTrace::StepStarted {
                step_index,
                operation_label,
                from_page,
                phase,
            } => ContainedTaskTrace::StepStarted {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                from_page,
                phase,
            },
            ContainedTaskTrace::SelectionEvaluated {
                step_index,
                operation_label,
                selection,
                run_ending,
            } => ContainedTaskTrace::SelectionEvaluated {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                selection,
                run_ending,
            },
            ContainedTaskTrace::EffectIntent {
                step_index,
                operation_label,
                action,
                sampling,
                guard,
            } => ContainedTaskTrace::EffectIntent {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                action,
                sampling,
                guard,
            },
            ContainedTaskTrace::EffectCompleted {
                step_index,
                operation_label,
            } => ContainedTaskTrace::EffectCompleted {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
            },
            ContainedTaskTrace::OperationCapped {
                step_index,
                operation_label,
                count,
                limit_count,
                outcome,
            } => ContainedTaskTrace::OperationCapped {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                count,
                limit_count,
                outcome,
            },
            ContainedTaskTrace::StepFinished {
                step_index,
                operation_label,
                page_label,
                phase,
            } => ContainedTaskTrace::StepFinished {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                page_label,
                phase,
            },
            ContainedTaskTrace::StabilityBaseline {
                step_index,
                operation_label,
                declaration,
            } => ContainedTaskTrace::StabilityBaseline {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                declaration,
            },
            ContainedTaskTrace::StabilityComparison {
                step_index,
                operation_label,
                declaration,
                result,
                prior_consecutive_unchanged,
                new_consecutive_unchanged,
                terminal_reason,
            } => ContainedTaskTrace::StabilityComparison {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                declaration,
                result,
                prior_consecutive_unchanged,
                new_consecutive_unchanged,
                terminal_reason,
            },
            ContainedTaskTrace::StabilityTerminal {
                step_index,
                operation_label,
                reason,
            } => ContainedTaskTrace::StabilityTerminal {
                step_index: self.absolute_step_index(step_index)?,
                operation_label,
                reason,
            },
            trace => trace,
        })
    }

    fn persist_post_admission_ocr_diagnostic(
        &self,
        frame_id: IssuedFrameId,
        bytes: &[u8],
        personal: bool,
        capacity_use: CapacityUse,
    ) -> Result<(), RequestFailure> {
        let event_links = self.links().with_frame_id(frame_id);
        let mut write_context = ArtifactWriteContext::new(
            self.request
                .task_artifact_links(self.run_id)
                .with_frame_id(frame_id),
            event_links,
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
        );
        if matches!(capacity_use, CapacityUse::Drain) {
            write_context = write_context.for_drain();
        }
        let mut sink = RuntimeArtifactEventSink {
            ledger: &self.host.ledger,
            events: &self.host.events,
        };
        self.host
            .artifacts
            .put(
                ArtifactWriteRequest::new(
                    ArtifactKind::DiagnosticJson,
                    bytes,
                    write_context,
                    ArtifactIssuePolicy::new(
                        ArtifactProducer::CapturePipeline,
                        RetentionClass::DebugFull,
                        if personal {
                            ArtifactRedactionState::Pending
                        } else {
                            ArtifactRedactionState::NotRequired
                        },
                    ),
                ),
                &mut sink,
            )
            .map(|_| ())
            .map_err(online_observation::observation_artifact_failure)
    }

    fn record_post_admission_ocr_failure(
        &self,
        failure_code: &'static str,
        detail: Option<&str>,
    ) -> Result<(), RequestFailure> {
        // RUN-SCOPE (0.12.149; P5 C3, B12): the run already fails with its own code here. A
        // detail over the bound and a failure diagnostic its run cannot name are breaches of the
        // run: no diagnostic is written, and the run keeps its own failure (the caller tells the
        // breach once, `RuntimeContainedTask::keep_breach`).
        let Some(detail) = bounded_post_admission_ocr_failure_detail(failure_code, detail)
            .map_err(run_breach_failure)?
        else {
            return Ok(());
        };
        let frame_id = self.last_frame_id.ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFailureFrameMissing,
                ContractLocation::RunContainedTask,
            )
        })?;
        let event_links = self.links();
        let request_id = event_links.request_id().copied().ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFailureRequestMissing,
                ContractLocation::RunContainedTask,
            )
        })?;
        let correlation_id = event_links.correlation_id().copied().ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFailureCorrelationMissing,
                ContractLocation::RunContainedTask,
            )
        })?;
        let diagnostic = RuntimeContainedTaskOcrFailureDiagnostic {
            schema_version: "actingcommand.runtime.post-admission-ocr-failure.v1",
            request_id,
            correlation_id,
            instance_id: self.token.instance_id(),
            lease_id: self.token.lease_id(),
            task_id: self.task_id.transport(),
            run_id: self.run_id.transport(),
            frame_id: frame_id.transport(),
            failure_code,
            detail,
            detail_utf8_bytes: detail.len(),
            detail_sha256: format!("{:x}", Sha256::digest(detail.as_bytes())),
        };
        let bytes = serde_json::to_vec(&diagnostic).map_err(|_| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFailureEvidenceEncodeFailed,
                ContractLocation::RunContainedTask,
            )
        })?;
        #[cfg(test)]
        if self
            .host
            .contained_task_ocr_failure_persistence_failures
            .swap(0, Ordering::AcqRel)
            == 1
        {
            return Err(RequestFailure::poison_without_terminal(
                artifact_store_error(
                    crate::codes::HostLocation::PersistContainedTaskPostAdmissionOcrFailure,
                ),
            ));
        }
        self.persist_post_admission_ocr_diagnostic(frame_id, &bytes, false, CapacityUse::Drain)
    }

    fn record_post_admission_ocr_observation(
        &mut self,
        frame_index: u32,
        observation: PostAdmissionOcrObservation,
    ) -> Result<(), RequestFailure> {
        let frame_id = self.last_frame_id.ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFrameMissing,
                ContractLocation::RunContainedTask,
            )
        })?;
        if !self.expects_post_admission_ocr
            || self.post_admission_ocr_comparison_recorded
            || frame_index != self.post_admission_ocr_observations
        {
            return Err(run_breach(
                HostCode::ContainedTaskPostAdmissionOcrStateInvalid,
                ContractLocation::RunContainedTask,
            ));
        }
        let frame_artifact = self
            .capture_evidence
            .frames
            .last()
            .filter(|frame| frame.artifact.frame_id() == Some(frame_id.transport()))
            .ok_or_else(|| {
                run_breach(
                    HostCode::ContainedTaskPostAdmissionOcrFrameArtifactMissing,
                    ContractLocation::RunContainedTask,
                )
            })?;
        let diagnostic = RuntimeContainedTaskOcrObservationDiagnostic {
            schema_version: "actingcommand.runtime.post-admission-ocr-observation.v1",
            task_id: self.task_id.transport(),
            run_id: self.run_id.transport(),
            frame_id: frame_id.transport(),
            frame_index,
            frame_artifact: &frame_artifact.artifact,
            observation: &observation,
        };
        let bytes = serde_json::to_vec(&diagnostic).map_err(|_| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrEvidenceEncodeFailed,
                ContractLocation::RunContainedTask,
            )
        })?;
        self.persist_post_admission_ocr_diagnostic(
            frame_id,
            &bytes,
            observation.contains_personal_fields(),
            CapacityUse::Business,
        )?;
        self.post_admission_ocr_observations = self
            .post_admission_ocr_observations
            .checked_add(1)
            .ok_or_else(|| {
                run_breach(
                    HostCode::ContainedTaskPostAdmissionOcrCountOverflow,
                    ContractLocation::RunContainedTask,
                )
            })?;
        Ok(())
    }

    fn record_post_admission_ocr_comparison<T: serde::Serialize>(
        &mut self,
        report: T,
        frames_collected: u32,
        outcome_key: &str,
        personal: bool,
    ) -> Result<(), RequestFailure> {
        let frame_id = self.last_frame_id.ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrFrameMissing,
                ContractLocation::RunContainedTask,
            )
        })?;
        if !self.expects_post_admission_ocr
            || self.post_admission_ocr_comparison_recorded
            || self.post_admission_ocr_observations == 0
            || frames_collected != self.post_admission_ocr_observations
            || outcome_key.trim().is_empty()
        {
            return Err(run_breach(
                HostCode::ContainedTaskPostAdmissionOcrComparisonInvalid,
                ContractLocation::RunContainedTask,
            ));
        }
        let diagnostic = RuntimeContainedTaskOcrComparisonDiagnostic {
            schema_version: "actingcommand.runtime.post-admission-ocr-comparison-envelope.v1",
            task_id: self.task_id.transport(),
            run_id: self.run_id.transport(),
            final_frame_id: frame_id.transport(),
            report: &report,
        };
        let bytes = serde_json::to_vec(&diagnostic).map_err(|_| {
            run_breach(
                HostCode::ContainedTaskPostAdmissionOcrEvidenceEncodeFailed,
                ContractLocation::RunContainedTask,
            )
        })?;
        self.persist_post_admission_ocr_diagnostic(
            frame_id,
            &bytes,
            personal,
            CapacityUse::Business,
        )?;
        self.post_admission_ocr_comparison_recorded = true;
        Ok(())
    }

    fn record_stability_baseline(
        &mut self,
        step_index: u32,
        operation_label: String,
        declaration: StabilityTerminationDeclaration,
    ) -> Result<(), RequestFailure> {
        if self.stability.is_some()
            || self.expected_stability_declaration.as_ref() != Some(&declaration)
            || step_index != self.step_index_offset
            || declaration.consecutive_unchanged_threshold == 0
            || declaration.consecutive_unchanged_threshold >= declaration.max_steps
            || declaration.region.width == 0
            || declaration.region.height == 0
            || declaration
                .region
                .x
                .checked_add(declaration.region.width)
                .is_none()
            || declaration
                .region
                .y
                .checked_add(declaration.region.height)
                .is_none()
        {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityBaselineInvalid,
            ));
        }
        contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
        let current_frame_id = self.last_frame_id.ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityFrameIdentityMissing)
        })?;
        self.stability = Some(RuntimeContainedTaskStability {
            declaration,
            previous_frame_id: current_frame_id,
            last_step_index: step_index,
            consecutive_unchanged: 0,
            pending_terminal: None,
            terminal_recorded: false,
        });
        Ok(())
    }

    fn record_stability_comparison(
        &mut self,
        comparison: RuntimeContainedTaskStabilityComparison,
    ) -> Result<(), RequestFailure> {
        let RuntimeContainedTaskStabilityComparison {
            step_index,
            operation_label,
            declaration,
            result,
            prior_consecutive_unchanged,
            new_consecutive_unchanged,
            terminal_reason,
        } = comparison;
        let action_id =
            contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
        let state = self.stability.as_ref().ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityBaselineMissing)
        })?;
        let current_frame_id =
            contained_task_stability_current_frame(state.previous_frame_id, self.last_frame_id)?;
        let expected_step_index = state.last_step_index.checked_add(1).ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityStepOverflow)
        })?;
        if state.terminal_recorded
            || state.pending_terminal.is_some()
            || state.declaration != declaration
            || step_index != expected_step_index
            || prior_consecutive_unchanged != state.consecutive_unchanged
        {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityComparisonInvalid,
            ));
        }
        let expected_count = match result {
            StabilityComparisonResult::Changed => 0,
            StabilityComparisonResult::Unchanged => {
                prior_consecutive_unchanged.checked_add(1).ok_or_else(|| {
                    contained_task_stability_failure(HostCode::ContainedTaskStabilityCountOverflow)
                })?
            }
        };
        if new_consecutive_unchanged != expected_count
            || new_consecutive_unchanged > declaration.consecutive_unchanged_threshold
        {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityCountInvalid,
            ));
        }
        let completed_steps = step_index
            .checked_sub(self.step_index_offset)
            .and_then(|relative| relative.checked_add(1))
            .ok_or_else(|| {
                contained_task_stability_failure(HostCode::ContainedTaskStabilityStepOverflow)
            })?;
        if completed_steps > declaration.max_steps {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityStepInvalid,
            ));
        }
        let expected_terminal_reason =
            if new_consecutive_unchanged == declaration.consecutive_unchanged_threshold {
                Some(StabilityTerminalReason::ConsecutiveUnchangedThresholdReached)
            } else if completed_steps == declaration.max_steps {
                Some(StabilityTerminalReason::MaxStepsReached)
            } else {
                None
            };
        if terminal_reason != expected_terminal_reason {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityTerminalReasonInvalid,
            ));
        }

        let diagnostic = RuntimeContainedTaskStabilityDiagnostic {
            schema_version: "actingcommand.runtime.contained-task-stability-comparison.v1",
            task_id: self.task_id.transport(),
            run_id: self.run_id.transport(),
            action_id: action_id.transport(),
            step_index,
            operation_label: &operation_label,
            previous_frame_id: state.previous_frame_id.transport(),
            current_frame_id: current_frame_id.transport(),
            region: &declaration.region,
            comparison_mode: declaration.comparison.mode,
            comparison_parameters: &declaration.comparison.parameters,
            result,
            prior_consecutive_unchanged,
            new_consecutive_unchanged,
            consecutive_unchanged_threshold: declaration.consecutive_unchanged_threshold,
            max_steps: declaration.max_steps,
            terminal_reason,
        };
        let bytes = serde_json::to_vec(&diagnostic).map_err(|_| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityEvidenceEncodeFailed)
        })?;
        let event_links = self
            .links()
            .with_frame_id(current_frame_id)
            .with_action_id(action_id);
        let mut write_context = ArtifactWriteContext::new(
            self.request
                .task_artifact_links(self.run_id)
                .with_frame_id(current_frame_id),
            event_links,
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
        );
        if terminal_reason.is_some() {
            write_context = write_context.for_drain();
        }
        #[cfg(test)]
        let persistence_failure = self
            .host
            .contained_task_stability_persistence_failures
            .swap(0, Ordering::AcqRel);
        #[cfg(test)]
        if persistence_failure == 1 {
            return Err(RequestFailure::poison_without_terminal(
                artifact_store_error(crate::codes::test_spellings::TestLocation::PersistContainedTaskStabilityComparison),
            ));
        }
        let write_request = ArtifactWriteRequest::new(
            ArtifactKind::DiagnosticJson,
            &bytes,
            write_context,
            ArtifactIssuePolicy::new(
                ArtifactProducer::CapturePipeline,
                RetentionClass::DebugFull,
                ArtifactRedactionState::NotRequired,
            ),
        );
        #[cfg(test)]
        let stored = if persistence_failure == 2 {
            let mut sink = FailingContainedTaskStabilityEventSink;
            self.host.artifacts.put(write_request, &mut sink)
        } else {
            let mut sink = RuntimeArtifactEventSink {
                ledger: &self.host.ledger,
                events: &self.host.events,
            };
            self.host.artifacts.put(write_request, &mut sink)
        };
        #[cfg(not(test))]
        let stored = {
            let mut sink = RuntimeArtifactEventSink {
                ledger: &self.host.ledger,
                events: &self.host.events,
            };
            self.host.artifacts.put(write_request, &mut sink)
        };
        stored.map_err(online_observation::observation_artifact_failure)?;

        let state = self.stability.as_mut().ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityStateMissing)
        })?;
        state.previous_frame_id = current_frame_id;
        state.last_step_index = step_index;
        state.consecutive_unchanged = new_consecutive_unchanged;
        state.pending_terminal =
            terminal_reason.map(|reason| RuntimeContainedTaskStabilityTerminal {
                step_index,
                operation_label,
                reason,
            });
        Ok(())
    }

    fn record_stability_terminal(
        &mut self,
        step_index: u32,
        operation_label: String,
        reason: StabilityTerminalReason,
    ) -> Result<(), RequestFailure> {
        let state = self.stability.as_mut().ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityBaselineMissing)
        })?;
        let pending = state.pending_terminal.as_ref().ok_or_else(|| {
            contained_task_stability_failure(HostCode::ContainedTaskStabilityTerminalMissing)
        })?;
        if state.terminal_recorded
            || pending.step_index != step_index
            || pending.operation_label != operation_label
            || pending.reason != reason
        {
            return Err(contained_task_stability_failure(
                HostCode::ContainedTaskStabilityTerminalMismatch,
            ));
        }
        state.pending_terminal = None;
        state.terminal_recorded = true;
        Ok(())
    }
}

fn bounded_post_admission_ocr_failure_detail<'a>(
    failure_code: &str,
    detail: Option<&'a str>,
) -> RuntimeHostResult<Option<&'a str>> {
    if failure_code != CONTAINED_TASK_POST_ADMISSION_OCR_FAILED {
        return Ok(None);
    }
    let Some(detail) = detail else {
        return Ok(None);
    };
    // RUN-SCOPE (0.12.149; P5 C3): a detail over the bound is a breach of the run whose failure
    // it details, which already fails: its diagnostic is not written (the code stays on the run's
    // terminal, the detail is dropped), and the run ends with its own failure.
    if detail.len() > MAX_CONTAINED_TASK_OCR_FAILURE_DETAIL_BYTES {
        return Err(RuntimeHostError::request(
            HostCode::ContainedTaskPostAdmissionOcrFailureDetailTooLarge,
            HostLocation::PersistContainedTaskPostAdmissionOcrFailure,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .into_run_breach());
    }
    Ok(Some(detail))
}

#[cfg(test)]
#[test]
fn post_admission_ocr_failure_detail_gate_is_exact_and_bounded() {
    assert_eq!(
        bounded_post_admission_ocr_failure_detail("another_task_error", Some("detail"))
            .expect("different error is ignored"),
        None
    );
    assert_eq!(
        bounded_post_admission_ocr_failure_detail(CONTAINED_TASK_POST_ADMISSION_OCR_FAILED, None,)
            .expect("missing detail is ignored"),
        None
    );
    assert_eq!(
        bounded_post_admission_ocr_failure_detail(
            CONTAINED_TASK_POST_ADMISSION_OCR_FAILED,
            Some("complete detail"),
        )
        .expect("bounded detail"),
        Some("complete detail")
    );

    let oversized = "x".repeat(MAX_CONTAINED_TASK_OCR_FAILURE_DETAIL_BYTES + 1);
    let error = bounded_post_admission_ocr_failure_detail(
        CONTAINED_TASK_POST_ADMISSION_OCR_FAILED,
        Some(&oversized),
    )
    .expect_err("oversized detail must fail closed");
    assert_eq!(
        error.code(),
        "contained_task_post_admission_ocr_failure_detail_too_large"
    );
    // RUN-SCOPE (0.12.149; P5 C3): a breach of the run, not the Runtime's fatal.
    assert!(!error.is_fatal());
    assert!(error.is_run_breach());
}

/// RUN-SCOPE (0.12.149): the run's stability records out of order, a breach of the run
/// ([`run_breach`]).
fn contained_task_stability_failure(code: impl Into<Code>) -> RequestFailure {
    run_breach(code, HostLocation::RecordContainedTaskStability)
}

fn contained_task_stability_current_frame(
    previous_frame_id: IssuedFrameId,
    current_frame_id: Option<IssuedFrameId>,
) -> Result<IssuedFrameId, RequestFailure> {
    let current_frame_id = current_frame_id.ok_or_else(|| {
        contained_task_stability_failure(HostCode::ContainedTaskStabilityFrameIdentityMissing)
    })?;
    if current_frame_id == previous_frame_id {
        return Err(contained_task_stability_failure(
            HostCode::ContainedTaskStabilityFrameIdentityReused,
        ));
    }
    Ok(current_frame_id)
}

#[cfg(test)]
#[test]
fn contained_task_stability_frame_identity_failures_are_typed_and_closed() {
    let identifiers = actingcommand_contract::IdentifierIssuer::new().expect("identifier issuer");
    let previous = identifiers.mint_frame_id().expect("previous frame");

    for (current, expected_code) in [
        (None, "contained_task_stability_frame_identity_missing"),
        (
            Some(previous),
            "contained_task_stability_frame_identity_reused",
        ),
    ] {
        let failure = contained_task_stability_current_frame(previous, current)
            .expect_err("invalid formal frame binding must fail closed");
        // RUN-SCOPE (0.12.149): a breach of the run, which poisons nothing.
        assert!(!failure.poison_runtime);
        assert!(is_run_breach(&failure));
        assert_eq!(failure.error.code(), expected_code);
    }
}

impl ContainedTaskRuntime for RuntimeContainedTask<'_> {
    type Error = RequestFailure;

    /// Workflow #392 DA-2a: the declaration the run's preparation read.
    fn display_layout(&self) -> Option<&actingcommand_contract::StandardPackDisplayLayout> {
        self.display_layout.as_ref()
    }

    /// Test plan E-3 (EXEC-I3, test plan §3.10): every timer of the kernel reads the Runtime
    /// clock (`RuntimeHostConfig::with_runtime_clock`). A failed read is kept and ends the run
    /// at its next capture, input or record; until then the kernel sees the clock's origin.
    fn monotonic_now(&mut self) -> Instant {
        match self.host.kernel_instant() {
            Ok(now) => now,
            Err(error) => {
                if self.kernel_clock_failure.is_none() {
                    self.kernel_clock_failure = Some(error);
                }
                self.host.clock_origin_instant
            }
        }
    }

    /// Test plan E-3: every wait of the kernel is the Runtime clock's (`RuntimeClock::pause`).
    ///
    /// #385 P-k2 (register §1.108 PK2-4; PERF v1.4.2 §5.3, §5.6): once the run had a factor
    /// segment above 1000, every wait the kernel asks for (post-input and retry delays, capture,
    /// arrival and confirmation waits, sampling intervals and resamples, the pre-input wait,
    /// extra rounds, entry and `linear_steps` waits) ends no later than the run's host deadline
    /// ([`Self::wait_within_host_deadline`]). The run's next check then ends it
    /// `contained_task_deadline_exceeded` while its lease still holds: the lease lasts the
    /// heartbeat reserve past that deadline and is not renewed while the run runs, direct,
    /// scheduled and host package runs alike, so a stretched wait that outlasted it let the lease
    /// sweep take the lease before the terminal was written (`lease_mismatch`, fatal). A run whose
    /// every factor was 1000 waits exactly as before and reads no clock for it.
    fn pause(&mut self, duration: Duration) {
        let duration = if self.pacing.reduction.is_some() {
            self.wait_within_host_deadline(duration)
        } else {
            duration
        };
        self.host.kernel_pause(duration);
    }

    /// Workflow #386 SR-1 (scheduling model §2.2): the Runtime samples.
    fn sampling_supported(&self) -> bool {
        true
    }

    /// Workflow #386 SR-1: a cancellation (deadline, client, operator pause) under its own code;
    /// a run never loses its permission while it holds its lease (scheduling model §2.2).
    fn candidate_sampling_checkpoint(&mut self) -> Result<(), Self::Error> {
        self.within_run(|run| run.ensure_active())
    }

    /// Workflow #386 SR-1 (scheduling model §2.1 item 4): the configured base of observe-only
    /// retries (`scheduling.recognition.sample_timeout_retries`), read at each step, plus the
    /// pacing curve's extra retries of the step's stage (#385 P-k, PERF v1.4.2 §5.4 item 2).
    ///
    /// #385 P-k (PERF v1.4.2 §5.6 item 2, Tk-10): and the factor in effect for the run's
    /// instance (`performance.pacing.mode`; 1000 under `observe`). The answer starts the run's
    /// next factor segment, which its budget time and settlement read. With it (§5.2, §5.4): the
    /// extra wait rounds in effect (0 under `observe`) and the pre-input wait
    /// `pre_input_wait_base_ms × (f − 1000) / 1000`, whose base is read only for a factor above
    /// 1000.
    ///
    /// PERF-B1 (Workflow #407 B1): and the `execution.capture` keys in effect, the ceiling of a
    /// declared capture interval, the back-off of the step's waits for a page and (STILL-1) their
    /// still limit.
    ///
    /// ACT-1 (Workflow #407, register §1.250): and the settled path, under the instance's
    /// `execution.action_gap` keys in effect at a stage up to `settled_max_stage`.
    ///
    /// LOAD-3 (Workflow #407, register §1.260): and the instance's `execution.loading.mode` in
    /// effect.
    ///
    /// SCAN-MEASURED: and `execution.scan.measured_margin_milli` in effect.
    fn step_pacing(&mut self) -> Result<StepPacing, Self::Error> {
        self.breach_gate()?;
        let retries = self
            .host
            .sample_timeout_retries()
            .map_err(RequestFailure::poison_without_terminal)?;
        let effective = self
            .host
            .effective_pacing(self.instance_alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        let pre_input_wait_base_ms =
            if effective.factor_milli > actingcommand_contract::MIN_PACING_FACTOR_MILLI {
                self.host
                    .pre_input_wait_base_ms()
                    .map_err(RequestFailure::poison_without_terminal)?
            } else {
                0
            };
        // PERF-B1 (Workflow #407 B1): the `execution.capture` keys in effect, with the step.
        // STILL-1: the still limit is the run's instance's.
        let capture_cadence = self
            .host
            .capture_cadence(self.instance_alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        let now = self
            .pacing
            .reads_clock(effective.factor_milli)
            .then(|| self.monotonic_now());
        self.pacing.hand(effective.factor_milli, now);
        let action_gap = self
            .host
            .action_gap(self.instance_alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        let stage = if action_gap.mode == actingcommand_runtime_config::ActionGapMode::Settled {
            self.host
                .effective_pacing_stage(self.instance_alias)
                .map_err(RequestFailure::poison_without_terminal)?
        } else {
            actingcommand_contract::PerformancePacingStage::S0
        };
        // LOAD-3: the loading mode is the run's instance's.
        let loading = self
            .host
            .loading_mode(self.instance_alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        // SCAN-MEASURED: the margin a select's scan takes its later viewports' need at.
        let scan_margin_milli = self
            .host
            .scan_measured_margin_milli()
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(crate::performance::apply_settled_path(
            effective
                .step_pacing(retries, pre_input_wait_base_ms)
                .with_capture_cadence(capture_cadence),
            &action_gap,
            stage,
        )
        .with_loading(loading)
        .with_scan_margin_milli(scan_margin_milli))
    }

    /// ACT-2 (Workflow #407, register §1.250): the step's gap under the instance's keys in effect.
    /// A drawn one comes from the run's seed and the number of the draw, and goes to the run's
    /// diagnostics; the kernel asks once per step.
    fn step_action_gap(&mut self) -> Result<std::time::Duration, Self::Error> {
        self.within_run(|run| {
            let action_gap = run
                .host
                .action_gap(run.instance_alias)
                .map_err(RequestFailure::poison_without_terminal)?;
            let seed = if action_gap.draws() {
                run.action_gap_seed()?
            } else {
                0
            };
            let gap_ms = action_gap.gap_ms(seed);
            if action_gap.draws() {
                run.diagnostic_action_gap(crate::performance::action_gap_drawn(gap_ms))?;
            }
            Ok(std::time::Duration::from_millis(gap_ms))
        })
    }

    /// ACT-1 (§1.6): the Runtime's holds.
    fn settled_path_held(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<bool, Self::Error> {
        self.breach_gate()?;
        let now = self.monotonic_now();
        self.host
            .settled_path_held(package_id, operation_label, now)
            .map_err(RequestFailure::poison_without_terminal)
    }

    /// ACT-1 (§1.6): the operation is held for `fallback_hold_ms`, and the run's diagnostics say
    /// so.
    fn settled_path_fell_back(
        &mut self,
        package_id: &str,
        operation_label: &str,
    ) -> Result<(), Self::Error> {
        self.breach_gate()?;
        let action_gap = self
            .host
            .action_gap(self.instance_alias)
            .map_err(RequestFailure::poison_without_terminal)?;
        let now = self.monotonic_now();
        self.host
            .hold_settled_path(
                package_id,
                operation_label,
                now,
                std::time::Duration::from_millis(action_gap.fallback_hold_ms),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        self.diagnostic_action_gap(crate::performance::action_gap_fell_back(
            package_id,
            operation_label,
        ))
    }

    /// #385 P-k (PERF v1.4.2 §5.4 item 1, register P5): a wait of the run started one more
    /// round; it counts for the step in progress in the run's task timing evidence.
    fn observe_extra_wait_round(&mut self) {
        self.task_timing.extra_wait_round();
    }

    /// Workflow #357 DB-2 (TB7): the table the run's preparation or a layer's admission bound.
    fn standard_pack_table(
        &mut self,
        path: &str,
    ) -> Option<Arc<actingcommand_execution_kernel::LoadedTable>> {
        self.tables.table(path)
    }

    /// Workflow #373 NAV-6: the run's shared interrupt pages (`host/standard_pack.rs`).
    fn shared_interrupt(
        &mut self,
        frame: actingcommand_execution_kernel::SharedInterruptFrame<'_>,
    ) -> Result<
        actingcommand_execution_kernel::SharedInterruptVerdict,
        ContainedTaskRunError<Self::Error>,
    > {
        self.within_run_kernel(|run| run.offered_shared_interrupt(frame))
    }

    /// Workflow #463 U1, fix round 2 (rule 3): the run's shared interrupt pages recognised on
    /// `frame`, none handled (`host/standard_pack.rs`); Workflow #463 INT-1, fix round 1: or the
    /// end of the run the one page shown gives where its entry names no handler.
    fn shared_interrupt_shown(
        &mut self,
        frame: actingcommand_execution_kernel::SharedInterruptFrame<'_>,
    ) -> Result<
        actingcommand_execution_kernel::SharedInterruptShown<Self::Error>,
        ContainedTaskRunError<Self::Error>,
    > {
        self.within_run_kernel(|run| run.shown_shared_interrupt(frame))
    }

    /// Workflow #463 U1, fix round 2 (rule 5): a startup package's or a ladder rung's run.
    fn host_started_run(&self) -> bool {
        self.control.is_host_package()
    }

    /// Workflow #463 U1b: what the run's scheduled path noted of its pair's break-in.
    fn unrecorded_screen_end(&self) -> actingcommand_execution_kernel::UnrecordedScreenEnd {
        self.control.unrecorded_screen_end()
    }

    /// Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): whether the policy
    /// dispatched the run, as its scheduled path noted before it executed; a direct run, a Lab run
    /// and a trial are none.
    fn policy_dispatch(&self) -> bool {
        self.control.policy_dispatch()
    }

    /// Workflow #506 S1: a loop's end, a row of the task diagnostic on the frame captured last.
    fn record_loop_exit(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.within_run(|run| run.diagnostic_loop_exit(outcome))
    }

    /// Workflow #506 S2, fix round 1 (ruling 2): what a loop's round judged by, a row of the task
    /// diagnostic on the frame captured last, the one the readings were judged on, written as a
    /// loop's end is and at once.
    fn record_loop_round(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.within_run(|run| run.diagnostic_loop_round(outcome))
    }

    /// LINEAR-AGAIN: a round of `again` that did not take, a row of the task diagnostic on the
    /// frame captured last, the one the block's page passed on.
    fn record_again_round(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        // Workflow #522 BOOK-B4b-4a: no layer goes again, so the round is the run's own.
        self.control.run_book().note_went_again();
        self.within_run(|run| run.diagnostic_again_round(outcome))
    }

    /// Workflow #482 K1-S1: what a select step that passes over passed over, a row of the task
    /// diagnostic on the frame captured last, written once its decision is recorded.
    fn record_select_passed_over(&mut self, outcome: Outcome) -> Result<(), Self::Error> {
        self.within_run(|run| run.diagnostic_select_passed_over(outcome))
    }

    /// Workflow #482 6b: the list the step (READ-LOUD: or a field list) recorded last whole and
    /// this host did not keep, its record being over the observation's bytes
    /// (`list_bytes_exceeded`, whose warning row is already written).
    fn list_reading_unkept(&mut self) -> Option<ListReadingMiss> {
        self.unkept_list.take()
    }

    /// Workflow #463 U1, fix round 2 (rule 6): the Runtime-clock time left before the earlier of
    /// the run's host deadline and the end of its admitted runtime budget (a scheduled run's,
    /// `ContainedRunControl::runtime_budget_end`); none for a run with neither. A failed clock
    /// read is kept, as the kernel's own reads keep theirs, and leaves no time. Fix round 3 (item
    /// 4): a scheduled run whose budget's end could not be read has no time left to compare, so
    /// none is left: its closing decision is not made.
    fn run_time_left(&mut self) -> Option<std::time::Duration> {
        let budget_end = match self.control.runtime_budget_end() {
            Some(RuntimeBudgetEnd::Unread) => return Some(std::time::Duration::ZERO),
            Some(RuntimeBudgetEnd::At(end_monotonic_ms)) => end_monotonic_ms,
            None => 0,
        };
        let end = [self.control.deadline(), budget_end]
            .into_iter()
            .filter(|end| *end != 0)
            .min()?;
        match self.host.monotonic_ms() {
            Ok(now_ms) => Some(std::time::Duration::from_millis(end.saturating_sub(now_ms))),
            Err(error) => {
                if self.kernel_clock_failure.is_none() {
                    self.kernel_clock_failure = Some(error);
                }
                Some(std::time::Duration::ZERO)
            }
        }
    }

    /// Workflow #463 U1, fix round 3 (item 3): a failure that poisons the Runtime (a record that
    /// cannot be written, a clock or identifier read the Runtime's own bookkeeping needs) is the
    /// one error a linear step's closing decision passes on; a capture, recognition or device
    /// failure that does not poison it ends the decision with no classification. RUN-SCOPE
    /// (0.12.149): so is a breach of the run's own account, which ends the run wherever it is met.
    fn is_bookkeeping_failure(error: &Self::Error) -> bool {
        error.poison_runtime || is_run_breach(error)
    }

    fn record_candidate_evaluation(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::TargetEvaluation,
        >,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            run.task_timing.record_evaluation(timing, None, None);
            // Workflow #411 B1: a value test's agreement frame is an `agreement_sample`.
            run.diagnostic_guard(
                Some(target_id),
                Some(result),
                ContainedTaskGuardEvaluation::of_sample(result),
            )?;
            run.ensure_active()
        })
    }

    /// Workflow #503 LIST-B: a layout pool's template evaluations on one projection, one
    /// evaluation of the run's timing with their time together; no diagnostic row.
    fn record_candidate_pool(
        &mut self,
        _feature: &str,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            run.task_timing.record_evaluation(timing, None, None);
            run.ensure_active()
        })
    }

    /// ACT-4 (Workflow #407, register §1.254): a final-state target's evaluation, on the frame it
    /// judges, which is the last captured: its time is one of that frame's evaluations, its row a
    /// guard row of the phase `expect_after`.
    fn record_expected_target(
        &mut self,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::TargetEvaluation,
        >,
        timing: ContainedTaskEvaluationTiming,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            run.task_timing.record_evaluation(
                timing,
                run.last_frame_id.map(|id| *id.transport()),
                None,
            );
            run.diagnostic_guard(
                Some(target_id),
                Some(result),
                ContainedTaskGuardEvaluation::ExpectAfter,
            )
        })
    }

    fn update_run_progress(&mut self, executed_steps: u32) {
        // Workflow #373 NAV-6: beside the steps of the interrupt layers that ran.
        let shift = if self.interrupt_layer {
            0
        } else {
            self.step_shift
        };
        self.executed_steps = self
            .step_index_offset
            .checked_add(executed_steps)
            .and_then(|steps| steps.checked_add(shift));
    }

    fn observe_task_timing(&mut self, context: ContainedTaskTimingContext) {
        self.task_timing.begin_execution(context);
    }

    fn task_boundary_identity(
        &self,
        boundary: TaskTimingBoundary,
    ) -> task_timing::BoundaryIdentity {
        self.timing_identity(boundary)
    }

    fn observe_task_boundary(
        &mut self,
        timing: actingcommand_execution_kernel::ContainedTaskBoundaryTiming,
    ) {
        self.task_timing.kernel_boundary(timing);
    }

    fn record_page_evaluations(
        &mut self,
        phase: &'static str,
        results: &actingcommand_page_detector::PageBatchResult,
        timing: Option<ContainedTaskEvaluationTiming>,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            if let Some(timing) = timing {
                run.task_timing.record_evaluation(
                    timing,
                    run.last_frame_id.map(|id| *id.transport()),
                    run.current_recognition_id.map(|id| *id.transport()),
                );
            }
            run.diagnostic_pages(phase, results)?;
            run.record_capture_recognition(results)
        })
    }

    /// LOAD-3 (Workflow #407, register §1.260): a frame's evaluation of the wait's loading pages is
    /// one of that frame's evaluations and page rows of the phase `loading`, never the frame's page
    /// recognition; a transition is one `contained_task_loading_recorded` row on that frame.
    fn record_loading(
        &mut self,
        record: actingcommand_execution_kernel::LoadingRecord<'_>,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| match record {
            actingcommand_execution_kernel::LoadingRecord::Evaluated { results, timing } => {
                run.task_timing.record_evaluation(
                    timing,
                    run.last_frame_id.map(|id| *id.transport()),
                    None,
                );
                run.diagnostic_pages(task_diagnostic::LOADING_PHASE, results)
            }
            actingcommand_execution_kernel::LoadingRecord::Event(event) => {
                run.diagnostic_loading(event)
            }
        })
    }
    fn record_guard_evaluation(
        &mut self,
        target: Option<&str>,
        result: Option<
            &actingcommand_recognition_pack::RecognitionPackResult<
                actingcommand_recognition_pack::TargetEvaluation,
            >,
        >,
        evaluation: ContainedTaskGuardEvaluation,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| run.diagnostic_guard(target, result, evaluation))
    }
    fn record_ocr_evaluation(
        &mut self,
        target: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| run.diagnostic_ocr(target, result))
    }

    /// Workflow #384 D2-S2 (model §3.5): the configured join timeout
    /// (`scheduling.fact_refresh.recognition_join_timeout_ms`), read when the run joins.
    fn reading_join_timeout(&mut self) -> Result<Option<std::time::Duration>, Self::Error> {
        self.breach_gate()?;
        self.host
            .recognition_join_timeout()
            .map(Some)
            .map_err(RequestFailure::poison_without_terminal)
    }

    /// Workflow #384 D2-S2: a joined reading's evaluation, recorded against the frame it was
    /// read on.
    fn record_reading_evaluation(
        &mut self,
        captured_at: SystemTime,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            let frame_id = run.joined_reading_frame(captured_at)?;
            run.diagnostic_frame = Some(frame_id);
            let recorded = run.diagnostic_ocr(target_id, result);
            run.diagnostic_frame = None;
            recorded
        })
    }

    /// Workflow #506 S5: a joined reading's check (a target of its mark's `when_seen`),
    /// recorded against the frame it was judged on.
    fn record_reading_check(
        &mut self,
        captured_at: SystemTime,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::TargetEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            let frame_id = run.joined_reading_frame(captured_at)?;
            run.diagnostic_frame = Some(frame_id);
            let recorded = run.diagnostic_reading_check(target_id, result);
            run.diagnostic_frame = None;
            recorded
        })
    }

    /// Workflow #384 D2-S3: a joined adjustment amount's evaluation, recorded against the frame
    /// its operation was confirmed on.
    fn record_adjustment_evaluation(
        &mut self,
        captured_at: SystemTime,
        target_id: &str,
        result: &actingcommand_recognition_pack::RecognitionPackResult<
            actingcommand_recognition_pack::OcrObservationEvaluation,
        >,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| {
            let frame_id = run.joined_adjustment_frame(captured_at)?;
            run.diagnostic_frame = Some(frame_id);
            let recorded = run.diagnostic_ocr(target_id, result);
            run.diagnostic_frame = None;
            recorded
        })
    }

    fn classify_error(error: &Self::Error) -> ContainedTaskRuntimeErrorClass {
        if error.error.is_fatal() {
            ContainedTaskRuntimeErrorClass::Fatal
        } else {
            ContainedTaskRuntimeErrorClass::Nonfatal
        }
    }

    /// Workflow #479 IOS-BLACK (since 0.12.135): [`saw_no_picture`].
    fn capture_saw_no_picture(error: &Self::Error) -> bool {
        saw_no_picture(error)
    }

    fn capture_uncalibrated(error: &Self::Error) -> bool {
        super::display_calibration::may_retry_at_arrival(error)
    }

    // RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P2): each request below is the run's
    // own (`RuntimeContainedTask::within_run`): the run's breach answers it before it captures,
    // sends an input or records anything, and a breach it meets is kept for the run.

    fn capture(&mut self) -> Result<ObservedFrame, Self::Error> {
        self.within_run(Self::capture_frame)
    }

    fn action_seed(
        &mut self,
        step_index: u32,
        operation_label: &str,
    ) -> Result<Option<u64>, Self::Error> {
        self.within_run(|run| run.step_seed(step_index, operation_label))
    }

    fn touch_sampling(
        &mut self,
    ) -> Result<Option<actingcommand_execution_kernel::TouchSampling>, Self::Error> {
        self.within_run(Self::touch_keys)
    }

    fn choose_touch_candidate(
        &mut self,
        region: &actingcommand_contract::InputSamplingRegion,
        candidates: &[(i32, i32)],
    ) -> Result<usize, Self::Error> {
        self.within_run(|run| run.touch_candidate(region, candidates))
    }

    fn selection_state(
        &mut self,
        request: actingcommand_execution_kernel::SelectionStateRequest,
    ) -> Result<actingcommand_execution_kernel::SelectionState, Self::Error> {
        self.within_run(|run| run.selection_snapshot(request))
    }

    fn committed_input_frame(
        &mut self,
        reference: actingcommand_contract::InputFrameReference,
    ) -> Result<Option<InputFrameContext>, Self::Error> {
        self.within_run(|run| run.resolve_input_frame(reference))
    }

    fn admit_store_foreground(&mut self, store_application_id: &str) -> Result<(), Self::Error> {
        self.within_run(|run| run.admit_store(store_application_id))
    }

    fn input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), Self::Error> {
        self.within_run(|run| run.send_input(action, frame))
    }

    /// The `application` effect of a task step (slice #316-B3): the host's own application
    /// lifecycle path under the run's lease, with the task and run ids on every
    /// `application.*` event. A fixture run has no assigned application and reports
    /// `Unsupported`, which the interpreter turns into the typed task failure.
    fn supports_application_effect(&self) -> bool {
        self.execution_provenance == ExecutionBackendProvenance::PhysicalDevice
    }

    fn control_application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<actingcommand_execution_kernel::ApplicationEffectSupport, Self::Error> {
        self.within_run(|run| run.application_effect(action))
    }

    fn key_input_support(
        &mut self,
        key: actingcommand_execution_kernel::StepKey,
    ) -> Result<actingcommand_execution_kernel::KeyInputSupport, Self::Error> {
        self.within_run(|run| run.key_support(key))
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps", K4): whether this
    /// machine's configuration names the runner (`RuntimeContainedTask::external_runner_known`);
    /// Workflow #501 S4: and whether its files pass their check now.
    fn external_runner_support(
        &mut self,
        runner: &str,
    ) -> Result<actingcommand_execution_kernel::ExternalRunnerSupport, Self::Error> {
        self.within_run(|run| run.external_runner_known(runner))
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"): the step's program run
    /// on the run's instance, lent to it once it answered its handshake
    /// (`RuntimeContainedTask::external_step`).
    fn run_external(
        &mut self,
        request: &actingcommand_execution_kernel::ExternalStepRequest,
    ) -> Result<actingcommand_execution_kernel::ExternalStepAnswer, Self::Error> {
        self.within_run(|run| run.external_step(request))
    }

    fn record(&mut self, trace: ContainedTaskTrace) -> Result<(), Self::Error> {
        self.within_run(|run| run.record_trace(trace))
    }
}

/// Workflow #501 P2 (`contracts/linear-steps.md`, "External steps", "The host"; the coordinator's
/// rulings 4 to 7 and 11): the run serving one external step's proxy program. Every request takes
/// the run's own exit, never the device layer: first the gates the run's own requests meet (its
/// stop, its deadline and a pause, `ensure_active`; a fence of its instance; its key, still its
/// own), then the run's capture, input or application effect, which read them again and write
/// the intents and outcomes; each of their records names the step (`source_step_action_id`).
struct ProxyRun<'r, 'a> {
    run: &'r mut RuntimeContainedTask<'a>,
    /// The step's `action_id`, which its records name.
    step: Option<ActionId>,
    /// The frame the run took last for the program, which its inputs are decided on.
    last_reference: Option<actingcommand_contract::InputFrameReference>,
}

impl ProxyRun<'_, '_> {
    /// The gates a request meets before it is asked of the run's exit
    /// ([`RuntimeContainedTask::exit_gates`]).
    fn gates(&self) -> Result<(), RequestFailure> {
        self.run.exit_gates()
    }
}

impl super::external_step::ProxyService for ProxyRun<'_, '_> {
    type Failure = RequestFailure;

    /// The run's capture of the device, then its completion as the kernel records it after each
    /// of its own (`capture.completed`, the evidence index, the frame committed for inputs). The
    /// frame handed on is the device's own: its pixels as the device layer holds them.
    fn capture(
        &mut self,
    ) -> Result<super::external_step::ProxyFrame, super::external_step::ProxyDenied<RequestFailure>>
    {
        use super::external_step::{ProxyDenied, ProxyFrame};
        use actingcommand_contract::external_proxy::PixelFormat;
        self.gates().map_err(ProxyDenied::Refused)?;
        let mut observed = self
            .run
            .capture_frame_for(self.step)
            .map_err(ProxyDenied::Refused)?;
        let (width, height) = (observed.frame.width, observed.frame.height);
        self.run
            .record_trace(ContainedTaskTrace::CaptureCompleted { width, height })
            .map_err(ProxyDenied::Refused)?;
        self.last_reference = observed.input_reference;
        Ok(ProxyFrame {
            width,
            height,
            pixel_format: match observed.frame.pixel_format {
                actingcommand_device::PixelFormat::Rgb8 => PixelFormat::Rgb8,
                actingcommand_device::PixelFormat::Rgba8 => PixelFormat::Rgba8,
            },
            pixels: std::mem::take(&mut observed.frame.pixels),
            run_frame_id: self
                .run
                .last_frame_id
                .map(|frame_id| crate::failure_identity::identifier_text(frame_id.transport())),
        })
    }

    /// The run's input, in the device's pixels (no display map), decided on the frame the run took
    /// last. A key its instance's input does not send, and an input its backend refuses as its
    /// capability's refusal before sending anything, are `unsupported`: nothing was sent.
    fn input(
        &mut self,
        action: InputAction,
    ) -> Result<(), super::external_step::ProxyDenied<RequestFailure>> {
        use super::external_step::ProxyDenied;
        use actingcommand_execution_kernel::{KeyInputSupport, StepKey};
        self.gates().map_err(ProxyDenied::Refused)?;
        if let Some(key) = StepKey::of_action(&action)
            && self.run.key_support(key).map_err(ProxyDenied::Refused)?
                == KeyInputSupport::Unsupported
        {
            return Err(ProxyDenied::Unsupported);
        }
        let frame = match self.last_reference {
            Some(reference) => self
                .run
                .resolve_input_frame(reference)
                .map_err(ProxyDenied::Refused)?,
            None => None,
        };
        self.run.input_step_action_id = self.step;
        match self.run.send_input_mapped(action, frame, false) {
            Ok(()) => Ok(()),
            Err(failure) if input_not_performed(&failure) => Err(ProxyDenied::Unsupported),
            Err(failure) => Err(ProxyDenied::Refused(failure)),
        }
    }

    /// The run's application effect on its instance's assigned application.
    fn application(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<(), super::external_step::ProxyDenied<RequestFailure>> {
        use super::external_step::ProxyDenied;
        use actingcommand_execution_kernel::ApplicationEffectSupport;
        self.gates().map_err(ProxyDenied::Refused)?;
        match self
            .run
            .application_effect_for(action, self.step)
            .map_err(ProxyDenied::Refused)?
        {
            ApplicationEffectSupport::Performed => {
                // Fix round 1 (the review's fourth finding): no input is decided on a frame taken
                // before the action; the program's next input follows a new capture.
                self.last_reference = None;
                Ok(())
            }
            ApplicationEffectSupport::Unsupported => Err(ProxyDenied::Unsupported),
        }
    }
}

// RUN-SCOPE (0.12.149): the bodies of the run's requests above, each reached only through its
// request (`RuntimeContainedTask::within_run`).
struct CapturedForDisplay {
    frame: ObservedFrame,
    id: IssuedFrameId,
    session: CaptureGeometrySessionRef,
}

impl RuntimeContainedTask<'_> {
    fn capture_frame(&mut self) -> Result<ObservedFrame, RequestFailure> {
        self.capture_frame_for(None)
    }

    /// The run's capture; Workflow #501 P2: `source_step` the step of an external step's proxy
    /// program that asked for it, which its `capture.requested` names (ledger revision 14,
    /// `source_step_action_id`); `None` for every other capture, whose records keep their bytes.
    /// Workflow #522 (since 0.12.205): the failure of a frame that gave a calibrated instance no
    /// factor is kept (`last_unmeasured`) until a capture of the run ends otherwise.
    fn capture_frame_for(
        &mut self,
        source_step: Option<ActionId>,
    ) -> Result<ObservedFrame, RequestFailure> {
        let captured = self.capture_mapped(source_step);
        self.last_unmeasured = captured
            .as_ref()
            .err()
            .filter(|failure| super::display_calibration::may_retry_at_arrival(failure))
            .map(|failure| failure.error.outcome());
        captured
    }

    /// [`Self::capture_frame_for`]'s capture: on a calibrated instance the frame is returned once
    /// its factor is known, stored or measured on it and verified on a second one.
    fn capture_mapped(
        &mut self,
        source_step: Option<ActionId>,
    ) -> Result<ObservedFrame, RequestFailure> {
        // Each capture owns one device admission. A miss returns the first frame and
        // its session witness, never the guard: release it before sweeping, waiting,
        // and admitting the verification capture. Hits keep the original single
        // guarded path, including the geometry that binds the next input.
        let (first, pending) = self.capture_then(source_step, |run, captured| {
            if let Some(pending) = run.prepare_display_calibration(&captured.frame.frame)? {
                return Ok((captured.frame, Some((pending, captured.session))));
            }
            run.retain_task_geometry(&captured.frame, captured.id, captured.session)?;
            Ok((captured.frame, None))
        })?;
        let Some((pending, session)) = pending else {
            return Ok(first);
        };

        let (page, point) = self.measure_display(&pending, &first.frame)?;
        // Let the verification capture use the frame memory budget independently.
        drop(first);
        self.ensure_active()?;
        let wait = self.wait_within_host_deadline(super::display_calibration::VERIFY_GAP);
        self.host.kernel_pause(wait);
        self.ensure_active()?;
        self.capture_then(source_step, |run, captured| {
            // A replacement session between frames must not certify the old one,
            // even if the new producer happens to deliver the same display shape.
            if !session.same_session(&captured.session) {
                return Err(task_geometry_request_failure(
                    task_geometry_error(HostCode::ContainedTaskGeometryProducerBindingMismatch),
                    None,
                ));
            }
            run.verify_display(&pending, &captured.frame.frame, page, point)?;
            run.retain_task_geometry(&captured.frame, captured.id, captured.session)?;
            Ok(captured.frame)
        })
    }

    /// The measuring and verification frames have the same capture, timing and evidence
    /// as an ordinary run frame. Only the frame handed to the kernel binds the next input.
    fn capture_then<T>(
        &mut self,
        source_step: Option<ActionId>,
        next: impl FnOnce(&mut Self, CapturedForDisplay) -> Result<T, RequestFailure>,
    ) -> Result<T, RequestFailure> {
        use actingcommand_contract::TaskTimingBoundary as Boundary;
        self.kernel_clock_read()?;
        let capture_started = self
            .task_timing
            .begin_boundary(Boundary::Capture, self.timing_identity(Boundary::Capture));
        let result = (|| {
            // Workflow #479 F-2 fix round 1 (`contracts/device-binding.md`, "An iOS handset"): a
            // run's capture of an instance whose device system has no backend of it in this build
            // fails the run here, before the capture is requested or any backend, baseline or
            // session of its stand-in registration is looked at: `capture_backend_open_failed`
            // caused by `device_system_backend_missing`, not severe; nothing is recorded or
            // changed. Workflow #479 F-3a: an iOS handset's read-only capture opens, its run's
            // capture does not (no geometry of its frames is observed). Workflow #479 IOS-RUN: its
            // run's capture opens too, its frames carrying their geometry (`acib_screenshot`).
            if let Some(refused) = self.host.device_system_refusal_of(
                self.instance_alias,
                super::lease::DeviceOperation::RunCapture,
                HostLocation::RunContainedTaskCapture,
            )? {
                return Err(RequestFailure {
                    state: RuntimeReceiptState::Failed,
                    terminal: None,
                    poison_runtime: false,
                    task_failure: Some(TaskFailureEvidence {
                        outcome: refused.outcome(),
                        severe: false,
                    }),
                    error: Box::new(refused),
                });
            }
            let active_started = self.task_timing.begin_boundary(
                Boundary::CaptureActivePressure,
                self.timing_identity(Boundary::CaptureActivePressure),
            );
            let active = (|| {
                self.ensure_active()?;
                self.poll_capture_pressure()
            })();
            self.task_timing
                .finish_boundary(active_started, active.is_ok());
            active?;
            self.geometry_deadline = Some(self.geometry_operation_deadline()?);
            let instance_guard = self.host.instance_guard(self.token.instance_id())?;
            let admission = lock(&instance_guard, HostLocation::LockInstanceAdmission)?;
            let frame_id =
                self.host.events.issuer().mint_frame_id().map_err(|_| {
                    RequestFailure::poison_without_terminal(runtime_identifier_error())
                })?;
            let input_action_id = self.post_input_action_id.take();
            // #398 R1 §5.2 (RD-3i): after an input the frame must be newer than its completion;
            // otherwise newer than the frame delivered last.
            let floor = match (self.pending_input_floor.take(), self.last_frame_sequence) {
                (None, None) => None,
                (after, after_sequence) => Some(actingcommand_device::CaptureFloor {
                    after,
                    after_sequence,
                }),
            };
            let links = RuntimeRunLinks::new(self.task_id, self.run_id)
                .apply(self.host.events.request_links(
                    self.request,
                    Some(self.token.instance_id()),
                    Some(self.token.lease_id()),
                    input_action_id,
                ))
                .with_frame_id(frame_id);
            let (source, module) = self.capture_origin();
            let requested_payload = match source_step {
                Some(step) => CapturePayloadDraft::requested_for_step(
                    EventAction::CaptureObserve,
                    AuditInput::new(),
                    step,
                ),
                None => {
                    CapturePayloadDraft::requested(EventAction::CaptureObserve, AuditInput::new())
                }
            };
            let requested = self.append_run_record(
                (EventSeverity::Info, source, module),
                links.clone(),
                requested_payload,
                HostLocation::RecordContainedTaskCapture,
                None,
            )?;
            if self.capture_evidence.pipeline.is_none()
                && self.capture_evidence.frame_store.is_none()
            {
                self.capture_evidence.frame_store = Some(
                    actingcommand_artifact_store::FrameStore::new(
                        frame_retention::spill_root(
                            self.host.artifacts.root(),
                            self.run_id.transport(),
                        )
                        .map_err(online_observation::observation_artifact_failure)?,
                        self.host.capture_frame_store_config(),
                    )
                    .map_err(online_observation::observation_artifact_failure)?,
                );
            }
            let memory = match &self.capture_evidence.pipeline {
                Some(pipeline) => pipeline.memory_budget(),
                None => self
                    .capture_evidence
                    .frame_store
                    .as_ref()
                    .expect("capture memory owner prepared")
                    .memory_budget(),
            };
            let registration = self.host.mark_resources_in_use()?;
            let identity = task_timing::BoundaryIdentity {
                frame_id: Some(*frame_id.transport()),
                ..self.timing_identity(Boundary::CaptureBackend)
            };
            let backend_started = self
                .task_timing
                .begin_boundary(Boundary::CaptureBackend, identity);
            let captured = self
                .host
                .execution()?
                .capture_frame_retained_with_geometry_session_and_registration_guard(
                    self.instance_alias,
                    // Since 0.12.198 with the run's: a live view's slot names both.
                    CaptureLinks {
                        frame_id: Some(*frame_id.transport()),
                        run_id: Some(*self.run_id.transport()),
                    },
                    floor,
                    registration,
                    memory,
                );
            self.task_timing
                .finish_boundary(backend_started, captured.is_ok());
            match captured {
                Ok((mut frame, geometry_session)) => {
                    // Workflow #479 IOS-BLACK (since 0.12.135): the run's capture took a picture.
                    self.last_no_picture = None;
                    self.host
                        .append_backend_open_observations(
                            &std::mem::take(&mut frame.backend_open_observations),
                            links.clone(),
                            source,
                            module,
                        )
                        .map_err(RequestFailure::poison_without_terminal)?;
                    // ISO-2b (#419 R1): the instance's session finished a capture.
                    self.host.session_alive(
                        self.token.instance_id(),
                        HostLocation::RunContainedTaskCapture,
                    )?;
                    let material_started = self
                        .task_timing
                        .begin_boundary(Boundary::CaptureMaterial, identity);
                    let material = (|| {
                        self.ensure_active()?;
                        let frame_index = self.capture_evidence.captured()?;
                        let write_context = ArtifactWriteContext::new(
                            self.request
                                .task_artifact_links(self.run_id)
                                .with_frame_id(frame_id),
                            links,
                            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
                        );
                        let mut sink = online_observation::ObservationArtifactSink {
                            ledger: &self.host.ledger,
                            events: &self.host.events,
                            verified: None,
                            frame_retention: Some((
                                self.host.owner_epoch,
                                frame_retention::capture_pin_reason(self.request),
                            )),
                        };
                        let mut events = RuntimeArtifactEventSink {
                            ledger: &self.host.ledger,
                            events: &self.host.events,
                        };
                        let mut publish =
                            |store: &ArtifactStore, input: ArtifactWriteRequest<'_>| {
                                sink.publish_frame(store, input, Some(*frame_id.transport()))
                            };
                        let persistence: ArtifactStoreResult<_> = (|| {
                            if self.capture_evidence.pipeline.is_none() {
                                self.capture_evidence.pipeline =
                                    Some(CapturePipeline::open_with_frame_store(
                                        Arc::clone(&self.host.artifacts),
                                        self.capture_evidence
                                            .frame_store
                                            .take()
                                            .expect("capture memory owner prepared"),
                                        CapturePipelineConfig {
                                            frame_store: self.host.capture_frame_store_config(),
                                            retention_class: RetentionClass::DebugFull,
                                            redaction_state: ArtifactRedactionState::NotRequired,
                                            ..CapturePipelineConfig::default()
                                        },
                                        write_context.clone(),
                                        &mut events,
                                    )?);
                            }
                            let pipeline = self
                                .capture_evidence
                                .pipeline
                                .as_mut()
                                .expect("capture pipeline initialized");
                            pipeline.persist_task_frame(
                                FrameStoreFrameInput {
                                    frame_index,
                                    file_name: format!("frame-{frame_index}.png"),
                                    label: if frame_index == 0 {
                                        "initial"
                                    } else if input_action_id.is_some() {
                                        "after-input"
                                    } else {
                                        "capture"
                                    }
                                    .to_owned(),
                                    recognition_state: RecognitionState::Pending,
                                    pinned_reason: self
                                        .finalizing
                                        .map(|_| PinnedFrameReason::Terminal),
                                    frame,
                                },
                                &write_context,
                                &mut events,
                                &mut publish,
                            )
                        })();
                        let (frame, reference) = match persistence {
                            Ok((frame, reference, failures)) => {
                                self.host.record_frame_pressure_failures(
                                    self.capture_evidence
                                        .pipeline
                                        .as_ref()
                                        .expect("capture pipeline initialized"),
                                    &failures,
                                )?;
                                (frame, reference)
                            }
                            Err(error) => {
                                self.capture_evidence
                                    .pipeline_failure
                                    .get_or_insert(error.clone());
                                let links = self
                                    .capture_evidence
                                    .pipeline
                                    .as_ref()
                                    .and_then(|pipeline| pipeline.failure_context(&error))
                                    .unwrap_or(&write_context)
                                    .event_links()
                                    .clone();
                                return Err(self.host.capture_material_failure(error, links));
                            }
                        };
                        self.capture_evidence.persisted(frame_index, &reference)?;
                        self.last_frame_id = Some(frame_id);
                        self.last_frame_captured_at = Some(frame.captured_at);
                        self.last_capture_input_action_id = input_action_id;
                        self.last_capture_acquire_us = frame.capture_acquire_us();
                        if let Some(timing) = frame.capture_timing() {
                            self.capture_timings.add(&timing);
                        }
                        self.last_frame_sequence = frame.stream.map(|stamp| stamp.sequence);
                        if self.configuration_records > 0 && !self.configuration_capture_recorded {
                            let selection = frame.selection.as_ref().map(|selection| {
                                EffectiveCaptureSelection {
                                    requested_backend: selection.requested.as_str().to_owned(),
                                    configured_adb: selection.configured_adb.clone(),
                                    configured_serial: selection.configured_serial.clone(),
                                    resolved_adb: selection.resolved_adb.clone(),
                                    selected_serial: selection.selected_serial.clone(),
                                    mumu: selection.mumu.as_ref().map(|mumu| {
                                        EffectiveMumuInstallation {
                                            root: mumu.root.clone(),
                                            adb_path: mumu.adb_path.clone(),
                                            capture_dll_path: mumu.capture_dll_path.clone(),
                                            source: mumu.source.as_str().to_owned(),
                                        }
                                    }),
                                }
                            });
                            self.record_configuration(
                                EffectiveConfigurationFacts::Capture {
                                    backend: frame.backend_name.as_str().to_owned(),
                                    selection,
                                },
                                Some(frame_id),
                                None,
                                Some(requested.sequence()),
                            )?;
                            self.configuration_capture_recorded = true;
                        }
                        Ok(ObservedFrame {
                            input_reference: Some(actingcommand_contract::InputFrameReference {
                                frame_id: *frame_id.transport(),
                                width: frame.width,
                                height: frame.height,
                            }),
                            frame,
                        })
                    })();
                    self.task_timing
                        .finish_boundary(material_started, material.is_ok());
                    let mut frame = material?;
                    self.declare_safe_area(&mut frame.frame)?;
                    next(
                        self,
                        CapturedForDisplay {
                            frame,
                            id: frame_id,
                            session: geometry_session,
                        },
                    )
                }
                Err(error) => {
                    // Workflow #479 IOS-BLACK fix round 1 (ruling 8): the opens of a capture that
                    // saw no picture are recorded but judge nothing of the backend.
                    self.host
                        .append_run_capture_failure_observations(
                            &error,
                            links.clone(),
                            source,
                            module,
                        )
                        .map_err(RequestFailure::poison_without_terminal)?;
                    let error = self
                        .host
                        .finish_capture_failure_while_guarded(error, links.clone(), &admission)
                        .map_err(RequestFailure::poison_without_terminal)?;
                    let mut runtime_error =
                        RuntimeHostError::execution(HostLocation::RunContainedTaskCapture, &error);
                    match self.host.settle_unconfirmed_resources(
                        &runtime_error,
                        Some(self.token.instance_id()),
                        links.clone(),
                    )? {
                        UnconfirmedResources::Confirmed => {}
                        // Workflow #403: the instance is fenced; the run fails non-fatally.
                        UnconfirmedResources::Fenced(fence) => {
                            return Err(RequestFailure::fence_without_terminal(fence));
                        }
                        UnconfirmedResources::Retained => {
                            return Err(RequestFailure::poison_without_terminal(runtime_error));
                        }
                    }
                    // #411 A7 (Alice 2026-10-19; #316-P4, Workflow #191 H): a failure of the
                    // instance's own capture (its capture backend or paired session would not
                    // open, an operation on an open session failed, or the frame is no usable
                    // image) whose temporary resources were released fails only this run,
                    // nonfatal, on every capture of the run: a failed open has left the
                    // instance's capture self-check `failed` (above), and a scheduled run's
                    // failure goes to the recovery ladder by the configuration
                    // (`task_capture_backend`). Every other cause keeps its fatality: that is the
                    // capture service as a whole. ISO-2 (#419 R1, ISO-M rows A01, E11-E13): so
                    // does the instance's own session that died (its thread panicked, ended or
                    // lost its reply; its state lock poisoned), is being closed by another owner,
                    // or no longer matches the instance's endpoint. The failure's close above
                    // retired that session, and the next capture opens a fresh one. ISO-2b
                    // (#419 R1): a session that died again before any capture of the instance
                    // succeeded keeps the kernel's failure, and the instance is fenced below.
                    let mut session_died_again = false;
                    if spelled(
                        error.code().as_str(),
                        &[
                            DeviceSelfCheckFailure::CaptureBackendOpenFailed.code(),
                            DeviceSelfCheckFailure::PairedBackendOpenFailed.code(),
                            SharedCode::CaptureBackendOperationFailed.code(),
                            SharedCode::CaptureFrameInvalid.code(),
                            ExecutionKernelCode::ExecutionSessionPanicked.code(),
                            ExecutionKernelCode::ExecutionSessionStatePoisoned.code(),
                            ExecutionKernelCode::ExecutionSessionClosed.code(),
                            ExecutionKernelCode::ExecutionSessionUnavailable.code(),
                            ExecutionKernelCode::ExecutionSessionResponseLost.code(),
                            ExecutionKernelCode::ExecutionSessionCloseInProgress.code(),
                            ExecutionKernelCode::ExecutionInstanceIdentityMismatch.code(),
                        ],
                    ) {
                        // #316-P4: a physical instance's first capture probes the ADB baseline
                        // once (task deadline). A probe that fails too is the baseline lost:
                        // the ADB facts are invalidated. Its own adb child left unconfirmed
                        // fences the instance (Workflow #403, #387 D1c-G); only where no fence
                        // may take it is it the Runtime's fatal. The probe's answer does not
                        // decide the capture failure's fatality.
                        if self.last_frame_id.is_none()
                            && self.execution_provenance
                                == ExecutionBackendProvenance::PhysicalDevice
                        {
                            let host = self.host;
                            let instance_id = self.token.instance_id();
                            if let Err(probe) = host.execution()?.probe_adb_baseline_until(
                                self.instance_alias,
                                self.geometry_operation_deadline()?,
                                &|| host.fatal.is_shutdown_requested(),
                            ) {
                                if probe.resource_quiescence()
                                    == Some(ResourceQuiescence::Unconfirmed)
                                {
                                    return Err(
                                        match host.settle_unconfirmed_adb(
                                            RuntimeHostError::execution(
                                                HostLocation::RunContainedTaskCapture,
                                                &probe,
                                            ),
                                            instance_id,
                                            links.clone(),
                                        ) {
                                            Ok(fence) => {
                                                RequestFailure::fence_without_terminal(fence)
                                            }
                                            Err(fatal) => {
                                                RequestFailure::poison_without_terminal(fatal)
                                            }
                                        },
                                    );
                                }
                                host.invalidate_adb_baseline(instance_id)?;
                            }
                        }
                        session_died_again = self.host.session_died_again(
                            self.token.instance_id(),
                            &error,
                            HostLocation::RunContainedTaskCapture,
                        )?;
                        if !session_died_again {
                            runtime_error = RuntimeHostError::instance_capture(
                                HostLocation::RunContainedTaskCapture,
                                &error,
                            );
                        }
                    }
                    let payload = CapturePayloadDraft::failed_with_causes(
                        EventAction::CaptureObserve,
                        DiagnosticCode::CaptureFailed,
                        if spelled(
                            runtime_error.code(),
                            &[
                                SharedCode::CaptureFrameInvalid.code(),
                                SharedCode::FrameWorkspaceUnavailable.code(),
                            ],
                        ) {
                            EffectDisposition::Indeterminate
                        } else {
                            EffectDisposition::NotPerformed
                        },
                        runtime_error.record_outcome(),
                        runtime_error.diagnostic_detail().cloned(),
                        runtime_error.cleanup_cause().cloned(),
                        AuditInput::new(),
                    );
                    // REC-CONTENT (C1, C5): the failure's record holds the capture's failure as the
                    // device gave it, so one the content check refuses is a breach of the run. A
                    // capture failure that neither poisons nor is its session's second death ends
                    // the run with that breach; one that is keeps its own end (the Runtime's, or
                    // its instance held) without its record, and the breach is told once.
                    let failed = match self.append_run_record(
                        (EventSeverity::Error, source, module),
                        links.clone(),
                        payload,
                        HostLocation::RecordContainedTaskCapture,
                        None,
                    ) {
                        Ok(failed) => Some(failed),
                        Err(refused)
                            if is_run_breach(&refused)
                                && !runtime_error.is_fatal()
                                && !session_died_again =>
                        {
                            return Err(refused);
                        }
                        Err(refused) if is_run_breach(&refused) => {
                            self.tell_breach(&refused.error)?;
                            // REC-CONTENT (the coordinator's revision of 12-10, W5): the failure
                            // goes on without its device text (its native detail, which the
                            // record carried as its foreign link), so its fence record, its
                            // terminal and a scheduled run's failure record do not meet that text
                            // again. What else of the device it holds (its outcome, its diagnostic
                            // detail, its causes' own texts) stays, and a later record that
                            // carries it can still be refused: left, with the device's text where
                            // it enters a record, to a later slice.
                            runtime_error = runtime_error.without_native_detail();
                            None
                        }
                        Err(failure) => return Err(failure),
                    };
                    if let Some(failed) = &failed {
                        self.host
                            .record_required_failure(&runtime_error, failed, links.clone())?;
                    }
                    let failure = RequestFailure {
                        state: RuntimeReceiptState::Failed,
                        terminal: failed.as_ref().map(terminal),
                        poison_runtime: runtime_error.is_fatal(),
                        task_failure: Some(TaskFailureEvidence {
                            outcome: runtime_error.outcome(),
                            severe: runtime_error.is_fatal(),
                        }),
                        error: Box::new(runtime_error),
                    };
                    // Workflow #479 IOS-BLACK (since 0.12.135): the run's latest capture saw no
                    // picture (its failure, kept), or failed for another cause (nothing kept).
                    let no_picture = saw_no_picture(&failure);
                    self.last_no_picture = no_picture.then(|| failure.error.outcome());
                    self.captures_without_picture = self
                        .captures_without_picture
                        .saturating_add(u32::from(no_picture));
                    // ISO-2b (#419 R1): the session's second death in a row holds only this
                    // instance, whatever boundary the run has.
                    if session_died_again {
                        return Err(self.host.contain_session_death(
                            failure,
                            self.token.instance_id(),
                            links,
                        )?);
                    }
                    Err(failure)
                }
            }
        })();
        self.task_timing
            .finish_boundary(capture_started, result.is_ok());
        result
    }

    fn step_seed(
        &mut self,
        step_index: u32,
        operation_label: &str,
    ) -> Result<Option<u64>, RequestFailure> {
        let run_seed = self.run_seed()?;
        self.ensure_active()?;
        let step_index = self.absolute_step_index(step_index)?;
        let action_id =
            contained_task_step_action(&self.step_actions, step_index, operation_label)?;
        let action_seed = contained_task_sampling_seed(&(
            "xorshift64_uniform_rect_v1/action",
            run_seed,
            action_id.transport(),
        ))
        .map_err(|_| sampling_seed_unencoded())?;
        // Tests only: the seed the test names (the n-th asked from its injection on) counts as
        // handed out already in this run, as a kernel that asked for it twice would leave it.
        #[cfg(test)]
        if self.host.action_seed_reuse_for_test.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |left| left.checked_sub(1),
        ) == Ok(1)
        {
            self.used_action_seeds.insert(action_seed);
        }
        // A seed this run handed out already is asked for again ("One seed per step",
        // `contracts/resource-declarations.md`): the input it is asked for would sample the points
        // an earlier input sampled. The check guards one run's sampling, not the ledger or a lease,
        // so only this run ends, before that input is sent: `contained_task_sampling_seed_reused`,
        // not severe, its failure terminal written and its lease ended as for any failure of a run
        // in its course (a run capture's refusal of a device system without its backend fails a
        // run alike). The Runtime, its other instances and later runs go on. RUN-SCOPE
        // (0.12.149): the first breach of a run so ([`run_breach`]); every check of the run's own
        // account ends the run alike.
        if !self.used_action_seeds.insert(action_seed) {
            return Err(run_breach(
                HostCode::ContainedTaskSamplingSeedReused,
                HostLocation::DeriveContainedTaskActionSeed,
            ));
        }
        Ok(Some(action_seed))
    }

    /// Workflow #406 T12 (plan Q13, Q14): the `touch.sampling` keys in effect, read at each
    /// step. The Runtime always has them, so every seeded box point of its runs is a
    /// centre-hotspot draw.
    fn touch_keys(
        &mut self,
    ) -> Result<Option<actingcommand_execution_kernel::TouchSampling>, RequestFailure> {
        let touch = self
            .host
            .touch_config()
            .map_err(RequestFailure::poison_without_terminal)?;
        Ok(Some(actingcommand_execution_kernel::TouchSampling {
            sigma_ratio_milli: touch.sigma_ratio_milli,
            max_redraws: touch.max_redraws,
            candidate_count: touch.candidate_count,
        }))
    }

    /// Workflow #406 T12 (plan Q15, Q16): the run's instance's landing history chooses where the
    /// press lands and records it, within the `touch.history` keys in effect.
    fn touch_candidate(
        &mut self,
        region: &actingcommand_contract::InputSamplingRegion,
        candidates: &[(i32, i32)],
    ) -> Result<usize, RequestFailure> {
        self.host
            .choose_touch_candidate(self.instance_alias, region, candidates)
            .map_err(RequestFailure::poison_without_terminal)
    }

    /// Workflow #308: the instance's fact snapshot and the host clock for one select step. The
    /// context is this instance's alias with the game and server of its configured policy
    /// identity, or of the package's `control.json` when none is configured; the interpreter
    /// refuses a context that differs from the package's. The policy inputs are read and
    /// released before the fact write gate is taken; no policy lock is held.
    fn selection_snapshot(
        &mut self,
        _request: actingcommand_execution_kernel::SelectionStateRequest,
    ) -> Result<actingcommand_execution_kernel::SelectionState, RequestFailure> {
        self.ensure_active()?;
        let configured = {
            let inputs = lock(&self.host.policy_inputs, HostLocation::ReadSelectionState)?;
            inputs.as_ref().and_then(|inputs| {
                inputs
                    .instance_identities()
                    .find(|identity| identity.instance_id == self.instance_alias)
                    .map(|identity| (identity.game_id.to_owned(), identity.server_id.to_owned()))
            })
        };
        let (game_id, server_id) = configured.unwrap_or_else(|| self.declared_game_server.clone());
        let failure = |error: RuntimeHostError| {
            if error.is_fatal() {
                RequestFailure::poison_without_terminal(error)
            } else {
                RequestFailure::request(error, RuntimeReceiptState::Failed, None)
            }
        };
        let mut snapshot = self
            .host
            .instance_fact_snapshot(InstanceFactContext {
                instance_id: self.instance_alias.to_owned(),
                server_id,
                game_id,
            })
            .map_err(failure)?;
        let now_unix_ms = self.host.clock.sample().map_err(failure)?.unix_ms;
        // Workflow #411 B15 R5: the run's parameters join the snapshot it reads, never the store.
        self.run_parameters.overlay(&mut snapshot, now_unix_ms);
        Ok(actingcommand_execution_kernel::SelectionState::Snapshot {
            snapshot,
            now_unix_ms,
        })
    }

    fn resolve_input_frame(
        &mut self,
        reference: actingcommand_contract::InputFrameReference,
    ) -> Result<Option<InputFrameContext>, RequestFailure> {
        self.host
            .execution()?
            .resolve_input_frame(self.instance_alias, reference)
            .map(Some)
            // ISO-2 (#419, ISO-M rows A05, E16): a resolve refused by the instance's session
            // fails only this operation.
            .map_err(|error| {
                RequestFailure::frame_handoff(
                    HostLocation::ResolveCommittedInputFrame,
                    &error,
                    Some(self.token.instance_id()),
                )
            })
    }

    /// STORE-FG-2 (design-store-fg §2.2): the start of a store update package's own run, before
    /// any capture or input: its store must be in `store_foreground.allowed_application_ids`
    /// (`application_store_not_allowed`). Its store steps' taps are inputs as any other.
    fn admit_store(&mut self, store_application_id: &str) -> Result<(), RequestFailure> {
        self.host.admit_store_foreground(
            self.control.instance_id,
            self.instance_alias,
            store_application_id,
        )
    }

    fn send_input(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
    ) -> Result<(), RequestFailure> {
        self.send_input_mapped(action, frame, true)
    }

    /// The run's input. Workflow #501 P2: `map_input` `false` for an input an external step's proxy
    /// program asked for in the device's own pixels, on a frame the run took: the run's input
    /// prerequisite holds as for any input, and no display map is applied to it.
    fn send_input_mapped(
        &mut self,
        action: InputAction,
        frame: Option<InputFrameContext>,
        map_input: bool,
    ) -> Result<(), RequestFailure> {
        self.kernel_clock_read()?;
        let input_started = self.task_timing.begin_boundary(
            actingcommand_contract::TaskTimingBoundary::Input,
            self.timing_identity(actingcommand_contract::TaskTimingBoundary::Input),
        );
        let result = (|| {
            self.ensure_active()?;
            self.geometry_deadline = Some(self.geometry_operation_deadline()?);
            // Workflow #392 DA-3: the one place a run's inputs leave for the device. Under the
            // plain identity the input leaves as the kernel made it; under any other map it is
            // mapped to the device frame, or refused before anything is sent.
            let action = match self.require_task_geometry_for_input()? {
                Some(map) if map_input => self.device_input(
                    &map,
                    &action,
                    frame.as_ref().map(InputFrameContext::reference),
                )?,
                _ => action,
            };
            // Workflow #398 RD-5b (model-398 v1.1 §7.2): on a handset, an input long after the
            // last one is preceded by the screen check.
            self.host.device_state_keepalive(
                self.control.instance_id,
                self.instance_alias,
                self.token,
                self.connection_id,
                self.control.is_idle_rest(),
            )?;
            let super::input::InputAnswer {
                success,
                selection,
                touch_response_us,
            } = self.host.input_answer(
                self.request,
                self.token,
                &action,
                self.connection_id,
                self.execution_provenance,
                RuntimeInputContext {
                    run_links: Some(RuntimeRunLinks::new(self.task_id, self.run_id)),
                    source_step_action_id: self.input_step_action_id.take(),
                    before_frame_id: None,
                    input_frame: frame.map(|frame| frame.reference()),
                    input_control: Some(Arc::clone(&self.control)),
                    live: None,
                },
            )?;
            self.ensure_active()?;
            if let RuntimeResult::InputCommitted { action_id } = success.result {
                self.post_input_action_id = Some(action_id);
                self.effects_sent = self.effects_sent.saturating_add(1);
                self.pending_input_floor = Some(Instant::now());
                self.diagnostic_physical = Some(action_id);
                // Since 0.12.181 (the coordinator's ruling of 12-19): the step's last committed
                // input is this one, its span as its `input.committed` records it.
                self.step_touch_response_us = touch_response_us;
                if self.configuration_records > 0 && !self.configuration_input_recorded {
                    self.record_configuration(
                        EffectiveConfigurationFacts::Input {
                            selection: selection.map(|selection| EffectiveInputSelection {
                                backend: selection.backend.as_str().to_owned(),
                                serial: selection.serial,
                            }),
                        },
                        self.last_frame_id,
                        Some(action_id),
                        success.terminal.map(|terminal| terminal.sequence),
                    )?;
                    self.configuration_input_recorded = true;
                }
                Ok(())
            } else {
                Err(run_breach(
                    HostCode::ContainedTaskInputResultInvalid,
                    ContractLocation::RunContainedTask,
                ))
            }
        })();
        self.task_timing
            .finish_boundary(input_started, result.is_ok());
        result
    }

    fn application_effect(
        &mut self,
        action: ApplicationLifecycleAction,
    ) -> Result<actingcommand_execution_kernel::ApplicationEffectSupport, RequestFailure> {
        self.application_effect_for(action, None)
    }

    /// The run's application effect; Workflow #501 P2: `source_step` the step of an external
    /// step's proxy program that asked for it, which its `application.intent` names (ledger
    /// revision 14, `source_step_action_id`); `None` for every other, whose records keep their
    /// bytes.
    fn application_effect_for(
        &mut self,
        action: ApplicationLifecycleAction,
        source_step: Option<ActionId>,
    ) -> Result<actingcommand_execution_kernel::ApplicationEffectSupport, RequestFailure> {
        use actingcommand_execution_kernel::ApplicationEffectSupport;
        self.ensure_active()?;
        if !self.supports_application_effect() {
            return Ok(ApplicationEffectSupport::Unsupported);
        }
        // Workflow #479 IOS-ENTRY: an application entry's effect runs before the run's first
        // frame, which is then no frame from before the main package started.
        if self.frames_retained == 0 {
            self.effect_before_first_frame = true;
        }
        let controlled = self.host.application_control_for_step(
            self.request,
            self.token,
            action,
            self.connection_id,
            Some(RuntimeRunLinks::new(self.task_id, self.run_id)),
            super::input::ApplicationKey::Own,
            source_step,
        );
        // Workflow #437 ORD-1c fix round 2 (`contracts/device-group.md`, "Who forgets it"): what
        // the step's own effect leaves in front of the member's device, noted before a failure is
        // returned, by the rule of the `ApplicationLifecycle` request.
        self.host
            .front_after_own_application_effect(
                self.control.instance_id,
                action,
                controlled.is_ok(),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        controlled?;
        self.effects_sent = self.effects_sent.saturating_add(1);
        self.ensure_active()?;
        Ok(ApplicationEffectSupport::Performed)
    }

    /// The coordinator's rulings of 12-25 on the unknown screen, item 4: whether `package`, whose
    /// wait saw the frame, is on its way to the home page: a package the bundle registers as its
    /// server's startup or return-home package (`registered`), whoever started the run; the run's
    /// own package in a run the host starts itself; and a layer or a recheck the run marked
    /// ([`Self::way_home`]). Never in a simulated run, whose inputs are its effects alone. Workflow
    /// #526 standby (the coordinator's ruling of 12-26): never in a rest on the standby package, its
    /// layers included: it walks away from the home page, and a screen it does not know gets no
    /// press of the Runtime's own; the rest after it is the return-home package's, which is.
    pub(super) fn on_the_way_home(
        &self,
        package: &PreparedContainedTask,
        registered: &BTreeSet<String>,
    ) -> bool {
        self.execution_provenance == ExecutionBackendProvenance::PhysicalDevice
            && !self.control.is_idle_standby()
            && (self.way_home
                || registered.contains(package.package_label())
                || (self.control.is_host_package()
                    && package.package_label() == self.own_package_label))
    }

    /// Where the run's captures and effects stand now ([`ScreenMoment`]).
    pub(super) fn screen_moment(&self) -> ScreenMoment {
        ScreenMoment {
            frames: self.frames_retained,
            effects: self.effects_sent,
            without_picture: self.captures_without_picture,
        }
    }

    /// The Runtime-clock time the run has left: before its host deadline, the end of its admitted
    /// runtime budget and the deadline of the task running now (a layer's own), whichever comes
    /// first; none without any. The kernel compares the last on its budget clock, on which a paced
    /// run has the time its pacing added besides.
    pub(super) fn time_left(&mut self) -> Option<Duration> {
        let run = self.run_time_left();
        let now = self.monotonic_now();
        let paced = self.pacing.reduction.unwrap_or(Duration::ZERO);
        let task = self
            .task_timing
            .context()
            .map(|context| (context.deadline() + paced).saturating_duration_since(now));
        match (run, task) {
            (Some(run), Some(task)) => Some(run.min(task)),
            (run, task) => run.or(task),
        }
    }

    /// The frame the run took last, as its inputs name it; none before the first.
    pub(super) fn last_frame_reference(
        &self,
    ) -> Option<actingcommand_contract::InputFrameReference> {
        self.geometry_frame
            .as_ref()
            .map(|frame| actingcommand_contract::InputFrameReference {
                frame_id: frame.frame_id,
                width: frame.extent.width(),
                height: frame.extent.height(),
            })
    }

    /// The coordinator's rulings of 12-25 on the unknown screen, item 19: the tap in the middle of
    /// `place` as it leaves for the device under the run's display map, in the device's own
    /// pixels; none where the map cannot place it (a declared place that falls outside the frame,
    /// a display with no map). A place seen on the frame goes where it was seen; a declared one is
    /// placed as an input's box is, with its anchor.
    pub(super) fn screen_tap(&self, place: ScreenPlace) -> Option<InputAction> {
        let map = self.geometry_map.as_ref()?;
        let frame = self.geometry_frame.as_ref()?;
        let coordinate = |value: i64| i32::try_from(value).ok();
        match place {
            ScreenPlace::Seen(seen) => {
                let middle = map.device_point(actingcommand_display_adapter::Point::new(
                    seen.x + seen.width / 2,
                    seen.y + seen.height / 2,
                ));
                let tap = InputAction::Tap {
                    x: coordinate(middle.x)?,
                    y: coordinate(middle.y)?,
                };
                map.admit_input(&tap).ok()?;
                map.current_for(frame.extent).ok()?;
                Some(tap)
            }
            ScreenPlace::Declared(declared, anchor) => {
                let tap = InputAction::Tap {
                    x: coordinate(declared.x + declared.width / 2)?,
                    y: coordinate(declared.y + declared.height / 2)?,
                };
                map.send_input_anchored(&tap, &[declared], &[anchor], Some(frame.extent))
                    .ok()
            }
        }
    }

    /// The coordinator's rulings of 12-25 on the unknown screen, items 17 and 18: `action`, a tap in
    /// the device's own pixels or (of 12-26 on the unknown screen, item 36) the back key, sent as the
    /// run's input on the frame taken last, and the action its `input.committed` names. The frame is
    /// pinned as one before an input. The input is no step's: its intent names none (a step that sent
    /// nothing, an application effect's, leaves its action to be taken), and the span a step names as
    /// its own last input's stays the step's.
    pub(super) fn send_screen_input(
        &mut self,
        action: InputAction,
    ) -> Result<Option<ActionId>, RequestFailure> {
        self.exit_gates()?;
        let frame = match self.last_frame_reference() {
            Some(reference) => self.resolve_input_frame(reference)?,
            None => None,
        };
        self.capture_evidence
            .pin_last(PinnedFrameReason::PreInput)?;
        self.input_step_action_id = None;
        let step_span = self.step_touch_response_us;
        let sent = self.send_input_mapped(action, frame, false);
        self.step_touch_response_us = step_span;
        sent.map(|()| self.post_input_action_id)
    }

    /// The coordinator's rulings of 12-25 on the unknown screen, items 11 and 17: `outcome`, what
    /// the run did about a screen no page is recognised on, as a `navigation_warning` of the run,
    /// linked to the action of the press it explains (`input`).
    pub(super) fn record_screen_note(
        &self,
        outcome: Outcome,
        input: Option<ActionId>,
    ) -> Result<(), RequestFailure> {
        let links = self
            .host
            .events
            .request_links(
                self.request,
                Some(self.token.instance_id()),
                Some(self.token.lease_id()),
                input,
            )
            .with_task_id(self.task_id)
            .with_run_id(self.run_id);
        self.append_task(
            EventSeverity::Info,
            links,
            TaskPayloadDraft::semantic(
                TaskSemanticFact::NavigationWarning { outcome },
                AuditInput::new(),
            ),
            ContractLocation::RunContainedTask,
        )
    }

    /// Workflow #463 KP-1 (`contracts/linear-steps.md`, "Key steps"): whether the run's instance
    /// sends a key step's key, read from the capability table its backends declare: `Unsupported`
    /// where the row `input.key` says the configured input does not implement it; `Supported`
    /// where it says it does or where the provider declares no table (a fixture), whose input path
    /// still answers for every key it is sent. The table has one row for every key, so `_key`
    /// decides nothing here.
    pub(super) fn key_support(
        &mut self,
        _key: actingcommand_execution_kernel::StepKey,
    ) -> Result<actingcommand_execution_kernel::KeyInputSupport, RequestFailure> {
        use actingcommand_contract::{EmulatorCapability, EmulatorCapabilityImplementation};
        use actingcommand_execution_kernel::KeyInputSupport;
        self.ensure_active()?;
        let registered = self.host.resolve_instance(self.instance_alias)?;
        let resolved = self.host.resolve_registered_backend(&registered)?;
        let unsupported = resolved.capabilities().is_some_and(|table| {
            table
                .evidence(EmulatorCapability::InputKey)
                .implementation()
                == Some(EmulatorCapabilityImplementation::Unsupported)
        });
        Ok(if unsupported {
            KeyInputSupport::Unsupported
        } else {
            KeyInputSupport::Supported
        })
    }

    /// Workflow #501 S4 fix round 1 (the run-scope tripwire, the review's first principle: a
    /// failure of one run ends that run or fences its instance, never the Runtime): the
    /// configuration's `external_runners` as a run reads them. The configuration's lock that
    /// failed is the Runtime's (a table every instance shares, poisoned by a panic elsewhere); a
    /// section the configuration refuses now (it passed its check at the assembly and is not
    /// settable) ends this run alone.
    fn external_runners(
        &self,
    ) -> Result<actingcommand_runtime_config::ExternalRunners, RequestFailure> {
        match self.host.external_runners_in_effect() {
            Ok(runners) => Ok(runners),
            Err(error) if error.is_fatal() => Err(RequestFailure::poison_without_terminal(error)),
            Err(error) => Err(super::external_step::run_failure(error)),
        }
    }

    /// Workflow #501 S3 (`contracts/linear-steps.md`, "External steps", K4): whether this machine's
    /// configuration names the external runner `runner`; Workflow #501 S4: read from its
    /// `external_runners`, and a runner it names whose program or a file of it does not pass the
    /// configuration's recheck now (missing, unreadable, another digest) answers that file's place
    /// and state, so the run is refused before its first frame with
    /// `external_runner_hash_mismatch` (S2 fix round 2: the start only set such a runner aside).
    /// Workflow #501 P2 fix round 1: a `proxy` runner on an instance whose entry declares a
    /// handset answers that its form is not served there (`external_proxy_backend_unsupported`).
    /// External runners R2: `runner` is the kind the package names, and the runner it may use is
    /// the one of that kind attached to the run's own application; one attached to another
    /// application, or to none, is not there for this run (`external_runner_unknown`). Fix round 1:
    /// and one of which a run before may have left processes ends the run with its application's fence
    /// ([`Self::refuse_runner_left_running`]).
    fn external_runner_known(
        &mut self,
        runner: &str,
    ) -> Result<actingcommand_execution_kernel::ExternalRunnerSupport, RequestFailure> {
        use actingcommand_execution_kernel::ExternalRunnerSupport;
        self.ensure_active()?;
        let runners = self.external_runners()?;
        let Some(attached) = runners.attached(runner, self.instance_alias) else {
            return Ok(ExternalRunnerSupport::Unknown);
        };
        self.refuse_runner_left_running(runner)?;
        let verified = match runners.recheck(&attached.id) {
            Ok(verified) => verified,
            Err(refusal) => {
                return Ok(match (refusal.file_index(), refusal.file_state()) {
                    (Some(file), Some(state)) => {
                        ExternalRunnerSupport::HashMismatch { file, state }
                    }
                    _ => ExternalRunnerSupport::Unknown,
                });
            }
        };
        // Workflow #501 P2 fix round 1 (the review's second finding): a `proxy` runner on an
        // instance whose entry declares a handset (`device.kind`, bound or not) is refused here
        // too, before the run's first frame and any layer of it (`external_proxy_backend_unsupported`);
        // the step's own recheck stays behind it.
        if verified.device_access() == actingcommand_runtime_config::DeviceAccess::Proxy
            && self
                .host
                .instance_declares_handset(self.control.instance_id)
                .map_err(RequestFailure::poison_without_terminal)?
        {
            return Ok(ExternalRunnerSupport::ProxyBackendUnsupported);
        }
        // Since 0.12.194 (`contracts/linear-steps.md`, "The adb guard"): without the guard no
        // external step runs, so a run whose package has one is refused here, before any layer of
        // it (`external_run_spawn_failed`, stage `adb_guard`); the step checks it again.
        if let Err(state) = self.host.external_steps.adb_guard() {
            return Ok(ExternalRunnerSupport::AdbGuardUnready { state });
        }
        Ok(ExternalRunnerSupport::Configured)
    }

    /// External runners R2 fix round 1: ends the run while its application is fenced over a process
    /// tree of its copy of the runner of kind `runner` that was not confirmed empty: what is left of
    /// that program may still run from the copy's folder, and one copy is not started twice. A fence
    /// holds back no direct run, so the run ends with the fence's failure here
    /// (`instance_resources_fenced`, caused by that tree's `external_run_tree_unconfirmed`), before
    /// anything starts. A fence over anything else, and one that was lifted, holds back no runner.
    fn refuse_runner_left_running(&self, runner: &str) -> Result<(), RequestFailure> {
        match self
            .host
            .fence_over_runner(self.control.instance_id, runner)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            Some(fence) => Err(RequestFailure::fence_without_terminal(fence)),
            None => Ok(()),
        }
    }

    /// Workflow #522 BOOK-B4b-4a: whether the traces recorded now are of the run's own package: its run
    /// began, and no interrupt layer runs.
    fn in_own_package(&self) -> bool {
        self.control.package_began() && !self.interrupt_layer
    }

    /// Ledger revision 14 (Workflow #501 L-1, LD2; S4): the tag of the step `operation_label`
    /// starts with: its runner and the way it reaches the device, when it is an external step of
    /// the run's own package (its run began, and no interrupt layer runs); `None` for every other
    /// step, a layer's included. External runners R2: the runner is named by its kind, as the
    /// package names it; the instance says which copy it was.
    fn external_step_tag(
        &self,
        operation_label: &str,
    ) -> Result<Option<actingcommand_contract::ExternalRunnerTag>, RequestFailure> {
        if !self.control.package_began() || self.interrupt_layer {
            return Ok(None);
        }
        let Some((_, runner)) = self
            .external_steps
            .iter()
            .find(|(operation, _)| operation == operation_label)
        else {
            return Ok(None);
        };
        let runners = self.external_runners()?;
        Ok(runners
            .attached(runner, self.instance_alias)
            .map(|configured| actingcommand_contract::ExternalRunnerTag {
                runner: runner.clone(),
                device_access: match configured.device_access {
                    actingcommand_runtime_config::DeviceAccess::Lent => {
                        actingcommand_contract::ExternalDeviceAccess::Lent
                    }
                    // Workflow #501 P2: the ledger's word of revision 14.
                    actingcommand_runtime_config::DeviceAccess::Proxy => {
                        actingcommand_contract::ExternalDeviceAccess::Proxy
                    }
                },
            }))
    }

    /// Workflow #501 S4 (`contracts/linear-steps.md`, "External steps"; the coordinator's rulings
    /// E5 to E8, H2, H3, LD4, PR3 to PR5; `external_step.rs`): one external step of the run's own
    /// package on its instance. Only an instance with a physical device lends it (else
    /// `Unsupported`). The runner is read from the configuration and its files checked again, held
    /// open for reading only until its program started; the instance's own application checked to
    /// be in front; the arguments filled; the program run, greeted and lent the device once it
    /// answered; its tree ended. The device then comes back: its foreground and page facts are
    /// dropped (not its
    /// connection's), and the next capture opens a new session and must show a frame newer than
    /// the step's end. The program's error output and its probe's events are attachments of the
    /// run; the step's result goes on its effect completion when its program exited by itself
    /// after its handshake, else on the run's terminal. A stop of the run ends the step with the
    /// stop's own code, a tree not confirmed empty fences the instance alone. External runners R2:
    /// the runner is the one of the kind the step names attached to the run's own application, read
    /// again here before anything starts, its folder resolved again too, and its working directory
    /// goes by its own identifier. Fix round 1: so is whether a run before may have left processes of
    /// it ([`Self::refuse_runner_left_running`]).
    fn external_step(
        &mut self,
        request: &actingcommand_execution_kernel::ExternalStepRequest,
    ) -> Result<actingcommand_execution_kernel::ExternalStepAnswer, RequestFailure> {
        use super::adb_gate::StepAtGate;
        use super::external_adb as adb;
        use super::external_step::{self as external, StepDisposition};
        use actingcommand_contract::external_proxy::{self as proxy, Hello, ServerState};
        use actingcommand_contract::{ExternalHashCheck, ExternalProbeSummary, ExternalStepOutput};
        use actingcommand_execution_kernel::ExternalStepAnswer as Answer;
        self.ensure_active()?;
        self.pending_external_effect = None;
        self.external_terminal_result = None;
        if self.execution_provenance != ExecutionBackendProvenance::PhysicalDevice {
            return Ok(Answer::Unsupported);
        }
        let host = self.host;
        let runners = self.external_runners()?;
        let Some(runner) = runners.attached(&request.runner, self.instance_alias) else {
            return Ok(Answer::RunnerUnknown);
        };
        let hash_check = if runner.program.sha256.is_some() {
            ExternalHashCheck::Checked
        } else {
            ExternalHashCheck::Unchecked
        };
        // LD4: every end before the program's own exit leaves the step's result on the run's
        // terminal; this one, until the program ran.
        self.external_terminal_result = Some(Box::new(external::not_started(hash_check)));
        self.refuse_runner_left_running(&request.runner)?;
        let verified = match runners.recheck(&runner.id) {
            Ok(verified) => verified,
            Err(refusal) => {
                return Ok(match (refusal.file_index(), refusal.file_state()) {
                    (Some(file), Some(state)) => Answer::HashMismatch { file, state },
                    _ => Answer::RunnerUnknown,
                });
            }
        };
        // Workflow #501 P2 (the coordinator's second item): the form the runner's configuration
        // names. A `proxy` runner is served on an emulator alone; on a handset it is refused here,
        // at the step's recheck, before anything starts (`external_proxy_backend_unsupported`).
        // Fix round 1 (the review's second finding): the run's question before any of its layers
        // refuses it first, by the instance's declared device kind
        // (`external_runner_known`); this check stays behind it.
        let device_access = verified.device_access();
        let proxy_form = device_access == actingcommand_runtime_config::DeviceAccess::Proxy;
        if proxy_form {
            let handset = host
                .resolve_instance(self.instance_alias)?
                .bound_adb_endpoint()
                .and_then(ResolvedAdbEndpoint::handset)
                .is_some();
            if let Some(answer) = external::proxy_backend_refusal(device_access, handset) {
                return Ok(answer);
            }
        }
        let instance_id = self.control.instance_id;
        let links = self.links();
        host.check_held_emulator(instance_id)
            .map_err(external::run_failure)?;
        // E5: the instance's own application in front. The read is the Runtime's own command, run
        // before the program starts and outside its job, so an adb server it starts is never the
        // program's.
        host.require_external_step_foreground(self.instance_alias, instance_id, links.clone())?;
        // Fix round 1 (the review's third finding): a start that stopped before the program names
        // where, and the system's error when it gave one.
        let spawn_failed = |stage: actingcommand_execution_kernel::ExternalRunStage,
                            os_error: Option<u32>| {
            Answer::SpawnFailed { stage, os_error }
        };
        // K2: the configuration's fixed arguments first, then the step's own, filled. Since 0.12.194
        // (`external_adb.rs`): the instance's own adb never leaves the Runtime; the program is
        // handed the guard in its place, which must be there.
        let own_device = host
            .execution()?
            .external_runner_device(self.instance_alias);
        let Ok(guard) = host.external_steps.adb_guard() else {
            return Ok(spawn_failed(
                actingcommand_execution_kernel::ExternalRunStage::AdbGuard,
                None,
            ));
        };
        let device = own_device
            .as_ref()
            .map(|own| adb::handed_device(own, &guard));
        let work_dir = match host.external_steps.work_dir(verified.id()) {
            Ok(work_dir) => work_dir,
            Err(error) => {
                return Ok(spawn_failed(
                    actingcommand_execution_kernel::ExternalRunStage::WorkDir,
                    error
                        .raw_os_error()
                        .and_then(|number| u32::try_from(number).ok()),
                ));
            }
        };
        let mut arguments = verified.args().to_vec();
        let variable = |name: &str| self.run_parameters.variable(name).cloned();
        for (index, argument) in request.arguments.iter().enumerate() {
            // Workflow #501 P2: a proxy program reaches no device of its own; the run's opaque
            // device id is the only device identity it gets, so no argument of it is the
            // device's adb or address.
            if proxy_form
                && matches!(
                    argument,
                    actingcommand_execution_kernel::ExternalArgument::AdbPath
                        | actingcommand_execution_kernel::ExternalArgument::DeviceAddress
                )
            {
                return Ok(Answer::ArgumentRefused { index });
            }
            match external::fill_argument(argument, device.as_ref(), &work_dir, &variable) {
                external::Filled::Value(value) => arguments.push(value),
                external::Filled::BackendUnsupported => return Ok(Answer::BackendUnsupported),
                external::Filled::Refused => return Ok(Answer::ArgumentRefused { index }),
            }
        }
        // Since 0.12.194: an argument that is the instance's own adb by itself, a fixed one of the
        // configuration above all, is the guard too.
        if let Some(own) = &own_device {
            arguments = arguments
                .into_iter()
                .map(|argument| adb::without_own_adb(argument, &own.adb_path, &guard))
                .collect();
        }
        // H2, PR3: the greeting, its nonce made for this run, its probe's level this build keeps.
        let probe = verified.probe();
        let (level, lowered) = external::greeted_level(probe.level);
        let Some(nonce) = external::greeting_nonce() else {
            return Ok(spawn_failed(
                actingcommand_execution_kernel::ExternalRunStage::Nonce,
                None,
            ));
        };
        // Workflow #501 P2: a proxy greeting names the device by an id made for this run alone,
        // of the system's random generator as the nonce is.
        let proxy_device = if proxy_form {
            let Some(device_id) = external::greeting_nonce() else {
                return Ok(spawn_failed(
                    actingcommand_execution_kernel::ExternalRunStage::Nonce,
                    None,
                ));
            };
            Some(device_id)
        } else {
            None
        };
        // Since 0.12.194: the guard's file of refusals, this step's own (its name the greeting's
        // nonce) in the runner's working directory, and the variables a lent program's guard
        // reads; a proxy program gets none.
        let refusals = work_dir.join(format!("adb-guard-{nonce}.txt"));
        let adb_source = host.external_steps.adb_server();
        let environment = match (&own_device, refusals.to_str()) {
            (Some(own), Some(refusals)) if !proxy_form => {
                adb::guard_environment(own, adb_source.port(), refusals)
            }
            _ => Vec::new(),
        };
        let Ok((server, greeting)) = ServerState::open(Hello {
            protocol: proxy::PROTOCOL,
            nonce,
            device_access: if proxy_form {
                proxy::DeviceAccess::Proxy
            } else {
                proxy::DeviceAccess::Lent
            },
            probe: level,
            device: proxy_device,
        }) else {
            return Ok(spawn_failed(
                actingcommand_execution_kernel::ExternalRunStage::Greeting,
                None,
            ));
        };
        // Since 0.12.198 (`adb_gate.rs`): the adb gate, where the Runtime keeps one, is told which job
        // the program will run in and which device it is lent, none for a proxy program; it forgets that
        // once the tree has ended, however it ended. Before the limit is taken: a gate that does not
        // answer takes seconds.
        let lent_device = own_device
            .as_ref()
            .filter(|_| !proxy_form)
            .map(|own| own.address.as_str());
        let at_gate = host.step_at_gate(
            &request.operation_label,
            &request.runner,
            lent_device,
            &links,
        )?;
        let system: &dyn actingcommand_device::ProcessTreeSystem = match &at_gate {
            StepAtGate::NoGate => &actingcommand_device::SystemProcessTree,
            StepAtGate::Named { job, .. } => job,
            StepAtGate::Refused { os_error } => {
                return Ok(spawn_failed(
                    actingcommand_execution_kernel::ExternalRunStage::Job,
                    *os_error,
                ));
            }
        };
        // Fix round 1 (the review's sixth finding, its first point; the coordinator's eighth
        // item): the limit takes the time the run has left before its deadline too, less the
        // margin the end of a tree takes, so the program never runs past the package's timeout
        // and an exit with 0 leaves the run time to go on. A blackout is kept the same way: the
        // admission set the run's deadline before it begins.
        let now = host
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        let run_left = match self.control.deadline() {
            0 => None,
            deadline => Some(Duration::from_millis(deadline.saturating_sub(now))),
        };
        let limit = external::step_limit(
            Duration::from_millis(verified.max_ms()),
            request.max,
            run_left,
        );
        // Fix round 1 (the review's fourth finding): the runner's own handshake time.
        let handshake = Duration::from_millis(verified.handshake_ms());
        let program = verified.program().to_path_buf();
        let step = self
            .step_actions
            .iter()
            .rev()
            .find(|(_, (_, label))| *label == request.operation_label)
            .map(|(index, (action_id, _))| (*index, *action_id.transport()));
        let header = serde_json::to_vec(&serde_json::json!({
            "schema": external::PROBE_SCHEMA,
            "request_id": self.control.request_id,
            "task_id": self.task_id.transport(),
            "run_id": self.run_id.transport(),
            "instance_id": instance_id,
            "lease_id": self.token.lease_id(),
            "step_index": step.map(|(index, _)| index),
            "step_action_id": step.map(|(_, action_id)| action_id),
            "pack_operation_id": request.operation_label,
            "external_runner": request.runner,
        }))
        // Identifiers and words only: their JSON is never refused.
        .unwrap_or_default();
        let request_links = self.request.task_artifact_links(self.run_id);
        // The context of each attachment of the step. Its one failure is the system clock's
        // (`system_clock_invalid`, `system_clock_overflow`), the whole host's clock: the
        // Runtime's, as every read of it on the run's path.
        let context = || -> Result<ArtifactWriteContext, RequestFailure> {
            let now = unix_ms_now().map_err(RequestFailure::poison_without_terminal)?;
            Ok(ArtifactWriteContext::new(
                request_links.clone(),
                links.clone(),
                now,
            ))
        };
        let now_unix_ms = || unix_ms_now().unwrap_or_default();
        let mut keeper = external::ProbeKeeper::new(
            external::recorded_level(level),
            probe.max_events,
            probe.max_bytes,
            external::HostProbeWriter {
                host,
                context: context()?,
                header,
                stream: None,
            },
            &now_unix_ms,
            self.last_frame_id
                .map(|frame_id| crate::failure_identity::identifier_text(frame_id.transport())),
        );
        let control = Arc::clone(&self.control);
        let run_key = self.token.clone();
        // Preserve the actual refusal across tree cleanup, even if the name comes back in
        // the meantime. It is not a shutdown of the Runtime.
        let held = std::sync::OnceLock::new();
        let stop = || {
            let stopped = match host.monotonic_ms() {
                Ok(now) => control.cancellation_reason(now).is_some(),
                Err(_) => true,
            };
            // Fix round 1 (the review's first finding): the run's key is still its own; a key
            // handed on or lapsed (or a scheduler that cannot be read) ends the tree at once.
            let key_lost = match host.external_key_refusal(&run_key) {
                Ok(lost) => lost.is_some(),
                Err(refused) => {
                    held.get_or_init(|| refused);
                    true
                }
            };
            stopped || key_lost || host.fatal.is_shutdown_requested()
        };
        // External runners R2, tests only: the processes a test gives the step in place of this
        // machine's.
        #[cfg(test)]
        let given = host.external_steps.process_tree_for_test();
        #[cfg(test)]
        let system = match &given {
            Some(given) => external::process_tree_of_test(given),
            None => system,
        };
        // Since 0.12.194: the machine's adb server right before the program starts. The check of
        // the application in front above ran an adb command where an adb reaches the device, so
        // there is a server then: one that is not found cannot be watched, and nothing starts. That
        // is said in the daemon's log, and a scheduled run's task is held at it
        // (`adb_server_untold`).
        let adb_server = match adb_source.watch() {
            Ok(watch) if watch.found() || own_device.is_none() => watch,
            untold => {
                let os_error = untold.err();
                host.warn_adb_server_untold(
                    os_error,
                    Some((request.operation_label.as_str(), request.runner.as_str())),
                );
                return Ok(spawn_failed(
                    actingcommand_execution_kernel::ExternalRunStage::AdbServer,
                    os_error,
                ));
            }
        };
        // What the guard refused and what became of the server, once the program's tree ended.
        let settle_adb = || {
            host.settle_step_adb(
                &request.operation_label,
                &request.runner,
                &adb_server,
                &refusals,
                &links,
            )
        };
        let (run, tree_fence, adb_end) = if proxy_form {
            // Workflow #501 P2: nothing is lent and no session is closed; the run serves the
            // program's requests itself, on this thread, each through its own capture and input
            // exit (`ProxyRun`). The run's stop, its deadline and a key no longer its own end the
            // tree as they end a lent one.
            let mut service = ProxyRun {
                step: step.map(|(_, action_id)| action_id),
                last_reference: None,
                run: &mut *self,
            };
            let run = external::run_proxy_step(
                system,
                external::ProxyStep {
                    program: &program,
                    arguments: &arguments,
                    directory: &work_dir,
                    limit,
                    handshake,
                    capture_interval: Duration::from_millis(verified.capture_interval_ms()),
                    server,
                    greeting,
                },
                &stop,
                &mut service,
                &mut keeper,
                verified,
            );
            drop(at_gate);
            // E7: a tree not confirmed empty fences its instance alone; nothing was lent.
            let tree_fence = (!run.tree_confirmed)
                .then(|| self.fence_external_tree(request, &run, links.clone()));
            let adb_end = settle_adb();
            // Fix round 1 (the review's fifth finding): a program that had an input sent or an
            // application's action done for it may have left the device on any page, so the page
            // fact goes as when a lent device comes back; the foreground fact follows the run's
            // own application effects already. A step of captures alone keeps it.
            if run.device_moved {
                match host.invalidate_present_fact(instance_id, TASK_PAGE_FACT_KEY) {
                    Ok(()) => {}
                    // The fact store's own failure, which it latched already: the Runtime's.
                    Err(error) if error.is_fatal() => {
                        return Err(RequestFailure::poison_without_terminal(error));
                    }
                    // A refusal of this invalidation alone ends this run.
                    Err(error) => return Err(external::run_failure(error)),
                }
            }
            (run, tree_fence, adb_end)
        } else {
            let mut lend = external::HostLend {
                host,
                token: self.token,
                connection_id: self.connection_id,
                links: links.clone(),
            };
            // E6: the device is lent from the program's start to the end of its tree; fix round
            // 1: the run's lease is marked lent with it, so that a pre-emption waits for that end.
            let lent_mark = match host.lend_instance(self.token) {
                Ok(lent_mark) => lent_mark,
                // A lock of the admission guard, the scheduler or the lent table that failed:
                // shared by every instance, the Runtime's.
                Err(error) if error.is_fatal() => {
                    return Err(RequestFailure::poison_without_terminal(error));
                }
                // The scheduler refused the run's key (handed on or gone): the run ends with it.
                Err(error) => return Err(external::run_failure(error)),
            };
            let run = external::run_lent_step(
                system,
                external::LentStep {
                    program: &program,
                    arguments: &arguments,
                    directory: &work_dir,
                    environment: &environment,
                    limit,
                    handshake,
                    server,
                    greeting,
                },
                &stop,
                &mut lend,
                &mut keeper,
                verified,
            );
            drop(at_gate);
            // Fix round 1 (the review's second finding): a tree confirmed empty gives the device
            // back at its end; one that is not fences its instance first, and the instance stays
            // marked lent until that fence is lifted, since what the program started may still
            // drive it.
            let tree_fence = if run.tree_confirmed {
                drop(lent_mark);
                None
            } else {
                let fence = self.fence_external_tree(request, &run, links.clone());
                lent_mark.hold_until_unfenced();
                Some(fence)
            };
            let adb_end = settle_adb();
            // E5: the device comes back.
            if run.lent {
                for key in [
                    actingcommand_contract::APPLICATION_FOREGROUND_FACT_KEY,
                    super::runtime_facts::TASK_PAGE_FACT_KEY,
                ] {
                    match host.invalidate_present_fact(instance_id, key) {
                        Ok(()) => {}
                        // The fact store's own failure (its write gate, its record, its
                        // synchronization), which it latched already: the Runtime's.
                        Err(error) if error.is_fatal() => {
                            return Err(RequestFailure::poison_without_terminal(error));
                        }
                        // A refusal of this invalidation alone ends this run.
                        Err(error) => return Err(external::run_failure(error)),
                    }
                }
                self.last_frame_sequence = None;
                self.pending_input_floor = Some(Instant::now());
                // Since 0.12.194: the lend closed the session the run's task geometry was bound to,
                // and the program may have changed the display. The run binds to its next frame's
                // session as it did to its first frame's: the display's geometry is read and
                // recorded (`initial`) and its map built anew, and no input goes before that. Any
                // other change of the session under a run stays a refusal (`retain_task_geometry`).
                self.geometry_session = None;
                self.geometry_current = None;
                self.geometry_basis = None;
                self.geometry_map = None;
            }
            (run, tree_fence, adb_end)
        };
        // E8, PR5: the attachments; a failed one ends the run with its failure once the step's
        // result is kept.
        let mut attachment_failure = None;
        let output = if run.error_output.total > 0 {
            match context()
                .and_then(|context| host.external_step_attachment(context, &run.error_output.bytes))
            {
                Ok(artifact_id) => Some(ExternalStepOutput {
                    artifact_id,
                    truncated: run.error_output.truncated,
                }),
                Err(failure) => {
                    attachment_failure = Some(failure);
                    None
                }
            }
        } else {
            None
        };
        // Fix round 1 (the review's third finding): a failed handshake keeps the program's first
        // bytes as a refused frame does, in hexadecimal; an attachment of this machine's ledger
        // only, never in a value or a projection.
        if let (
            external::LentEnd::ProtocolInvalid(_) | external::LentEnd::HandshakeFailed { .. },
            Some(excerpt),
        ) = (run.end, &run.excerpt)
            && let Err(failure) = context().and_then(|context| {
                host.external_step_attachment(context, external::hex(excerpt).as_bytes())
            })
        {
            attachment_failure.get_or_insert(failure);
        }
        let summary = keeper.summary(None);
        let cap = keeper.cap();
        let (writer, probe_failure) = keeper.into_parts();
        let events_artifact_id = match writer.finish(probe_failure) {
            Ok(artifact_id) => artifact_id,
            Err(failure) => {
                attachment_failure.get_or_insert(failure);
                None
            }
        };
        let probe_summary = summary.map(|summary| ExternalProbeSummary {
            events_artifact_id,
            ..summary
        });
        // PR3: the probe's warnings, once the tree ended.
        let step_outcome = |code: HostCode| {
            Outcome::new(code)
                .pack_operation_id(request.operation_label.as_str())
                .external_runner(request.runner.as_str())
        };
        if lowered {
            host.warn_external_step(
                step_outcome(HostCode::ExternalProbeLevelLowered),
                links.clone(),
            )?;
        }
        if let Some((bound, kept)) = cap {
            host.warn_external_step(
                step_outcome(HostCode::ExternalProbeCapReached)
                    .limit_count(bound)
                    .count(kept),
                links.clone(),
            )?;
        }
        // Workflow #501 P2: the requests of a proxy program the run did not do here, one warning
        // a step with their count, once the tree ended (`external_proxy_request_unsupported`).
        if run.unsupported > 0 {
            host.warn_external_step(
                Outcome::new(
                    actingcommand_contract::codes::ExternalProxyCode::ExternalProxyRequestUnsupported,
                )
                .pack_operation_id(request.operation_label.as_str())
                .external_runner(request.runner.as_str())
                .count(run.unsupported),
                links.clone(),
            )?;
        }
        let result = Box::new(external::step_result(
            &run,
            hash_check,
            output,
            probe_summary,
        ));
        // Since 0.12.194: a step that ended by an answer fails by the adb server's change; a record
        // of it, or of what the guard refused, that could not be written ends the run as an
        // attachment that could not does.
        let disposition = match adb_end {
            Ok(end) => adb::settled_disposition(external::disposition(&run), end),
            Err(failure) => {
                attachment_failure.get_or_insert(failure);
                external::disposition(&run)
            }
        };
        if let Some(fence) = tree_fence {
            self.external_terminal_result = Some(result);
            return Err(fence);
        }
        if let Some(failure) = attachment_failure {
            self.external_terminal_result = Some(result);
            return Err(failure);
        }
        match disposition {
            StepDisposition::Answer(answer @ Answer::Exited { .. }) => {
                self.external_terminal_result = None;
                self.pending_external_effect = Some((request.operation_label.clone(), result));
                Ok(answer)
            }
            StepDisposition::Answer(answer) => {
                self.external_terminal_result = Some(result);
                Ok(answer)
            }
            StepDisposition::Stopped | StepDisposition::TreeUnconfirmed => {
                self.external_terminal_result = Some(result);
                Err(self.external_stop_failure(held.into_inner()))
            }
            StepDisposition::LendRefused => {
                self.external_terminal_result = Some(result);
                Err(match run.lend_failure {
                    Some(failure) => failure,
                    None => self.external_stop_failure(held.into_inner()),
                })
            }
            // Workflow #501 P2: a gate of the run refused one of the proxy program's requests:
            // the run ends with that gate's own failure, as when the kernel's own input meets it.
            StepDisposition::GateRefused => {
                self.external_terminal_result = Some(result);
                Err(match run.gate_failure {
                    Some(failure) => failure,
                    None => self.external_stop_failure(held.into_inner()),
                })
            }
            // Since 0.12.194: whatever the program answered, every connection through the adb
            // server was dropped while it ran: the step failed, and its result says what the
            // program did. A scheduled run's task is held at this first failure: each run of it
            // may drop them all again.
            StepDisposition::AdbServerChanged {
                replaced,
                process_id,
            } => {
                self.external_terminal_result = Some(result);
                Err(external::holding_failure(adb::adb_server_changed(
                    &request.operation_label,
                    &request.runner,
                    replaced,
                    process_id,
                )))
            }
        }
    }

    /// Workflow #501 S4 (E7): the failure of a step whose tree could not be confirmed empty: its
    /// instance alone is fenced (`instance_resources_fenced` caused by
    /// `external_run_tree_unconfirmed`, fix round 1: `count` the processes the last count of the
    /// tree's job found when it read one, `os_error` the system's error of its end when it gave
    /// one) and the run ends with the fence. Fix round 1 (the run-scope tripwire): where no
    /// registered instance owns the failure any more (the instance was removed meanwhile, so
    /// nothing of the Runtime's uses its device), the run ends alone with it. A fence that could
    /// not be written (its lock, its clock, its record in the ledger) is the Runtime's: what the
    /// program started may still drive a device the Runtime goes on using, and containment never
    /// fails silently (ISO-M R0.7, as `contain_failure` latches a fence that failed).
    fn fence_external_tree<F>(
        &self,
        request: &actingcommand_execution_kernel::ExternalStepRequest,
        run: &super::external_step::LentRun<F>,
        links: EventLinksDraft,
    ) -> RequestFailure {
        let instance_id = self.control.instance_id;
        let remaining = run.tree_remaining;
        let os_error = match run.tree_failure {
            Some(actingcommand_device::ProcessTreeSystemError::Os(number)) => Some(number),
            _ => None,
        };
        let error = RuntimeHostError::request(
            HostCode::ExternalRunTreeUnconfirmed,
            HostLocation::RunExternalStep,
            RuntimeErrorCode::BackendOperationFailed,
        )
        .with_outcome_values(|outcome| {
            let outcome = outcome
                .pack_operation_id(request.operation_label.as_str())
                .external_runner(request.runner.as_str());
            let outcome = match remaining {
                Some(count) => outcome.count(count),
                None => outcome,
            };
            match os_error {
                Some(number) => outcome.os_error(number),
                None => outcome,
            }
        });
        let mut unconfirmed = error.clone();
        unconfirmed.lifecycle.instance_id = Some(instance_id);
        unconfirmed.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
        // External runners R2: with the fence, the instance's copy of the runner stays in use, for
        // either form of the step.
        match self
            .host
            .fence_unconfirmed_tree(&unconfirmed, instance_id, &request.runner, links)
        {
            Ok(Some(fence)) => RequestFailure::fence_without_terminal(fence),
            Ok(None) => super::external_step::run_failure(error),
            Err(failure) => RequestFailure::poison_without_terminal(failure),
        }
    }

    /// Workflow #501 S4 (E7): the failure of a step the run's stop ended, once its tree ended: the
    /// stop's own (its deadline, a client's or a person's stop, a pause whose drain timed out);
    /// fix round 1: a key no longer the run's (handed on, gone or lapsed), the scheduler's refusal
    /// of it; the host's shutdown, which asks no stop of the run, ends it as a halted Runtime
    /// answers (`runtime_halted`, the latched condition when there is one).
    fn external_stop_failure(&self, held: Option<RuntimeHostError>) -> RequestFailure {
        if let Some(refused) = held {
            return super::external_step::run_failure(refused);
        }
        if let Err(stopped) = self.ensure_active() {
            return stopped;
        }
        if let Some(lost) = self.host.external_key_lost(self.token) {
            return lost;
        }
        let halted = match self.host.fatal.answer() {
            Ok(Some(answer)) => answer,
            Ok(None) | Err(_) => RuntimeHostError::request(
                RuntimeErrorCode::RuntimeHalted.code(),
                HostLocation::RunExternalStep,
                RuntimeErrorCode::RuntimeHalted,
            ),
        };
        RequestFailure::request(halted, RuntimeReceiptState::Failed, None)
    }

    fn record_trace(&mut self, mut trace: ContainedTaskTrace) -> Result<(), RequestFailure> {
        self.kernel_clock_read()?;
        // Workflow #308: the interpreter does not return a `run_ending` select record's failure
        // (it returns the run-ending capture error); it is recorded as it happens.
        if let ContainedTaskTrace::SelectionEvaluated {
            run_ending,
            selection,
            ..
        } = &mut trace
            && std::mem::take(run_ending)
        {
            // RUN-SCOPE (0.12.149; P5 A2): a run-ending record that its own check refuses (too
            // large, or not well formed) is not written. The run already ends with its own failure,
            // which it keeps: the refusal is no breach the run ends with, only told once
            // (`contained_task_breach_contained` with the check's code). A warning the ledger
            // refused joins the run's failure as a refused select record does.
            if let Err(error) = selection.validate_for_append() {
                let refused = RuntimeHostError::request(
                    error.code(),
                    HostLocation::RecordContainedTaskSelection,
                    RuntimeErrorCode::BackendOperationFailed,
                );
                if let Err(warning) = self.tell_breach(&refused) {
                    self.record_unwritten_selection(&warning);
                    return Err(warning);
                }
                return Err(RequestFailure::request(
                    refused,
                    RuntimeReceiptState::Failed,
                    None,
                ));
            }
            let recorded = self.record_trace(trace);
            if let Err(failure) = &recorded {
                self.record_unwritten_selection(failure);
            }
            return recorded;
        }
        if !matches!(&trace, ContainedTaskTrace::PackageAdmitted { .. }) {
            self.ensure_active()?;
        }
        let trace = self.offset_trace(trace)?;
        match trace {
            ContainedTaskTrace::PackageAdmitted {
                task_label,
                package_label,
            } => {
                #[cfg(test)]
                self.host
                    .consume_contained_task_checkpoint_for_test(
                        ContainedTaskCheckpointPoint::PackageAdmitted,
                        ContainedTaskCheckpointIdentity {
                            request_id: self.control.request_id,
                            instance_id: self.control.instance_id,
                            lease_id: self.token.lease_id(),
                        },
                    )
                    .map_err(RequestFailure::poison_without_terminal)?;
                self.append_task(
                    EventSeverity::Info,
                    self.links(),
                    TaskPayloadDraft::semantic_with_lease_expiry(
                        TaskSemanticFact::PackageAdmitted {
                            package_label,
                            task_label,
                            response_deadline_monotonic_ms: Some(self.control.deadline()),
                            // Workflow #463 CH-1: only recorded, compared with nothing.
                            content_hash: self.admitted_content_hash.clone(),
                            variables: self.admitted_variables.clone(),
                        },
                        self.token.expires_at_monotonic_ms(),
                        AuditInput::new(),
                    ),
                    ContractLocation::RunContainedTask,
                )?;
                // Workflow #463 U1b fix round 2 (review item 3): the run of its package began.
                self.control.note_package_began();
                let (game, server) = &self.declared_game_server;
                for (key, value) in [(TASK_GAME_FACT_KEY, game), (TASK_SERVER_FACT_KEY, server)] {
                    self.host
                        .record_changed_instance_string_fact(self.control.instance_id, key, value)
                        .map_err(RequestFailure::poison_without_terminal)?;
                }
                Ok(())
            }
            ContainedTaskTrace::RunStarted => self.append_task(
                EventSeverity::Info,
                self.links(),
                TaskPayloadDraft::semantic(TaskSemanticFact::RunStarted, AuditInput::new()),
                ContractLocation::RunContainedTask,
            ),
            ContainedTaskTrace::EntryRecognition {
                required_pages,
                matched_page,
            } => {
                let matched = matched_page.is_some();
                self.record_entry_fact(TaskSemanticFact::EntryRecognition {
                    phase: TaskEntryRecognitionPhase::Initial,
                    required_pages,
                    matched_page,
                    matched,
                })?;
                if self.entry_preflight_recorded {
                    return if matched {
                        Ok(())
                    } else {
                        self.record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                            disposition: TaskEntryTargetDisposition::FailClosed,
                            outcome: Some(Outcome::new(
                                SharedCode::ContainedTaskHomeEntryNotMatched,
                            )),
                        })
                    };
                }
                self.record_entry_fact(TaskSemanticFact::EntryRecoveryDecision {
                    required: false,
                })?;
                self.record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                    disposition: if matched {
                        TaskEntryTargetDisposition::Started
                    } else {
                        TaskEntryTargetDisposition::FailClosed
                    },
                    outcome: (!matched)
                        .then(|| Outcome::new(SharedCode::ContainedTaskHomeEntryNotMatched)),
                })
            }
            ContainedTaskTrace::CaptureCompleted { width, height } => {
                let observed = self.task_timing.begin_boundary(
                    actingcommand_contract::TaskTimingBoundary::CaptureCompletedRecord,
                    self.timing_identity(
                        actingcommand_contract::TaskTimingBoundary::CaptureCompletedRecord,
                    ),
                );
                let result = (|| {
                    let frame_id = self.last_frame_id.ok_or_else(|| {
                        run_breach(
                            HostCode::ContainedTaskFrameIdentityMissing,
                            ContractLocation::RunContainedTask,
                        )
                    })?;
                    let input_action_id = self.last_capture_input_action_id.take();
                    let capture_acquire_us = self.last_capture_acquire_us.take();
                    let links = RuntimeRunLinks::new(self.task_id, self.run_id)
                        .apply(self.host.events.request_links(
                            self.request,
                            Some(self.token.instance_id()),
                            Some(self.token.lease_id()),
                            input_action_id,
                        ))
                        .with_frame_id(frame_id);
                    let (source, module) = self.capture_origin();
                    // REC-CONTENT (C5): the frame's size is the device's, so either record the
                    // content check refuses is the run's breach.
                    self.append_run_record(
                        (EventSeverity::Info, source, module),
                        links.clone(),
                        CapturePayloadDraft::completed_with_capture_acquire(
                            EventAction::CaptureObserve,
                            EffectDisposition::NotPerformed,
                            width,
                            height,
                            capture_acquire_us,
                            AuditInput::new(),
                        ),
                        HostLocation::RecordContainedTaskCapture,
                        None,
                    )?;
                    self.append_task(
                        EventSeverity::Info,
                        links,
                        TaskPayloadDraft::semantic(
                            TaskSemanticFact::EvidenceIndexed {
                                frame_width: width,
                                frame_height: height,
                            },
                            AuditInput::new(),
                        ),
                        HostLocation::RecordContainedTaskCapture,
                    )?;
                    self.host
                        .execution()?
                        .commit_input_frame(
                            self.instance_alias,
                            actingcommand_contract::InputFrameReference {
                                frame_id: *frame_id.transport(),
                                width,
                                height,
                            },
                            FrameOwner::Lease,
                        )
                        .map(|_| ())
                        // ISO-2 (#419, ISO-M row A05): a commit refused by the instance's
                        // session fails only this run.
                        .map_err(|error| {
                            RequestFailure::frame_handoff(
                                HostLocation::CommitCaptureInputFrame,
                                &error,
                                Some(self.token.instance_id()),
                            )
                        })
                })();
                self.task_timing.finish_boundary(observed, result.is_ok());
                result
            }
            ContainedTaskTrace::RecognitionStarted {
                candidate_pages,
                width,
                height,
            } => {
                let observed = self.task_timing.begin_boundary(
                    actingcommand_contract::TaskTimingBoundary::RecognitionStartedRecord,
                    self.timing_identity(
                        actingcommand_contract::TaskTimingBoundary::RecognitionStartedRecord,
                    ),
                );
                let result = (|| {
                    if self.current_recognition_id.is_some() {
                        return Err(run_breach(
                            HostCode::ContainedTaskRecognitionStateInvalid,
                            ContractLocation::RunContainedTask,
                        ));
                    }
                    self.capture_evidence
                        .pin_last(PinnedFrameReason::RecognitionEvidence)?;
                    let frame_id = self.last_frame_id.ok_or_else(|| {
                        run_breach(
                            HostCode::ContainedTaskFrameIdentityMissing,
                            ContractLocation::RunContainedTask,
                        )
                    })?;
                    let recognition_id =
                        self.host
                            .events
                            .issuer()
                            .mint_recognition_id()
                            .map_err(|_| {
                                RequestFailure::poison_without_terminal(runtime_identifier_error())
                            })?;
                    let links = self
                        .links()
                        .with_frame_id(frame_id)
                        .with_recognition_id(recognition_id);
                    // #407 PF-2 (register §1.252): the same two commits, observed stage by stage
                    // in the families of `RecognitionCompleted`'s two commits. The recognition is
                    // not current until both are in, so its id is named here.
                    let identity = task_timing::BoundaryIdentity {
                        recognition_id: Some(*recognition_id.transport()),
                        ..self.timing_identity(
                            actingcommand_contract::TaskTimingBoundary::RecognitionStartedRecord,
                        )
                    };
                    let append_started = self.task_timing.begin_append_stages_only(
                        task_timing::TaskAppend::RecognitionPayload,
                        identity,
                    );
                    let mut observation = task_timing::AppendObservation::default();
                    let appended = self.append_run_record(
                        (
                            EventSeverity::Info,
                            EventSource::Runtime,
                            OriginModule::Recognition,
                        ),
                        links.clone(),
                        RecognitionPayloadDraft::requested(
                            EventAction::RecognitionObserve,
                            AuditInput::new(),
                        ),
                        ContractLocation::RunContainedTask,
                        Some(&mut observation),
                    );
                    self.task_timing
                        .finish_append(append_started, appended.is_ok(), observation);
                    appended?;
                    let append_started = self.task_timing.begin_append_stages_only(
                        task_timing::TaskAppend::RecognitionTask,
                        identity,
                    );
                    // REC-CONTENT (C3): a started recognition whose task fact the content check
                    // refuses leaves its `recognition.requested` in the ledger, then the run's
                    // failure terminal, as any run that failed on its way does.
                    let mut observation = task_timing::AppendObservation::default();
                    let appended = self.append_run_record(
                        (
                            EventSeverity::Info,
                            EventSource::Runtime,
                            OriginModule::Runtime,
                        ),
                        links,
                        TaskPayloadDraft::semantic(
                            TaskSemanticFact::RecognitionStarted {
                                candidate_pages,
                                frame_width: width,
                                frame_height: height,
                            },
                            AuditInput::new(),
                        ),
                        ContractLocation::RunContainedTask,
                        Some(&mut observation),
                    );
                    self.task_timing
                        .finish_append(append_started, appended.is_ok(), observation);
                    appended?;
                    self.current_recognition_id = Some(recognition_id);
                    Ok(())
                })();
                self.task_timing.finish_boundary(observed, result.is_ok());
                result
            }
            ContainedTaskTrace::RecognitionCompleted {
                candidate_pages,
                page_label,
                width,
                height,
                targets,
                candidate_scores,
            } => {
                let observed_frame_id = self.last_frame_id.map(|id| *id.transport());
                let observed_recognition_id = self.current_recognition_id.map(|id| *id.transport());
                let started = Instant::now();
                let budget_before = self.task_timing.budget_at(started);
                let result = (|| {
                    let frame_id = self.last_frame_id.ok_or_else(|| {
                        run_breach(
                            HostCode::ContainedTaskFrameIdentityMissing,
                            ContractLocation::RunContainedTask,
                        )
                    })?;
                    let recognition_id = self.current_recognition_id.ok_or_else(|| {
                        run_breach(
                            HostCode::ContainedTaskRecognitionIdentityMissing,
                            ContractLocation::RunContainedTask,
                        )
                    })?;
                    let links = self
                        .links()
                        .with_frame_id(frame_id)
                        .with_recognition_id(recognition_id);
                    let identity = self.timing_identity(
                        actingcommand_contract::TaskTimingBoundary::RecognitionPayloadAppend,
                    );
                    let append_started = self
                        .task_timing
                        .begin_append(task_timing::TaskAppend::RecognitionPayload, identity);
                    let mut observation = task_timing::AppendObservation::default();
                    let appended = self.append_run_record(
                        (
                            EventSeverity::Info,
                            EventSource::Runtime,
                            OriginModule::Recognition,
                        ),
                        links.clone(),
                        RecognitionPayloadDraft::completed(
                            EventAction::RecognitionObserve,
                            EffectDisposition::NotPerformed,
                            width,
                            height,
                            if page_label.is_some() {
                                RecognitionVerdict::PageMatched
                            } else {
                                RecognitionVerdict::PageUnmatched
                            },
                            AuditInput::new(),
                        ),
                        ContractLocation::RunContainedTask,
                        Some(&mut observation),
                    );
                    self.task_timing
                        .finish_append(append_started, appended.is_ok(), observation);
                    appended?;
                    let append_started = self
                        .task_timing
                        .begin_append(task_timing::TaskAppend::RecognitionTask, identity);
                    // REC-CONTENT (C3): a completed recognition whose task fact the content check
                    // refuses (its targets' regions are the screen's) leaves its
                    // `recognition.completed` in the ledger, then the run's failure terminal.
                    let mut observation = task_timing::AppendObservation::default();
                    let appended = self.append_run_record(
                        (
                            EventSeverity::Info,
                            EventSource::Runtime,
                            OriginModule::Runtime,
                        ),
                        links,
                        TaskPayloadDraft::semantic(
                            TaskSemanticFact::RecognitionCompleted {
                                candidate_pages,
                                matched_page: page_label.clone(),
                                frame_width: width,
                                frame_height: height,
                                targets,
                                // #411 A44 (register §1.153 LR-8, §1.173): the kernel's verdict
                                // on each candidate page, as it handed it over.
                                candidate_scores: Some(candidate_scores),
                            },
                            AuditInput::new(),
                        ),
                        ContractLocation::RunContainedTask,
                        Some(&mut observation),
                    );
                    let appended = appended.map(|_| ());
                    self.task_timing
                        .finish_append(append_started, appended.is_ok(), observation);
                    appended?;
                    self.current_recognition_id = None;
                    if let Some(page) = &page_label {
                        self.host
                            .record_changed_instance_string_fact(
                                self.control.instance_id,
                                TASK_PAGE_FACT_KEY,
                                page,
                            )
                            .map_err(RequestFailure::poison_without_terminal)?;
                    }
                    Ok(())
                })();
                let elapsed_us =
                    actingcommand_execution_kernel::observe_instant_span(started, Instant::now());
                self.task_timing.recognition_completed_record(
                    actingcommand_contract::TaskTimingSample {
                        elapsed_us,
                        budget_before,
                        result: if result.is_ok() {
                            actingcommand_contract::TaskTimingResult::Ok
                        } else {
                            actingcommand_contract::TaskTimingResult::Err
                        },
                        record_index: None,
                        frame_id: observed_frame_id,
                        recognition_id: observed_recognition_id,
                    },
                );
                result
            }
            // Workflow #411 B1 (follow-up BT-B1-FIX, coordinator ruling 2026-10-22): the
            // recognition started last ended without a result (its observation's sampling timeout
            // cut it short). It is the recognition's existing `recognition.failed` record, under
            // its own frame and recognition, with the timeout as its outcome; it closes the
            // recognition, as its completion would.
            ContainedTaskTrace::RecognitionAbandoned { outcome } => {
                let frame_id = self.last_frame_id.ok_or_else(|| {
                    run_breach(
                        HostCode::ContainedTaskFrameIdentityMissing,
                        ContractLocation::RunContainedTask,
                    )
                })?;
                let recognition_id = self.current_recognition_id.ok_or_else(|| {
                    run_breach(
                        HostCode::ContainedTaskRecognitionIdentityMissing,
                        ContractLocation::RunContainedTask,
                    )
                })?;
                let links = self
                    .links()
                    .with_frame_id(frame_id)
                    .with_recognition_id(recognition_id);
                self.append_run_record(
                    (
                        EventSeverity::Error,
                        EventSource::Runtime,
                        OriginModule::Recognition,
                    ),
                    links,
                    RecognitionPayloadDraft::failed_with_outcome(
                        EventAction::RecognitionObserve,
                        DiagnosticCode::RecognitionFailed,
                        EffectDisposition::NotPerformed,
                        outcome,
                        AuditInput::new(),
                    ),
                    ContractLocation::RunContainedTask,
                    None,
                )?;
                self.current_recognition_id = None;
                Ok(())
            }
            ContainedTaskTrace::StepStarted {
                step_index,
                operation_label,
                from_page,
                phase,
            } => {
                // Workflow #522 BOOK-RB: a step that records no effect of its own (a wait's) changes
                // what its operation stands for at some moment since here.
                self.control
                    .run_book()
                    .note_step_started(&operation_label, self.reading_frames.len());
                // Workflow #522 BOOK-B4b-4a: one more attempt of a step keeps the step's index.
                if self.in_own_package() {
                    self.control
                        .run_book()
                        .note_attempt(step_index, &operation_label);
                }
                // Since 0.12.181 (the coordinator's ruling of 12-19): a step (each attempt of one
                // too) starts with no committed input of its own, so a step that sends none names
                // no earlier step's span.
                self.step_touch_response_us = None;
                let diagnostic_started = self
                    .host
                    .monotonic_ms()
                    .map_err(RequestFailure::poison_without_terminal)?;
                self.capture_evidence
                    .pin_last(PinnedFrameReason::PreInput)?;
                let action_id = self.host.events.issuer().mint_action_id().map_err(|_| {
                    RequestFailure::poison_without_terminal(runtime_identifier_error())
                })?;
                // Workflow #373 NAV-6: an interrupt layer's steps follow every step so far.
                self.next_free_step_index =
                    self.next_free_step_index.max(step_index.saturating_add(1));
                // RUN-SCOPE (0.12.149), tests only: the step the test names finds itself open
                // already, as a kernel that started it a second time would leave it.
                #[cfg(test)]
                if self.host.step_reopen_for_test.try_update(
                    Ordering::AcqRel,
                    Ordering::Acquire,
                    |left| left.checked_sub(1),
                ) == Ok(1)
                {
                    self.step_actions
                        .insert(step_index, (action_id, operation_label.clone()));
                }
                if self
                    .step_actions
                    .insert(step_index, (action_id, operation_label.clone()))
                    .is_some()
                {
                    return Err(run_breach(
                        HostCode::ContainedTaskStepIdentityReused,
                        ContractLocation::RunContainedTask,
                    ));
                }
                // Ledger revision 14 (Workflow #501 L-1, LD2; S4): only an external step of the
                // run's own package carries its runner's tag on its start; every other step's
                // start keeps its revision-13 bytes.
                let external = self.external_step_tag(&operation_label)?;
                self.append_task(
                    EventSeverity::Info,
                    self.links().with_action_id(action_id),
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::StepStarted {
                            step_index,
                            operation_label,
                            from_page,
                            phase,
                            external,
                        },
                        AuditInput::new(),
                    ),
                    ContractLocation::RunContainedTask,
                )?;
                // #385 P-k (PERF v1.4.2 §5.6 item 4, register P5): the factor the step started
                // with joins the run's task timing evidence when it is above 1000.
                self.task_timing
                    .step_factor(step_index, self.pacing.factor_milli);
                self.begin_diagnostic_step(step_index, *action_id.transport(), diagnostic_started)
            }
            // Workflow #308: one select attempt's decision, linked to its step and to the last
            // frame it read: a single select's before any input or failure return, a multi
            // select's once its tap sequence ends, fails or stops, before the step's
            // `task.effect_completed` (M-357b §5.3).
            ContainedTaskTrace::SelectionEvaluated {
                step_index,
                operation_label,
                selection,
                run_ending: _,
            } => {
                // The interpreter validates a record it can still fail the task with; a
                // `run_ending` record reaches this check unvalidated (and is checked before it
                // comes here, RUN-SCOPE P5 A2). RUN-SCOPE (0.12.149): any other record that fails
                // it is a breach of the run ([`run_breach`]).
                selection.validate_for_append().map_err(|error| {
                    run_breach(error.code(), HostLocation::RecordContainedTaskSelection)
                })?;
                let action_id =
                    contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
                let mut links = self.links().with_action_id(action_id);
                if let Some(frame_id) = self.last_frame_id {
                    links = links.with_frame_id(frame_id);
                }
                self.append_task(
                    EventSeverity::Info,
                    links,
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::SelectionEvaluated {
                            step_index,
                            operation_label,
                            selection,
                        },
                        AuditInput::new(),
                    ),
                    HostLocation::RecordContainedTaskSelection,
                )
            }
            ContainedTaskTrace::EffectIntent {
                step_index,
                operation_label,
                action,
                sampling,
                guard: _,
            } => {
                action.validate().map_err(|_| {
                    run_breach(
                        HostCode::ContainedTaskEffectInvalid,
                        ContractLocation::RunContainedTask,
                    )
                })?;
                let action_id =
                    contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
                let frame_extent = match (&self.geometry_frame, self.last_frame_id) {
                    (Some(frame), Some(frame_id)) => {
                        if frame.frame_id != *frame_id.transport() {
                            return Err(run_breach(
                                HostCode::ContainedTaskEffectFrameIdentityMismatch,
                                ContractLocation::RunContainedTask,
                            ));
                        }
                        Some(frame.extent)
                    }
                    _ => None,
                };
                let fact = TaskSemanticFact::EffectIntent {
                    step_index,
                    operation_label,
                    action,
                    frame_extent,
                };
                // Workflow #392 DA-3: under a map that maps, the step's input keeps the boxes its
                // points were drawn in (base pixels), so each mapped point is checked against its
                // own device box; the record keeps them as the package drew them.
                if self
                    .geometry_map
                    .as_ref()
                    .is_some_and(|map| !map.is_plain_identity())
                {
                    // Workflow #522 S4c: and the anchor each region carries (`display_anchor`), by
                    // the one reading the task evidence takes too.
                    self.input_boxes = Some(actingcommand_display_adapter::sampled_input_boxes(
                        sampling.as_ref(),
                    ));
                }
                let payload = match sampling {
                    Some(sampling) => {
                        TaskPayloadDraft::semantic_with_sampling(fact, sampling, AuditInput::new())
                    }
                    None => TaskPayloadDraft::semantic(fact, AuditInput::new()),
                };
                let mut links = self.links().with_action_id(action_id);
                if let Some(frame_id) = self.last_frame_id {
                    links = links.with_frame_id(frame_id);
                }
                self.append_task(
                    EventSeverity::Info,
                    links,
                    payload,
                    HostLocation::RecordContainedTaskEffect,
                )?;
                self.input_step_action_id = Some(*action_id.transport());
                Ok(())
            }
            ContainedTaskTrace::EffectCompleted {
                step_index,
                operation_label,
            } => {
                // Workflow #522 BOOK-RB (`contracts/resource-readings.md`, "Bookings", *Read back*): the
                // press is made, whatever comes of it and whether it is ever confirmed. The kernel
                // hands each frame over right after it took it, on this same thread, so every frame
                // handed over from here on was taken after the press.
                self.reading_frames_before_effect = self.reading_frames.len();
                self.control
                    .run_book()
                    .note_effect(&operation_label, self.reading_frames.len());
                // Workflow #522 BOOK-B4b-4a: the frame captured last was taken before the press.
                if self.in_own_package() {
                    let before = self
                        .last_frame_captured_at
                        .and_then(|captured_at| reading_unix_ms(captured_at).ok());
                    self.control
                        .run_book()
                        .note_press(before.unwrap_or_default());
                }
                let action_id =
                    contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
                let identity = task_timing::BoundaryIdentity {
                    step_index: Some(step_index),
                    action_id: Some(*action_id.transport()),
                    ..self.timing_identity(TaskTimingBoundary::EffectCompletedAppend)
                };
                let append_started = self
                    .task_timing
                    .begin_append(task_timing::TaskAppend::EffectCompleted, identity);
                let mut observation = task_timing::AppendObservation::default();
                // Ledger revision 14 (Workflow #501 L-1, LD4; S4): only the effect of an external
                // step whose program exited by itself after its handshake carries its result;
                // every other effect keeps its revision-13 bytes.
                let external_result = match self.pending_external_effect.take() {
                    Some((label, result)) if label == operation_label => Some(result),
                    other => {
                        self.pending_external_effect = other;
                        None
                    }
                };
                let appended = self.append_run_record(
                    (
                        EventSeverity::Info,
                        EventSource::Runtime,
                        OriginModule::Runtime,
                    ),
                    self.links().with_action_id(action_id),
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::EffectCompleted {
                            step_index,
                            operation_label,
                            external_result,
                        },
                        AuditInput::new(),
                    ),
                    HostLocation::RecordContainedTaskEffect,
                    Some(&mut observation),
                );
                let appended = appended.map(|_| ());
                self.task_timing
                    .finish_append(append_started, appended.is_ok(), observation);
                appended?;
                self.capture_evidence.effect_completed()
            }
            // #411 B16 part 1 (ledger revision 4, register §1.153 LR-7): the run's one
            // `task.operation_capped`, before its terminal.
            ContainedTaskTrace::OperationCapped {
                step_index,
                operation_label,
                count,
                limit_count,
                outcome,
            } => self.append_task(
                EventSeverity::Info,
                self.links(),
                TaskPayloadDraft::semantic(
                    TaskSemanticFact::OperationCapped {
                        step_index,
                        operation_label,
                        count,
                        limit_count,
                        outcome,
                    },
                    AuditInput::new(),
                ),
                HostLocation::RecordContainedTaskEffect,
            ),
            ContainedTaskTrace::StepFinished {
                step_index,
                operation_label,
                page_label,
                phase,
            } => {
                let diagnostic_ended = self
                    .host
                    .monotonic_ms()
                    .map_err(RequestFailure::poison_without_terminal)?;
                self.input_step_action_id = None;
                self.post_input_action_id = None;
                contained_task_step_action(&self.step_actions, step_index, &operation_label)?;
                let (action_id, _) = self.step_actions.remove(&step_index).ok_or_else(|| {
                    run_breach(
                        HostCode::ContainedTaskStepIdentityMissing,
                        ContractLocation::RunContainedTask,
                    )
                })?;
                let finished_operation = operation_label.clone();
                // REC-CONTENT (C3): a step whose end the content check refuses leaves its
                // `task.step_started` in the ledger, then the run's failure terminal.
                let finished = self.append_run_record(
                    (
                        EventSeverity::Info,
                        EventSource::Runtime,
                        OriginModule::Runtime,
                    ),
                    self.links().with_action_id(action_id),
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::StepFinished {
                            step_index,
                            operation_label,
                            page_label,
                            phase,
                        },
                        AuditInput::new(),
                    ),
                    ContractLocation::RunContainedTask,
                    None,
                )?;
                // Workflow #384 D2-S3: the step a confirmation of adjustments follows.
                self.last_step_finished = Some((finished_operation, finished.sequence()));
                self.end_diagnostic_step(diagnostic_ended, true)?;
                self.diagnostic_physical = None;
                Ok(())
            }
            ContainedTaskTrace::StabilityBaseline {
                step_index,
                operation_label,
                declaration,
            } => self.record_stability_baseline(step_index, operation_label, declaration),
            ContainedTaskTrace::StabilityComparison {
                step_index,
                operation_label,
                declaration,
                result,
                prior_consecutive_unchanged,
                new_consecutive_unchanged,
                terminal_reason,
            } => self.record_stability_comparison(RuntimeContainedTaskStabilityComparison {
                step_index,
                operation_label,
                declaration,
                result,
                prior_consecutive_unchanged,
                new_consecutive_unchanged,
                terminal_reason,
            }),
            ContainedTaskTrace::StabilityTerminal {
                step_index,
                operation_label,
                reason,
            } => self.record_stability_terminal(step_index, operation_label, reason),
            ContainedTaskTrace::PostAdmissionOcrObservation {
                frame_index,
                observation,
            } => self.record_post_admission_ocr_observation(frame_index, observation),
            ContainedTaskTrace::PostAdmissionOcrComparison { report } => {
                let frames = report.frames_collected();
                let outcome = report.outcome_key().to_string();
                self.record_post_admission_ocr_comparison(report, frames, &outcome, false)
            }
            ContainedTaskTrace::PostAdmissionOcrFields { report } => {
                let frames = report.frames_collected;
                let outcome = report.declaration.outcome_key.clone();
                let personal = report
                    .declaration
                    .fields
                    .iter()
                    .any(|f| f.privacy == actingcommand_contract::OcrFieldPrivacy::Personal);
                self.record_post_admission_ocr_comparison(report, frames, &outcome, personal)
            }
            // Workflow #384 D2-S2: a frame handed to recognition is the last captured frame,
            // handed off before Finalizing and before the run joins any.
            ContainedTaskTrace::ResourceReadingFrame { captured_at } => {
                if self.finalizing.is_some() || self.joined_reading_frames != 0 {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                let (Some(frame_id), Some(frame_captured_at)) =
                    (self.last_frame_id, self.last_frame_captured_at)
                else {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMissing,
                    ));
                };
                if frame_captured_at != captured_at {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMismatch,
                    ));
                }
                self.reading_frames.push((captured_at, frame_id));
                Ok(())
            }
            // Workflow #335 S5b, #384 D2-S2: the readings of the next handed-off frame, joined
            // before Finalizing in hand-off order; the terminal publishes those that held. Each
            // mark that gave no reading is a warning row of the task diagnostic, on its frame.
            ContainedTaskTrace::ResourceReadings {
                captured_at,
                readings,
                unresolved,
            } => {
                if self.finalizing.is_some() {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                let frame_id = self.joined_reading_frame(captured_at)?;
                // Workflow #522 BOOK-RB: where the frame stands among those the run handed over. An
                // instant that is no Unix time fails the run where the reading is published.
                if let Ok(observed_at_unix_ms) = reading_unix_ms(captured_at) {
                    let book = self.control.run_book();
                    for reading in &readings {
                        book.note_own_reading(
                            &reading.fact_key,
                            self.joined_reading_frames,
                            observed_at_unix_ms,
                        );
                    }
                }
                self.joined_reading_frames += 1;
                let recorded = unresolved
                    .iter()
                    .try_for_each(|miss| self.diagnostic_reading_miss(frame_id, miss));
                self.diagnostic_frame = None;
                recorded?;
                // MARK-LOUD: what the run judged of each mark on this frame; a mark's second
                // reading key is the same mark.
                for reading in &readings {
                    self.run_readings.read(
                        ReadingKind::Mark,
                        &reading.declaration.id,
                        &reading.declaration.fact_key,
                    );
                }
                for miss in &unresolved {
                    self.run_readings.missed(
                        ReadingKind::Mark,
                        &miss.declaration.id,
                        &miss.declaration.fact_key,
                        miss.problem,
                    );
                }
                if !readings.is_empty() {
                    self.taken_resource_readings.push(JoinedReadingFrame {
                        captured_at,
                        frame_id,
                        readings,
                    });
                }
                Ok(())
            }
            // Workflow #384 D2-S3: an operation that declares adjustments was confirmed on the
            // frame captured last, right after its step finished; before Finalizing and before
            // the run joins anything. Workflow #522 BOOK-RB: or on an earlier frame of its arrival
            // ([`Self::confirmed_frame`]).
            ContainedTaskTrace::ResourceAdjustmentConfirmed {
                captured_at,
                operation_label,
            } => {
                if self.finalizing.is_some()
                    || self.joined_reading_frames != 0
                    || self.joined_adjustment_confirmations != 0
                {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                if self.last_frame_id.is_none() || self.last_frame_captured_at.is_none() {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMissing,
                    ));
                }
                let step_sequence = self
                    .last_step_finished
                    .as_ref()
                    .filter(|(operation, _)| *operation == operation_label)
                    .map(|(_, sequence)| *sequence);
                let Some((step_sequence, frame_id)) =
                    step_sequence.zip(self.confirmed_frame(captured_at))
                else {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMismatch,
                    ));
                };
                self.adjustment_confirmations
                    .push((captured_at, frame_id, step_sequence));
                // Workflow #522 BOOK-B4b-4a: the attempt it ends was confirmed.
                self.control.run_book().note_adjusted(&operation_label);
                Ok(())
            }
            // Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): an operation a
            // booking counts was confirmed on the frame captured last (BOOK-RB: or on an earlier one of
            // its arrival, [`Self::confirmed_frame`]), right after its step finished, before
            // Finalizing; the run's end books it at that frame's capture instant.
            // Fix round (the review's 4(c); the coordinator's rulings of 12-20, rulings 5 and 8): a
            // confirmation that does not match is the book's alone: the run goes on as it would,
            // its own bookings book nothing and its end tells why (`resource_book_unwritten`).
            ContainedTaskTrace::ResourceBookingConfirmed {
                captured_at,
                operation_label,
            } => {
                let frame_matches = self
                    .last_step_finished
                    .as_ref()
                    .is_some_and(|(operation, _)| *operation == operation_label)
                    && self.confirmed_frame(captured_at).is_some();
                let at_unix_ms = captured_at
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| Outcome::new(SharedCode::SystemClockInvalid))
                    .and_then(|elapsed| {
                        u64::try_from(elapsed.as_millis())
                            .map_err(|_| Outcome::new(HostCode::SystemClockOverflow))
                    });
                let book = self.control.run_book();
                match (self.finalizing.is_some(), frame_matches, at_unix_ms) {
                    (false, true, Ok(at_unix_ms)) => {
                        book.note_confirmation(at_unix_ms, &operation_label);
                    }
                    (true, _, _) => book.note_uncounted(Outcome::new(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    )),
                    (false, false, _) => book.note_uncounted(Outcome::new(
                        HostCode::ContainedTaskResourceReadingFrameMismatch,
                    )),
                    (false, true, Err(unread)) => book.note_uncounted(unread),
                }
                Ok(())
            }
            // Workflow #384 D2-S3: the adjustments of the next confirmation, joined before
            // Finalizing in confirmation order, after every handed-off frame. An amount that gave
            // no reading is a warning row on the confirmation frame; once the last confirmation
            // is joined, the run's adjustments are planned and each one's outcome is a row.
            ContainedTaskTrace::ResourceAdjustments {
                captured_at,
                adjustments,
            } => {
                if self.finalizing.is_some()
                    || self.joined_reading_frames != self.reading_frames.len()
                {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                let frame_id = self.joined_adjustment_frame(captured_at)?;
                self.joined_adjustment_confirmations += 1;
                let recorded = adjustments.iter().try_for_each(|adjustment| {
                    match (adjustment.amount_miss(), &adjustment.declaration.amount) {
                        (Some(miss), Some(amount)) => self.diagnostic_adjustment(
                            frame_id,
                            Some(amount.target_id.as_str()),
                            miss,
                        ),
                        _ => Ok(()),
                    }
                });
                self.diagnostic_frame = None;
                recorded?;
                // MARK-LOUD: what the run judged of each amount on this confirmation; an
                // adjustment that reads its new value from a mark reads no amount.
                for adjustment in &adjustments {
                    let declaration = &adjustment.declaration;
                    match &adjustment.amount {
                        Some(Ok(_)) => self.run_readings.read(
                            ReadingKind::Adjustment,
                            &declaration.id,
                            &declaration.fact_key,
                        ),
                        Some(Err(problem)) => self.run_readings.missed(
                            ReadingKind::Adjustment,
                            &declaration.id,
                            &declaration.fact_key,
                            *problem,
                        ),
                        None => {}
                    }
                }
                self.taken_adjustments.push(adjustments);
                if self.joined_adjustment_confirmations == self.adjustment_confirmations.len() {
                    self.plan_resource_adjustments()?;
                }
                Ok(())
            }
            // Workflow #428 S168-4: a `read_list` step's end check passed on the frame captured
            // last, before Finalizing; the step's list, when it holds, is observed on it.
            ContainedTaskTrace::ListReadingFrame { captured_at } => {
                if self.finalizing.is_some() || self.list_end_frame.is_some() {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                let (Some(frame_id), Some(frame_captured_at)) =
                    (self.last_frame_id, self.last_frame_captured_at)
                else {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMissing,
                    ));
                };
                if frame_captured_at != captured_at {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMismatch,
                    ));
                }
                self.list_end_frame = Some((captured_at, frame_id));
                Ok(())
            }
            // Workflow #428 S168-4: what one `read_list` step read, before Finalizing. A list read
            // whole is kept for the terminal, observed on the frame its end check passed on; a
            // miss is written at once as a warning row of the task diagnostic on the step's last
            // viewport, the frame captured last, and nothing is kept for it.
            ContainedTaskTrace::ListReading {
                declaration,
                captured_at,
                list,
            } => {
                if self.finalizing.is_some() {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingDuplicate,
                    ));
                }
                let end_frame = self.list_end_frame.take();
                // Workflow #482 6b: what is found of this list alone is answered for it.
                self.unkept_list = None;
                match list {
                    Ok(list) => {
                        let Some((end_captured_at, frame_id)) = end_frame else {
                            return Err(resource_reading_breach(
                                HostCode::ContainedTaskResourceReadingFrameMissing,
                            ));
                        };
                        if end_captured_at != captured_at {
                            return Err(resource_reading_breach(
                                HostCode::ContainedTaskResourceReadingFrameMismatch,
                            ));
                        }
                        // Workflow #503 LIST-A: a list that passes over says how many positions
                        // it passed over, a note on the frame it is observed on.
                        if let Some(note) = declaration.passed_over_outcome() {
                            let recorded = self.diagnostic_list_miss(frame_id, note);
                            self.diagnostic_frame = None;
                            recorded?;
                        }
                        let joined = JoinedListReading {
                            captured_at,
                            frame_id,
                            declaration,
                            list,
                        };
                        // Workflow #428 S168-LB1a (LB1-5b): a list read whole whose record is
                        // over the observation's bytes is a miss of the list, written at once on
                        // the frame its end check passed on, the step's last viewport; the run
                        // settles as without it and the key's earlier record stays.
                        if self.list_over_observation_bytes(&joined)? {
                            let miss = ListReadingMiss {
                                problem: ResourceReadingProblem::ListBytesExceeded,
                                count: u32::try_from(joined.list.rows.len()).unwrap_or(u32::MAX),
                            };
                            // Workflow #482 6b: a reading that must be read whole fails its run
                            // on this miss too, once the kernel asks.
                            self.unkept_list = Some(miss);
                            // MARK-LOUD: the list was judged and gave no reading.
                            self.run_readings.missed(
                                ReadingKind::List,
                                &joined.declaration.operation_id,
                                &joined.declaration.fact_key,
                                miss.problem,
                            );
                            let recorded = self
                                .diagnostic_list_miss(frame_id, miss.outcome(&joined.declaration));
                            self.diagnostic_frame = None;
                            return recorded;
                        }
                        // MARK-LOUD: the list was read whole.
                        self.run_readings.read(
                            ReadingKind::List,
                            &joined.declaration.operation_id,
                            &joined.declaration.fact_key,
                        );
                        self.taken_list_readings.push(joined);
                        Ok(())
                    }
                    Err(miss) => {
                        let (Some(frame_id), Some(frame_captured_at)) =
                            (self.last_frame_id, self.last_frame_captured_at)
                        else {
                            return Err(resource_reading_breach(
                                HostCode::ContainedTaskResourceReadingFrameMissing,
                            ));
                        };
                        if frame_captured_at != captured_at {
                            return Err(resource_reading_breach(
                                HostCode::ContainedTaskResourceReadingFrameMismatch,
                            ));
                        }
                        // MARK-LOUD: the list was judged and gave no reading; a list that does
                        // not declare `on_unresolved: warn` then fails its run, which writes
                        // nothing of it.
                        self.run_readings.missed(
                            ReadingKind::List,
                            &declaration.operation_id,
                            &declaration.fact_key,
                            miss.problem,
                        );
                        // Workflow #503 LIST-A: the note of a list that passes over comes before
                        // its miss's warning, on the same frame.
                        if let Some(note) = declaration.passed_over_outcome() {
                            let recorded = self.diagnostic_list_miss(frame_id, note);
                            self.diagnostic_frame = None;
                            recorded?;
                        }
                        let recorded =
                            self.diagnostic_list_miss(frame_id, miss.outcome(&declaration));
                        self.diagnostic_frame = None;
                        recorded
                    }
                }
            }
            ContainedTaskTrace::Finalizing { outcome } => {
                let stability_finalization_invalid = match (
                    self.expected_stability_declaration.as_ref(),
                    self.stability.as_ref(),
                ) {
                    (None, None) => false,
                    (Some(expected), Some(state)) => {
                        &state.declaration != expected
                            || !state.terminal_recorded
                            || state.pending_terminal.is_some()
                    }
                    _ => true,
                };
                let post_admission_ocr_finalization_invalid = if self.expects_post_admission_ocr {
                    // Workflow #390 OUT-1 (FCM O-05): a fields run that passed no field page
                    // has neither an observation nor a report.
                    let no_field_page = self.collects_ocr_fields
                        && self.post_admission_ocr_observations == 0
                        && !self.post_admission_ocr_comparison_recorded;
                    !no_field_page
                        && (self.post_admission_ocr_observations == 0
                            || !self.post_admission_ocr_comparison_recorded)
                } else {
                    self.post_admission_ocr_observations != 0
                        || self.post_admission_ocr_comparison_recorded
                };
                // Workflow #384 D2-S2: a successful run joins every frame it handed off; D2-S3:
                // and every confirmation of adjustments.
                // Workflow #428 S168-4: and its every list end frame with its list.
                let readings_finalization_invalid = outcome == TaskOutcome::Success
                    && (self.joined_reading_frames != self.reading_frames.len()
                        || self.joined_adjustment_confirmations
                            != self.adjustment_confirmations.len()
                        || self.list_end_frame.is_some());
                // RUN-SCOPE (0.12.149), tests only: the test's `Finalizing` finds one step of the
                // run still open, as a kernel that finalized before it finished that step would.
                #[cfg(test)]
                if self
                    .host
                    .finalizing_open_step_for_test
                    .swap(false, Ordering::AcqRel)
                {
                    let Ok(action_id) = self.host.events.issuer().mint_action_id() else {
                        panic!("the test's action id");
                    };
                    self.step_actions
                        .insert(u32::MAX, (action_id, "open".to_owned()));
                }
                // RUN-SCOPE (0.12.149): a breach of the run ([`run_breach`]). The run's
                // `Finalizing` is noted only once it passed, so a run that breached here writes
                // the `Finalizing` its failure terminal needs itself (or keeps the one its first
                // `Finalizing` wrote).
                if self.finalizing.is_some()
                    || !self.step_actions.is_empty()
                    || stability_finalization_invalid
                    || post_admission_ocr_finalization_invalid
                    || readings_finalization_invalid
                {
                    return Err(run_breach(
                        HostCode::ContainedTaskFinalizingStateInvalid,
                        ContractLocation::RunContainedTask,
                    ));
                }
                // REC-CONTENT (C1): the `Finalizing` is noted once its record is written, so a run
                // whose record the content check refused writes the one its failure terminal
                // needs itself.
                self.append_task(
                    EventSeverity::Info,
                    self.links(),
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::Finalizing {
                            task_result: outcome,
                        },
                        AuditInput::new(),
                    ),
                    ContractLocation::RunContainedTask,
                )?;
                self.finalizing = Some(outcome);
                Ok(())
            }
        }
    }
}

fn contained_task_step_action(
    steps: &BTreeMap<u32, (IssuedActionId, String)>,
    step_index: u32,
    operation_label: &str,
) -> Result<IssuedActionId, RequestFailure> {
    steps
        .get(&step_index)
        .filter(|(_, expected)| expected == operation_label)
        .map(|(action_id, _)| *action_id)
        .ok_or_else(|| {
            run_breach(
                HostCode::ContainedTaskStepIdentityMismatch,
                ContractLocation::RunContainedTask,
            )
        })
}

pub(super) struct RuntimeArtifactEventSink<'a> {
    pub(super) ledger: &'a GlobalLedger,
    pub(super) events: &'a RuntimeEvents,
}

#[cfg(test)]
struct FailingContainedTaskStabilityEventSink;

#[cfg(test)]
impl ArtifactEventSink for FailingContainedTaskStabilityEventSink {
    fn append(&mut self, _draft: EventDraft) -> ArtifactStoreResult<()> {
        Err(ArtifactStoreError::fatal(
            "contained_task_stability_event_append_injected_failure",
            "append_contained_task_stability_artifact_event",
            "injected test failure",
        ))
    }
}

impl ArtifactEventSink for RuntimeArtifactEventSink<'_> {
    fn append(&mut self, draft: EventDraft) -> ArtifactStoreResult<()> {
        let sanitized = self.events.sanitize(draft).map_err(|error| {
            ArtifactStoreError::fatal(
                "artifact_event_sanitize_failed",
                "append_runtime_artifact_event",
                error.to_string(),
            )
        })?;
        self.ledger.append(sanitized).map(|_| ()).map_err(|error| {
            ArtifactStoreError::fatal(
                "artifact_event_append_failed",
                "append_runtime_artifact_event",
                error.to_string(),
            )
        })
    }
}

/// #479 TPL-ALLOW: `templates` holds the template allowance of the instance `instance_alias`
/// (`HostShared::instance_templates`), which the prepared task judges every template comparison
/// under; Workflow #392 DA-V: and the instance's template variants, which it reads its templates
/// for.
pub(super) fn prepare_contained_task(
    instance_alias: &str,
    request: &ContainedTaskRequest,
    vision_provider: Option<Arc<dyn RecognitionVisionProvider>>,
    deadline: Instant,
    templates: &InstanceTemplates,
) -> Result<PreparedContainedTask, RequestFailure> {
    let path = contained_task_package_path(request)?;
    // Workflow #336 PKG-S1/PKG-S5 (option 丙): the path chooses the loader and admission is
    // structural only; the package is named by its path alone.
    PreparedContainedTask::load_path(instance_alias, path, vision_provider, deadline)
        .map(|prepared| templates.task(prepared))
        .map_err(contained_task_declaration_failure)
}

/// The package path a contained-task request names, refused unless it is absolute.
fn contained_task_package_path(request: &ContainedTaskRequest) -> Result<&Path, RequestFailure> {
    let path = Path::new(request.package_path());
    if !path.is_absolute() {
        return Err(contained_task_package_failure(
            HostCode::ContainedTaskPathNotAbsolute,
        ));
    }
    Ok(path)
}

/// Workflow #385 MEM-1 (ADD §1.6, register P8): how long a run's package took to load and the
/// bytes it holds in memory; the run's task timing evidence carries both. Workflow #463 CH-1
/// (register §1.455): and the content hash the admission measured on the bytes it read, which
/// the run's admission record carries (`PackageAdmitted.content_hash`); `None` when the
/// admission measured none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PackageLoad {
    pub(super) elapsed_ms: u64,
    pub(super) bytes: u64,
    pub(super) content_hash: Option<String>,
}

/// [`prepare_contained_task`] with the package load it measured (Workflow #385 MEM-1): the same
/// admission by path, with the same recorded reference, through the kernel's
/// `PreparedContainedTask::load_path` twin that also answers the admitted bundle's resident
/// bytes.
pub(super) fn prepare_measured_contained_task(
    instance_alias: &str,
    request: &ContainedTaskRequest,
    vision_provider: Option<Arc<dyn RecognitionVisionProvider>>,
    deadline: Instant,
    templates: &InstanceTemplates,
) -> Result<(PreparedContainedTask, PackageLoad), RequestFailure> {
    prepare_measured_naming_refusal(
        instance_alias,
        request,
        vision_provider,
        deadline,
        templates,
    )
    .map_err(|(failure, _)| failure)
}

/// Workflow #386 SR-3: what a refused package admission names for the suspension rule: the
/// refusal's registered code and the `package_id` the package's control declares.
pub(super) struct RefusedPackage {
    pub(super) code: Code,
    pub(super) package_id: String,
}

/// A measured load: the prepared task and how its package was read.
pub(super) type MeasuredLoad = (PreparedContainedTask, PackageLoad);

/// A refused measured load: the request failure and, when known, the refused package.
pub(super) type MeasuredRefusal = (RequestFailure, Option<Box<RefusedPackage>>);

/// [`prepare_measured_contained_task`], whose refusal also names the refused package when the
/// kernel read its `package_id` and the refusal's code is registered (Workflow #386 SR-3: a
/// scheduled run's preparation suspends it at a suspend code).
pub(super) fn prepare_measured_naming_refusal(
    instance_alias: &str,
    request: &ContainedTaskRequest,
    vision_provider: Option<Arc<dyn RecognitionVisionProvider>>,
    deadline: Instant,
    templates: &InstanceTemplates,
) -> Result<MeasuredLoad, MeasuredRefusal> {
    let path = contained_task_package_path(request).map_err(|failure| (failure, None))?;
    // Workflow #336 PKG-S1/PKG-S5 (option 丙): the path chooses the loader and admission is
    // structural only; the package is named by its path alone. Workflow #463 CH-1: the
    // admission also measures the content hash of what it read, once, on the bytes in memory;
    // it is recorded with the run's admission and compared with nothing.
    let started = Instant::now();
    let (prepared, bytes, content_hash) = PreparedContainedTask::load_path_with_resident_bytes(
        instance_alias,
        path,
        vision_provider,
        deadline,
    )
    .map_err(|error| {
        let refused = Code::relayed(error.code().as_str())
            .zip(error.package_id().map(str::to_owned))
            .map(|(code, package_id)| Box::new(RefusedPackage { code, package_id }));
        (contained_task_declaration_failure(error), refused)
    })?;
    let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    Ok((
        // #479 TPL-ALLOW: the instance's template allowance; Workflow #392 DA-V: and its template
        // variants.
        templates.task(prepared),
        PackageLoad {
            elapsed_ms,
            bytes,
            content_hash,
        },
    ))
}

/// Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black picture"):
/// whether `failure`, a run's failed capture, saw no picture this time: its backend refused the
/// picture it took as no frame (`FrameRefusal`, an all-black picture), nothing of the failure is
/// unconfirmed (the kernel kept the session and nothing was fenced), and it fails the run
/// non-fatally. Only that mark is taken so; every other capture failure, and one with the mark
/// beside an unconfirmed resource, is not. Fix round 1 (the coordinator's ruling 7 of 12-05): a
/// navigation hop's arrival wait takes it too (`navigation::await_listed_page`).
pub(super) fn saw_no_picture(failure: &RequestFailure) -> bool {
    !failure.poison_runtime
        && !failure.error.is_fatal()
        && failure.error.diagnostics().frame_refused().is_some()
        && failure.error.lifecycle.resource_quiescence != Some(ResourceQuiescence::Unconfirmed)
}

/// Whether `failure` is the refusal of an input the instance's input does not perform, nothing sent:
/// an external step's proxy answers it `unsupported`, and since 0.12.188 a back key on a screen no page
/// is recognised on is passed over by it.
pub(super) fn input_not_performed(failure: &RequestFailure) -> bool {
    matches!(failure.state, RuntimeReceiptState::Denied)
        && spelled(
            failure.error.code(),
            &[
                HostCode::NemuInputCapabilityUnsupported.code(),
                HostCode::InputKeyUnsupported.code(),
            ],
        )
}

fn contained_task_declaration_failure(
    error: actingcommand_execution_kernel::ContainedTaskError,
) -> RequestFailure {
    let mut refused = RuntimeHostError::relayed_request(
        error.code().as_str(),
        ContractLocation::RunContainedTask.as_str(),
        RuntimeErrorCode::PackageInvalid,
    );
    // Workflow #386 SR-1: `recognition_sample_budget_invalid` keeps its `required_ms`,
    // `limit_ms` and `pack_operation_id` on the refusal.
    if error.has_values() {
        let values = error.outcome();
        refused =
            refused.with_outcome_values(|_| values.operation(ContractLocation::RunContainedTask));
    }
    let mut failure = RequestFailure::request(refused, RuntimeReceiptState::Denied, None);
    if let Some(detail) = resource_reading_failure_detail(error.code().as_str(), error.detail()) {
        let refused = *failure.error;
        failure.error = Box::new(refused.with_native_detail(detail));
    }
    if let Some(issue) = error.declaration_issue() {
        // Declaration parsing happens only after the package was read. Workflow #336 PKG-S2
        // (option 丙): the package is named by the `package_id` its control declares, when
        // preparation read one; no package digest is recorded.
        failure.error.lifecycle.resource_declaration = Some(Box::new(
            actingcommand_contract::ResourceDeclarationRejection {
                package_label: error.declaration_package().map(str::to_owned),
                program_version: format!(
                    "actingcommand-runtime-host/{}",
                    env!("CARGO_PKG_VERSION")
                ),
                issue: issue.clone(),
            },
        ));
    }
    failure
}

fn contained_task_package_failure(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            ContractLocation::RunContainedTask,
            RuntimeErrorCode::PackageInvalid,
        ),
        RuntimeReceiptState::Denied,
        None,
    )
}

/// Workflow #369 S3a: a host package run's own request did not validate (an invariant).
/// RUN-SCOPE (0.12.149; H2): the host's state of that run alone, a breach of the run
/// ([`run_breach`]).
fn startup_package_request_invalid() -> RequestFailure {
    run_breach(
        HostCode::StartupPackageRequestInvalid,
        HostLocation::RunStartupPackage,
    )
}

/// Types a startup package admission refusal (slice #316-B3): a locator that does not exist
/// is `startup_package_missing`, every other refusal `startup_package_admission_failed`; the
/// underlying admission code stays attached as the related failure. The resource declaration
/// rejection, when there is one, travels with it. Workflow #336 PKG-S1: every locator is read
/// by its path, so a missing one is containment's `content_directory_missing`.
fn startup_package_admission_failure(mut failure: RequestFailure) -> RequestFailure {
    if failure.poison_runtime || failure.error.is_fatal() {
        return failure;
    }
    let code = if failure.error.code()
        == actingcommand_pack_containment::PackContainmentCode::ContentDirectoryMissing.as_str()
    {
        HostCode::StartupPackageMissing
    } else {
        HostCode::StartupPackageAdmissionFailed
    };
    let mut error = RuntimeHostError::request(
        code,
        HostLocation::RunStartupPackage,
        RuntimeErrorCode::PackageInvalid,
    )
    .with_related_failure("package_admission", &failure.error);
    error.lifecycle.resource_declaration = failure.error.lifecycle.resource_declaration.take();
    failure.error = Box::new(error);
    failure
}

/// Since 0.12.193: the effects the run's own package completed, in ledger order: the step index and
/// the operation of each `EffectCompleted` recorded while no layer of the run was open. Every
/// package that runs as a layer (a prerequisite, return-home, navigation, entry recovery or
/// interrupt package) has its `EntryRecoveryPackageAdmitted` recorded before its first step and its
/// `EntryRecoveryCompleted` or `EntryRecoveryFailed` after its last, an interrupt layer's inside the
/// step or the layer it interrupts, so a step is the innermost open layer's, and the run's own
/// package's when none is open (`contracts/linear-steps.md`, "Ledger"). An operation's name says
/// nothing of whose step it is: two packages may name their steps alike. `None` when the records of
/// the layers do not pair up, so that whose the steps are is not known; a run that succeeded closed
/// each layer it opened.
fn own_completed_effects(events: &[PersistedEvent]) -> Option<Vec<(u32, &str)>> {
    let mut open_layers = 0_u32;
    let mut effects = Vec::new();
    for event in events {
        let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
            continue;
        };
        match payload.fact() {
            TaskSemanticFact::EntryRecoveryPackageAdmitted { .. } => {
                open_layers = open_layers.checked_add(1)?;
            }
            TaskSemanticFact::EntryRecoveryCompleted { .. }
            | TaskSemanticFact::EntryRecoveryFailed { .. } => {
                open_layers = open_layers.checked_sub(1)?;
            }
            TaskSemanticFact::EffectCompleted {
                step_index,
                operation_label,
                ..
            } if open_layers == 0 => effects.push((*step_index, operation_label.as_str())),
            _ => {}
        }
    }
    (open_layers == 0).then_some(effects)
}

#[allow(clippy::too_many_arguments)]
fn select_scheduling_disposition(
    events: &[PersistedEvent],
    outcome: TaskOutcome,
    final_page: Option<&str>,
    executed_steps: Option<u32>,
    own_executed_steps: Option<u32>,
    contract: Option<&(String, SchedulingOutcomeDeclaration)>,
    selected_outcome_key: Option<&str>,
    designated_effect_caps: &[DesignatedEffectCap],
) -> Result<Option<SchedulingDisposition>, RequestFailure> {
    let Some((game, declaration)) = contract else {
        if selected_outcome_key.is_some() {
            return Err(scheduling_outcome_failure(
                HostCode::ContainedTaskOutcomeDeclarationMissing,
            ));
        }
        return Ok(None);
    };
    if outcome != TaskOutcome::Success {
        return Err(scheduling_outcome_failure(
            HostCode::ContainedTaskOutcomeRequiresSuccess,
        ));
    }
    let executed_steps = executed_steps
        .ok_or_else(|| scheduling_outcome_failure(HostCode::ContainedTaskOutcomeProgressMissing))?;
    let final_page = final_page.ok_or_else(|| {
        scheduling_outcome_failure(HostCode::ContainedTaskOutcomeTerminalPageMissing)
    })?;
    // The completed effects of every designated operation (Workflow #390 OUT-2: of each member
    // of a designated effect set), in ledger order. Since 0.12.193: of the steps of the run's own
    // package, which declares them, alone. A layer's step of the same name completes none of them,
    // so all that is read below (the count, its bounds, the condition the mapping is taken by, the
    // evidence recorded) is of the own package's steps.
    let own_effects = if declaration.has_designated_effect() {
        own_completed_effects(events).ok_or_else(|| {
            scheduling_outcome_failure(HostCode::ContainedTaskOutcomeProgressMissing)
        })?
    } else {
        Vec::new()
    };
    let effects_of = |designated: &str| {
        own_effects
            .iter()
            .filter(|(_, operation_label)| *operation_label == designated)
            .map(|(step_index, operation_label)| (*step_index, (*operation_label).to_owned()))
            .collect::<Vec<_>>()
    };
    let member_effects = declaration
        .designated_operations()
        .into_iter()
        .map(effects_of)
        .collect::<Vec<_>>();
    let designated_effects = member_effects.concat();
    if designated_effects
        .iter()
        .any(|(step_index, _)| *step_index >= executed_steps)
    {
        return Err(scheduling_outcome_failure(
            HostCode::ContainedTaskOutcomeEffectOutsideExecutedSteps,
        ));
    }
    // The one designated operation completes at most once; a member of a set at most once per
    // step and at most as often as the cap its run held it to.
    let tallies = match declaration.designated_effects() {
        None => {
            if designated_effects.len() > 1 {
                return Err(scheduling_outcome_failure(
                    HostCode::ContainedTaskOutcomeDesignatedEffectDuplicate,
                ));
            }
            None
        }
        Some(members) => {
            if designated_effect_caps.len() != members.len()
                || members
                    .iter()
                    .zip(designated_effect_caps)
                    .any(|(member, cap)| member.operation_id() != cap.operation_id)
            {
                return Err(scheduling_outcome_failure(
                    HostCode::ContainedTaskOutcomeProgressMissing,
                ));
            }
            let mut tallies = Vec::with_capacity(members.len());
            for (effects, cap) in member_effects.iter().zip(designated_effect_caps) {
                let steps = effects
                    .iter()
                    .map(|(step_index, _)| *step_index)
                    .collect::<BTreeSet<_>>();
                let count = u32::try_from(effects.len()).unwrap_or(u32::MAX);
                if steps.len() != effects.len() || count > cap.max_repeats {
                    return Err(scheduling_outcome_failure(
                        HostCode::ContainedTaskOutcomeDesignatedEffectDuplicate,
                    ));
                }
                tallies.push((cap.operation_id.clone(), count, cap.max_repeats));
            }
            Some(tallies)
        }
    };
    // Workflow #411 A23: the run's own package's steps choose the rule. A run whose package
    // dispatched none is judged on its last recognition whatever steps its prerequisite,
    // return-home, navigation, entry recovery or interrupt layers ran: their pages are never
    // compared with its terminal pages. With one or more, step `executed_steps - 1` is the
    // package's own last step (its layer ends after the other layers' steps). Without its own
    // count (`None`) the run's total decides, as before.
    if executed_steps == 0 || own_executed_steps == Some(0) {
        let observed_page = events.iter().rev().find_map(|event| {
            let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
                return None;
            };
            let TaskSemanticFact::RecognitionCompleted {
                matched_page: Some(page),
                ..
            } = payload.fact()
            else {
                return None;
            };
            Some(page.as_str())
        });
        if observed_page.is_none_or(|page| !page_anchor_matches(game, page, final_page)) {
            return Err(scheduling_outcome_failure(
                HostCode::ContainedTaskOutcomeFinalObservationMissing,
            ));
        }
    } else {
        let final_step = executed_steps - 1;
        let semantic_facts = events.iter().filter_map(|event| {
            let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
                return None;
            };
            Some((event.sequence(), payload.fact()))
        });
        // A retried step records one StepFinished per attempt; judge only the last attempt.
        let last_attempt_started = semantic_facts
            .clone()
            .filter_map(|(sequence, fact)| {
                matches!(
                    fact,
                    TaskSemanticFact::StepStarted { step_index, .. } if *step_index == final_step
                )
                .then_some(sequence)
            })
            .max();
        let final_steps = semantic_facts
            .filter_map(|(sequence, fact)| {
                let TaskSemanticFact::StepFinished {
                    step_index,
                    page_label,
                    ..
                } = fact
                else {
                    return None;
                };
                (*step_index == final_step
                    && last_attempt_started.is_none_or(|started| sequence > started))
                .then_some(page_label.as_str())
            })
            .collect::<Vec<_>>();
        let [observed_page] = final_steps.as_slice() else {
            return Err(scheduling_outcome_failure(
                HostCode::ContainedTaskOutcomeFinalStepNotUnique,
            ));
        };
        if !page_anchor_matches(game, observed_page, final_page) {
            return Err(scheduling_outcome_failure(
                HostCode::ContainedTaskOutcomeFinalPageConflict,
            ));
        }
    }
    for (step_index, operation_label) in &designated_effects {
        // Same last-attempt rule as the final step: earlier attempts' StepFinished are ignored.
        let last_attempt_started = events
            .iter()
            .filter(|event| {
                let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
                    return false;
                };
                matches!(
                    payload.fact(),
                    TaskSemanticFact::StepStarted {
                        step_index: started_step,
                        ..
                    } if started_step == step_index
                )
            })
            .map(PersistedEvent::sequence)
            .max();
        let lifecycle_count = events
            .iter()
            .filter(|event| {
                let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload() else {
                    return false;
                };
                last_attempt_started.is_none_or(|started| event.sequence() > started)
                    && matches!(
                        payload.fact(),
                        TaskSemanticFact::StepFinished {
                            step_index: completed_step,
                            operation_label: completed_operation,
                            ..
                        } if completed_step == step_index && completed_operation == operation_label
                    )
            })
            .count();
        if lifecycle_count != 1 {
            return Err(scheduling_outcome_failure(
                HostCode::ContainedTaskOutcomeDesignatedStepNotUnique,
            ));
        }
    }
    let effect = match (tallies, designated_effects.as_slice()) {
        // Workflow #390 OUT-2: a set's run records every member's count and cap.
        (Some(tallies), _) => SchedulingEffectEvidence::DesignatedEffects {
            effects: tallies
                .into_iter()
                .map(|(operation, count, max_repeats)| {
                    DesignatedEffectTally::new(operation, count, max_repeats)
                })
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| {
                    RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                        HostCode::ContainedTaskOutcomeDispositionInvalid,
                        HostLocation::AppendContainedTaskTerminal,
                        RuntimeErrorCode::RuntimeHalted,
                    ))
                })?,
        },
        (None, [(step_index, operation_label)]) => {
            SchedulingEffectEvidence::DesignatedEffectCompleted {
                step_index: *step_index,
                operation_label: operation_label.clone(),
            }
        }
        (None, _) => SchedulingEffectEvidence::NoDesignatedEffect,
    };
    let mapping = disposition_mapping(
        declaration,
        (game, final_page),
        effect.condition(),
        selected_outcome_key,
    )
    .map_err(scheduling_outcome_failure)?;
    SchedulingDisposition::new(mapping.outcome_key(), effect)
        .map(Some)
        .map_err(|_| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ContainedTaskOutcomeDispositionInvalid,
                HostLocation::AppendContainedTaskTerminal,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })
}

/// The one mapping of `declaration` a run that finished on `final_page` (of `game`) under the effect
/// condition `condition` takes, the kernel's key `selected_outcome_key` checked against it. Workflow
/// #482 K1-S2 (`contracts/selection-graph.md`, "A second key for a passed-over end"): a run whose
/// kernel key is an `uncertain` mapping's (a select step's `passed_over_key`) is matched among the
/// `uncertain` mappings, every other run among the others, so the two ends of one page each find
/// their own; no member is added between the kernel and the host.
fn disposition_mapping<'d>(
    declaration: &'d SchedulingOutcomeDeclaration,
    (game, final_page): (&str, &str),
    condition: actingcommand_contract::SchedulingEffectCondition,
    selected_outcome_key: Option<&str>,
) -> Result<&'d actingcommand_contract::SchedulingOutcomeMapping, HostCode> {
    let uncertain = selected_outcome_key.is_some_and(|selected| {
        declaration
            .mappings()
            .iter()
            .any(|mapping| mapping.uncertain() && mapping.outcome_key() == selected)
    });
    let matching = declaration
        .mappings()
        .iter()
        .filter(|mapping| {
            mapping.effect() == condition
                && mapping.uncertain() == uncertain
                && mapping
                    .terminal_pages()
                    .iter()
                    .any(|page| page_anchor_matches(game, final_page, page))
        })
        .collect::<Vec<_>>();
    let [mapping] = matching.as_slice() else {
        return Err(if matching.is_empty() {
            HostCode::ContainedTaskOutcomeMappingMissing
        } else {
            HostCode::ContainedTaskOutcomeMappingConflict
        });
    };
    if selected_outcome_key.is_some_and(|selected| selected != mapping.outcome_key()) {
        return Err(HostCode::ContainedTaskOutcomeComparisonConflict);
    }
    Ok(*mapping)
}

// Workflow #482 K1-S2 (`contracts/selection-graph.md`, "A second key for a passed-over end"): a
// list page mapped twice, `card_absent` and `card_unsure` (`uncertain`), and a detail page mapped
// `card_found`. A run that finished on the list with the kernel's key `card_unsure` takes the
// uncertain mapping, one with `card_absent` the other; a run on the detail page without a kernel
// key takes `card_found`; the uncertain key on the detail page has no mapping of its kind
// (`contained_task_outcome_mapping_missing`), and the ordinary key there is not its mapping's
// (`contained_task_outcome_comparison_conflict`). Every name is made up.
#[cfg(test)]
#[test]
fn k1s2_the_host_matches_an_uncertain_end_among_the_uncertain_mappings() {
    let declaration: SchedulingOutcomeDeclaration = serde_json::from_value(serde_json::json!({
        "mappings": [
            {"outcome_key": "card_found", "effect": "no_designated_effect",
             "terminal_pages": ["detail"]},
            {"outcome_key": "card_absent", "effect": "no_designated_effect",
             "terminal_pages": ["list"]},
            {"outcome_key": "card_unsure", "effect": "no_designated_effect",
             "terminal_pages": ["list"], "uncertain": true}
        ]
    }))
    .expect("the declaration reads");
    declaration
        .validate()
        .expect("two mappings of one page, one of each kind");
    let key = |final_page: &str, selected: Option<&str>| {
        disposition_mapping(
            &declaration,
            ("neutral", final_page),
            actingcommand_contract::SchedulingEffectCondition::NoDesignatedEffect,
            selected,
        )
        .map(|mapping| mapping.outcome_key().to_owned())
    };
    assert_eq!(
        key("neutral/list", Some("card_unsure")),
        Ok("card_unsure".to_owned())
    );
    assert_eq!(
        key("neutral/list", Some("card_absent")),
        Ok("card_absent".to_owned())
    );
    assert_eq!(key("neutral/detail", None), Ok("card_found".to_owned()));
    assert_eq!(
        key("neutral/detail", Some("card_unsure")),
        Err(HostCode::ContainedTaskOutcomeMappingMissing)
    );
    assert_eq!(
        key("neutral/detail", Some("card_absent")),
        Err(HostCode::ContainedTaskOutcomeComparisonConflict)
    );
}

fn scheduling_outcome_failure(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            HostLocation::AppendContainedTaskTerminal,
            RuntimeErrorCode::BackendOperationFailed,
        ),
        RuntimeReceiptState::Failed,
        None,
    )
}

pub(super) const fn task_outcome_severity(outcome: TaskOutcome) -> EventSeverity {
    match outcome {
        TaskOutcome::Success => EventSeverity::Info,
        TaskOutcome::Failure => EventSeverity::Error,
        TaskOutcome::Cancelled => EventSeverity::Warning,
    }
}

pub(super) const fn task_outcome_event_type(outcome: TaskOutcome) -> EventType {
    match outcome {
        TaskOutcome::Success => EventType::TaskCompleted,
        TaskOutcome::Failure => EventType::TaskFailed,
        TaskOutcome::Cancelled => EventType::TaskCancelled,
    }
}

fn contained_task_replay_denied(code: impl Into<Code>) -> RequestFailure {
    RequestFailure::request(
        RuntimeHostError::request(
            code,
            HostLocation::RecoverContainedTask,
            RuntimeErrorCode::ProtocolInvalid,
        ),
        RuntimeReceiptState::Denied,
        None,
    )
}

/// #412 Lab B-3 S2 (design §2.3, decision Q9): a Lab operation's attempts draw from seeds of
/// this derivation too.
pub(super) fn contained_task_sampling_seed<T: serde::Serialize>(
    value: &T,
) -> RuntimeHostResult<u64> {
    let bytes = serde_json::to_vec(value).map_err(|_| {
        RuntimeHostError::fatal(
            HostCode::ContainedTaskSamplingSeedEncodeFailed,
            HostLocation::DeriveContainedTaskSamplingSeed,
            RuntimeErrorCode::RuntimeHalted,
        )
    })?;
    let digest = Sha256::digest(bytes);
    let mut seed = [0_u8; 8];
    seed.copy_from_slice(&digest[..8]);
    Ok(u64::from_be_bytes(seed))
}

/// RUN-SCOPE (0.12.149): a seed of one run whose input to the derivation would not encode, a
/// breach of that run ([`run_breach`], `contained_task_sampling_seed_encode_failed`). A Lab
/// operation's seeds keep their own handling (`contained_task_sampling_seed`).
fn sampling_seed_unencoded() -> RequestFailure {
    run_breach(
        HostCode::ContainedTaskSamplingSeedEncodeFailed,
        HostLocation::DeriveContainedTaskSamplingSeed,
    )
}

pub(crate) fn require_contained_task_sampling_run_seed(
    run_seed: Option<u64>,
) -> RuntimeHostResult<u64> {
    run_seed.ok_or_else(|| {
        RuntimeHostError::fatal(
            HostCode::ContainedTaskSamplingSeedMissing,
            HostLocation::DeriveContainedTaskActionSeed,
            RuntimeErrorCode::RuntimeHalted,
        )
    })
}

impl HostShared {
    /// RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P4): a breach of one run's own
    /// account, `error` ([`run_breach`]), of the run of request `request_id` on the instance
    /// `instance_alias`, ends only that run, so it is told: one warning
    /// `contained_task_breach_contained` (the breach's code as `failure_code`, its operation, the
    /// instance's alias and the run's request), a `runtime.failed` record under `links`, the run's,
    /// handed to the daemon's log too. The run's terminal keeps the breach's own code. A record the
    /// ledger refused is that refusal, which stops the Runtime as any refused record does.
    pub(super) fn warn_run_breach(
        &self,
        error: &RuntimeHostError,
        instance_alias: &str,
        request_id: RequestId,
        links: EventLinksDraft,
    ) -> Result<(), RequestFailure> {
        let operation: Location = Location::relayed(error.operation())
            .unwrap_or_else(|| ContractLocation::RunContainedTask.into());
        let failure_code = Code::relayed(error.code()).unwrap_or_else(|| {
            actingcommand_contract::codes::ContractCode::OutcomeRelayUnregistered.code()
        });
        let outcome = Outcome::new(HostCode::ContainedTaskBreachContained)
            .operation(operation)
            .failure_code(failure_code)
            .alias(instance_alias)
            .request_id(crate::failure_identity::identifier_text(&request_id));
        // RUN-SCOPE fix round 1 (U3), tests only: the ledger refuses this warning, as it refuses a
        // record it cannot write.
        #[cfg(test)]
        if self
            .breach_warning_refusal_for_test
            .swap(false, Ordering::AcqRel)
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    crate::codes::test_spellings::TestCode::RunBreachWarningInjectedRefusal,
                    crate::codes::test_spellings::TestLocation::InjectTestRunBreach,
                    RuntimeErrorCode::LedgerFailure,
                ),
            ));
        }
        self.append_event(
            EventSeverity::Warning,
            EventSource::Runtime,
            OriginModule::Runtime,
            EventActor::Runtime,
            links,
            RuntimePayloadDraft::failed(
                DiagnosticCode::RuntimeDiagnostic,
                EffectDisposition::NotPerformed,
                outcome.clone(),
                DiagnosticDetailDraft::new(
                    "contained_task",
                    operation,
                    "runtime_host",
                    operation.as_str(),
                ),
                AuditInput::new(),
            ),
        )?;
        self.fatal.report_warning(&outcome);
        Ok(())
    }

    /// RUN-SCOPE (0.12.149), tests only: runs the hook a test set for the next run of the instance
    /// `instance_alias` (`RuntimeHost::before_run_kernel_for_test`) on `runtime`, that run's run
    /// object; a hook set for another instance stays.
    #[cfg(test)]
    fn run_before_kernel_for_test(
        &self,
        instance_alias: &str,
        runtime: &mut RuntimeContainedTask<'_>,
    ) {
        let hook = {
            let mut slot = self
                .run_object_hook_for_test
                .lock()
                .expect("the run object hook of the tests");
            match slot.take() {
                Some((alias, hook)) if alias == instance_alias => Some(hook),
                other => {
                    *slot = other;
                    None
                }
            }
        };
        if let Some(hook) = hook {
            hook(&mut RunObjectForTest { run: runtime });
        }
    }

    /// LEASE-GONE (the coordinator's ruling of 12-10, test 3), tests only: asks the run executing on
    /// `instance_id` to stop at its next checkpoint, as its client's cancel asks it (`pause`
    /// false, `ClientRequested`) or an instance pause's drain does (`pause` true,
    /// `PausedByOperator`); a run already ending for another reason keeps it. `false` when no run
    /// executes there.
    #[cfg(test)]
    pub(super) fn stop_executing_run_for_test(
        &self,
        instance_id: InstanceId,
        pause: bool,
    ) -> RuntimeHostResult<bool> {
        let control = lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
            .values()
            .find(|control| control.instance_id == instance_id && control.lease().is_some())
            .cloned();
        let Some(control) = control else {
            return Ok(false);
        };
        if pause {
            let _ = control.request_pause_cancel();
        } else {
            control.request_cancel();
        }
        Ok(true)
    }

    /// RUN-SCOPE fix round 1 (U1), tests only: an identifier issued now while a test watches the
    /// identifiers host package runs issue (`RuntimeHost::watch_held_package_identifiers_for_test`);
    /// nothing is issued otherwise.
    #[cfg(test)]
    fn held_package_probe_for_test(&self) -> Option<ActionId> {
        let watched = self
            .held_package_windows_for_test
            .lock()
            .expect("the identifier windows of the tests")
            .is_some();
        if !watched {
            return None;
        }
        self.events
            .issuer()
            .mint_action_id()
            .ok()
            .map(|id| *id.transport())
    }

    /// RUN-SCOPE fix round 1 (U1), tests only: keeps the window from `entered`, issued as a host
    /// package run began, to an identifier issued now, just before the run executes.
    #[cfg(test)]
    fn note_held_package_window_for_test(&self, entered: Option<ActionId>) {
        let (Some(entered), Some(left)) = (entered, self.held_package_probe_for_test()) else {
            return;
        };
        if let Some(windows) = self
            .held_package_windows_for_test
            .lock()
            .expect("the identifier windows of the tests")
            .as_mut()
        {
            windows.push((entered, left));
        }
    }

    /// RUN-SCOPE (P1, P4): `failure`, met while the run of request `request_id` on the instance
    /// `instance_alias` was prepared or its deadline derived, before it executes: a breach of the
    /// run ([`run_breach`]) is told once under `links` (`Self::warn_run_breach`) and returned, a
    /// warning the ledger refused in its place; any other failure is returned as it is. The run
    /// ends with it as with any of its refusals before it executes.
    fn told_breach(
        &self,
        failure: RequestFailure,
        instance_alias: &str,
        request_id: RequestId,
        links: EventLinksDraft,
    ) -> RequestFailure {
        if !is_run_breach(&failure) {
            return failure;
        }
        match self.warn_run_breach(&failure.error, instance_alias, request_id, links) {
            Ok(()) => failure,
            Err(warning) => warning,
        }
    }

    /// CTX (the coordinator's ruling of 12-10, X1, X2): a check of the scheduling context
    /// `context` against the run it dispatches (its request's operation and identity, the
    /// instance its lease names, the package path its procedure's binding locates, the run's own
    /// request, and, fix round 1 (V13), the instance the run's prepared execution was admitted on)
    /// that failed with `code`, before any device read or write. Only that run is refused, as a
    /// breach of its own account ([`run_breach`]: its code, not severe, at
    /// `run_scheduled_contained_task`), with no terminal: its settlement releases the dispatch's
    /// lease and records the failure, `recoverable`, as for the run's other refusals before it
    /// executes; nothing latches. One warning tells of it (`contained_task_breach_contained`,
    /// `Self::told_breach`) under the dispatch's run links, with the dispatch's alias and its
    /// admission's request. Links that cannot be built are the Runtime's failure: the dispatch's
    /// request no longer validates (its admission validated it, and the validation is
    /// deterministic, so no path is known to reach it), or no action identifier can be issued.
    fn refuse_policy_run_context(
        &self,
        context: &PolicyRunContext,
        code: HostCode,
    ) -> RequestFailure {
        let refused = run_breach(code, HostLocation::RunScheduledContainedTask);
        match self.policy_run_event_links(context) {
            Ok(links) => self.told_breach(
                refused,
                context.instance_alias(),
                context.admission_request_id(),
                links,
            ),
            Err(error) => RequestFailure::poison_without_terminal(error),
        }
    }

    /// RUN-SCOPE (0.12.149; H3): a run's deadline as received, now plus its response deadline
    /// `response_deadline_ms`; a sum beyond `u64` is a breach of the run ([`run_breach`],
    /// `contained_task_deadline_overflow`), a clock that failed the Runtime's.
    fn run_receipt_deadline(&self, response_deadline_ms: u64) -> Result<u64, RequestFailure> {
        self.monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?
            .checked_add(response_deadline_ms)
            .ok_or_else(|| {
                run_breach(
                    HostCode::ContainedTaskDeadlineOverflow,
                    HostLocation::DeriveContainedTaskDeadline,
                )
            })
    }

    /// Workflow #406 T12 (plan Q15, Q16): where a single-region press of a run on
    /// `instance_alias` lands among its `candidates` in the box `region`, chosen by the
    /// instance's landing history and recorded in it as the newest use, within the
    /// `touch.history` keys in effect. Policy and direct runs of the instance share the history.
    /// Its lock is a leaf; it is taken while the step's point is drawn, a stage of the action's
    /// sampling (`derive_contained_task_action_seed`).
    pub(super) fn choose_touch_candidate(
        &self,
        instance_alias: &str,
        region: &actingcommand_contract::InputSamplingRegion,
        candidates: &[(i32, i32)],
    ) -> RuntimeHostResult<usize> {
        let touch = self.touch_config()?;
        let limits = crate::touch_history::TouchHistoryLimits {
            points_per_box: usize::try_from(touch.points_per_box).unwrap_or(usize::MAX),
            max_boxes: usize::try_from(touch.max_boxes).unwrap_or(usize::MAX),
        };
        Ok(lock(
            &self.touch_history,
            HostLocation::DeriveContainedTaskActionSeed,
        )?
        .choose(instance_alias, region, candidates, limits))
    }

    #[cfg(test)]
    pub(super) fn consume_contained_task_checkpoint_for_test(
        &self,
        point: ContainedTaskCheckpointPoint,
        identity: ContainedTaskCheckpointIdentity,
    ) -> RuntimeHostResult<()> {
        let hook = {
            let mut slot = lock(
                &self.contained_task_checkpoint_test_hook,
                crate::codes::test_spellings::TestLocation::ConsumeContainedTaskCheckpointTestHook,
            )?;
            let should_consume = match slot.as_mut() {
                Some(hook)
                    if hook.point == point
                        && hook
                            .request_id
                            .is_none_or(|request_id| request_id == identity.request_id)
                        && hook.instance_id == identity.instance_id
                        && hook.execution_thread == thread::current().id() =>
                {
                    let bound_lease_id = hook.lease_id.get_or_insert(identity.lease_id);
                    *bound_lease_id == identity.lease_id
                }
                _ => false,
            };
            should_consume.then(|| slot.take()).flatten()
        };
        let Some(hook) = hook else {
            return Ok(());
        };
        *lock(
            &hook.observed,
            crate::codes::test_spellings::TestLocation::RecordContainedTaskCheckpointTestIdentity,
        )? = Some(identity);
        (hook.action)(identity);
        hook.consumed.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }

    pub(super) fn cancel_contained_task(
        &self,
        task_request_id: RequestId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let active = lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
            .get(&task_request_id)
            .cloned();
        if let Some(control) = &active {
            if !control.client_cancellable {
                return Err(RequestFailure::request(
                    RuntimeHostError::request(
                        SharedCode::ScheduledContainedTaskNotClientCancellable,
                        ContractLocation::CancelContainedTask,
                        RuntimeErrorCode::InvalidRequest,
                    ),
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
            control.request_cancel();
        }
        let events = self
            .ledger
            .query(EventQuery {
                request_id: Some(task_request_id),
                ..EventQuery::default()
            })
            .map_err(|error| {
                ledger_read_failure(&error, HostLocation::QueryContainedTaskCancellation)
            })?;
        if let Some(control) = &active
            && (control.request_id != task_request_id
                || events.iter().any(|event| {
                    event
                        .links()
                        .instance_id()
                        .is_some_and(|instance_id| instance_id != &control.instance_id)
                }))
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskActiveIdentityMismatch,
                    ContractLocation::CancelContainedTask,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if events.is_empty() && active.is_none() {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ContainedTaskCancellationIdentityMissing,
                    ContractLocation::CancelContainedTask,
                    RuntimeErrorCode::InvalidRequest,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        let deadline_monotonic_ms = events.iter().find_map(|event| match event.payload() {
            EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                TaskSemanticFact::PackageAdmitted {
                    response_deadline_monotonic_ms,
                    ..
                } => *response_deadline_monotonic_ms,
                _ => None,
            },
            _ => None,
        });
        let terminals = events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::TerminalCommitted {
                        task_result,
                        outcome,
                        ..
                    } => Some((event, *task_result, outcome.as_ref().map(Outcome::code))),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        if terminals.len() > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskTerminalStateInconsistent,
                    ContractLocation::CancelContainedTask,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if let [(task_terminal, outcome, failure_code)] = terminals.as_slice() {
            let lease_id = task_terminal.links().lease_id().copied().ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::ContainedTaskIdentityMissing,
                    ContractLocation::CancelContainedTask,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
            // Only the lease's end is read, not every record of a long run's lease, which could take
            // more than one read's budget each time it is asked.
            let lease_terminals = {
                #[cfg(test)]
                let _around = super::around_read_for_test(&AROUND_CANCEL_LEASE_READ);
                self.ledger.query(EventQuery {
                    lease_id: Some(lease_id),
                    event_types: vec![EventType::LeaseReleased, EventType::LeaseExpired],
                    ..EventQuery::default()
                })
            }
            // Incident 12-27: as the read above, one the writer did not answer in time fails only
            // this request.
            .map_err(|error| {
                ledger_read_failure(&error, HostLocation::QueryContainedTaskLeaseTerminal)
            })?;
            if lease_terminals.len() > 1 {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::fatal(
                        HostCode::ContainedTaskLeaseTerminalStateInconsistent,
                        ContractLocation::CancelContainedTask,
                        RuntimeErrorCode::RuntimeHalted,
                    ),
                ));
            }
            if let [lease_terminal] = lease_terminals.as_slice() {
                let reason = (*outcome == TaskOutcome::Cancelled).then_some(
                    ContainedTaskCancellationReason::from_failure_code(*failure_code),
                );
                return Ok(OperationSuccess {
                    state: RuntimeReceiptState::Completed,
                    terminal: Some(terminal(lease_terminal)),
                    result: RuntimeResult::ContainedTaskCancellation {
                        task_request_id,
                        status: ContainedTaskCancellationStatus::Terminal {
                            deadline_monotonic_ms,
                            task_result: *outcome,
                            reason,
                            task_terminal: terminal(task_terminal),
                            lease_terminal: terminal(lease_terminal),
                            lease_disposition: if lease_terminal.event_type()
                                == EventType::LeaseExpired
                            {
                                ContainedTaskLeaseTerminal::Expired
                            } else {
                                ContainedTaskLeaseTerminal::Released
                            },
                        },
                    },
                    failure_outcome: None,
                });
            }
        }
        let status = match active {
            Some(control) => ContainedTaskCancellationStatus::Pending {
                deadline_monotonic_ms: control.deadline(),
            },
            None => ContainedTaskCancellationStatus::RecoveryRequired {
                deadline_monotonic_ms,
            },
        };
        Ok(OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: None,
            result: RuntimeResult::ContainedTaskCancellation {
                task_request_id,
                status,
            },
            failure_outcome: None,
        })
    }

    pub(super) fn run_contained_task(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        holder_id: actingcommand_contract::HolderId,
        task_request: &ContainedTaskRequest,
        connection_id: ConnectionId,
    ) -> Result<OperationSuccess, RequestFailure> {
        let resolved = self.resolve_instance(instance_alias)?;
        if let Some(recovered) = self.recover_contained_task(
            original,
            request,
            instance_alias,
            resolved.instance_id(),
            task_request,
        )? {
            return Ok(recovered);
        }
        self.require_business_capacity(self.events.request_links(
            request,
            Some(resolved.instance_id()),
            None,
            None,
        ))?;
        let active_run =
            self.begin_contained_run(original.request_id(), resolved.instance_id(), true, false)?;
        // Workflow #387 D1c (B1): a direct run's failed end starts a ladder only under
        // `recovery_ladder.rules.direct_runs = trigger`, which `ladder_at_lease_end` reads.
        let ladder_correlation_id = self
            .events
            .issuer()
            .mint_correlation_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?;
        // RUN-SCOPE (0.12.149; H2, H3): a breach of the run before its claim is told once and
        // refuses the run, which holds no lease yet.
        let told = |failure: RequestFailure| {
            self.told_breach(
                failure,
                instance_alias,
                original.request_id(),
                self.events
                    .request_links(request, Some(resolved.instance_id()), None, None),
            )
        };
        active_run
            .control
            .note_ladder_source(super::recovery_ladder::LadderSource {
                correlation_id: ladder_correlation_id,
                recovery: task_request.recovery().cloned(),
                direct: true,
            })
            .map_err(|error| told(run_breach_failure(error)))?;
        let receipt_deadline = self
            .run_receipt_deadline(task_request.response_deadline_ms())
            .map_err(told)?;
        active_run
            .control
            .set_deadline(receipt_deadline)
            .map_err(|error| told(run_breach_failure(error)))?;
        let (prepared, package_load) = prepare_measured_contained_task(
            instance_alias,
            task_request,
            self.execution()?.vision_provider(),
            self.package_material_deadline(active_run.control.deadline())?,
            &self.instance_templates(instance_alias)?,
        )?;
        active_run.control.note_package_load(package_load);
        self.note_run_runners(&active_run.control, &prepared)?;
        // Workflow #373 NAV-6: the run's shared interrupt pages, read in its preparation;
        // Workflow #373 NAV-5: with its navigation data, which replaces the return-home fallback;
        // Workflow #392 DA-2a: with its game's display declaration; Workflow #357 DB-2: and the
        // shared tables of its package and its prerequisite layers. Workflow #392 DA-2b-B: a game
        // that declares no display layout maps under the instance's own rule, when it declares one.
        let mut standard_pack = self.prepare_run_standard_pack(instance_alias, &prepared)?;
        let navigated = super::navigation::navigation_applies(standard_pack.interrupts.as_deref());
        // Workflow #482 T: a direct run reads a declared layer at the path its request gives.
        let prerequisites = self.resolve_direct_prerequisite_chain(
            instance_alias,
            &prepared,
            navigated,
            task_request.prerequisite_paths(),
            || self.package_material_deadline(active_run.control.deadline()),
        )?;
        for layer in &prerequisites {
            self.bind_run_tables(layer, &mut standard_pack.tables)?;
        }
        // Workflow #411 A22: a recovery binding that neither the run's home entry nor a ladder
        // after its failed end can use is refused here, before any record, claim or lease.
        self.check_recovery_binding(&resolved, task_request, &prepared, &prerequisites)?;
        // Workflow #463 S3-8: so is a given variable value its package does not take, before any
        // record, claim or lease; a request without values passes unchanged.
        self.check_run_variables(request, instance_alias, task_request, &prepared)?;
        self.append_request_lifecycle(
            original,
            request,
            resolved.instance_id(),
            EventAction::RuntimeTaskRun,
            None,
        )?;
        let task_id = self
            .events
            .issuer()
            .mint_task_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?;
        let run_id = self
            .events
            .issuer()
            .mint_run_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?;
        // Workflow #437 MAPP-2d: every claim, a member's included, holds the run's own lease; a
        // member's switch runs inside it and the run renews it after the switch's startup run.
        let lease_ttl_ms = self.contained_task_lease_ttl(task_request)?;
        // Workflow #369 W-3: the run waits for its turn in the instance's queue; its deadline
        // stays anchored at receipt, so the wait is taken from it.
        let receipt_deadline_monotonic_ms = active_run.control.deadline();
        let cap_ms = direct_task_run_claim_cap_ms(
            receipt_deadline_monotonic_ms,
            self.monotonic_ms()
                .map_err(RequestFailure::poison_without_terminal)?,
        );
        let token = self.await_operator_claim(
            HostClaim {
                request: original,
                instance_alias,
                holder_id,
                connection_id,
                kind: ClaimKind::DirectTaskRun,
                priority: actingcommand_contract::LeasePriority::Normal,
                lease_ttl_ms,
            },
            &resolved,
            cap_ms,
        )?;
        // RUN-SCOPE (0.12.149; H2, H3): a breach of the run under its lease is told once and ends
        // the lease, as the run's refused deadline does.
        if let Err(failure) = self
            .contained_task_deadline_until(receipt_deadline_monotonic_ms, &token)
            .and_then(|deadline| {
                active_run
                    .control
                    .set_deadline(deadline)
                    .map_err(run_breach_failure)
            })
        {
            return Err(self.cleanup_composite_failure(token, connection_id, told(failure)));
        }
        // Since 0.12.200 (`emulator_name.rs`): the emulator under the instance's number is asked for its
        // name before anything of the run, its switch included, touches it.
        if let Err(failure) = self.confirm_emulator_before_access(resolved.instance_id()) {
            return Err(self.cleanup_composite_failure(token, connection_id, failure));
        }
        // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): a direct
        // run of a member switches as a policy run does, on its claim's key once granted, before
        // it executes. Its deadline, anchored at its receipt, moves on by the switch's time,
        // within the key. A failed switch releases the key with no ladder and fails the run's
        // receipt; the member's switch cooldown has started. An instance alone on its device
        // never comes here. Workflow #437 MAPP-2d: the switch runs inside the claim's lease, the
        // run renews it after the switch's startup run, and from the switch on the run's key is
        // the lease as the scheduler holds it (`HostShared::run_token`): the token the renewal
        // returned, or the granted one when nothing was renewed. Workflow #479 IOS-ENTRY
        // (0.12.119): an iOS handset alone on its device switches so too. SWITCH-LONE fix round 1
        // (the review's M2; the coordinator's ruling of 12-08): an instance alone that declares a
        // startup package does not on this path, a person's direct run, as until 0.12.145; it
        // switches before a scheduled run only (`HostShared::direct_run_switch_applies`).
        let switches = match self.direct_run_switch_applies(resolved.instance_id()) {
            Ok(switches) => switches,
            Err(error) => {
                return Err(self.cleanup_composite_failure(
                    token,
                    connection_id,
                    RequestFailure::poison_without_terminal(error),
                ));
            }
        };
        let token = if switches {
            let links = self.events.request_links(
                request,
                Some(resolved.instance_id()),
                Some(token.lease_id()),
                None,
            );
            let switch =
                self.switch_before_run(links, request, &token, connection_id, lease_ttl_ms);
            let current = self.run_token(&token, connection_id);
            let token = match current {
                Ok(current) => current,
                Err(error) => {
                    return Err(self.cleanup_composite_failure(
                        token,
                        connection_id,
                        RequestFailure::poison_without_terminal(error),
                    ));
                }
            };
            let (switch_ms, switched) = match switch {
                Ok(done) => done,
                Err(error) => {
                    return Err(self.cleanup_composite_failure(
                        token,
                        connection_id,
                        super::switch::switch_runtime_failure(error),
                    ));
                }
            };
            if let Err(failure) = switched {
                return Err(self.cleanup_composite_failure(
                    token,
                    connection_id,
                    RequestFailure::request(failure, RuntimeReceiptState::Failed, None),
                ));
            }
            #[cfg(test)]
            if let Some(failure) = self.take_run_failure_after_switch_for_test() {
                return Err(self.cleanup_composite_failure(token, connection_id, failure));
            }
            active_run.control.postpone_deadline(switch_ms);
            if let Err(failure) = self
                .contained_task_deadline_until(
                    receipt_deadline_monotonic_ms.saturating_add(switch_ms),
                    &token,
                )
                .and_then(|deadline| {
                    active_run
                        .control
                        .set_deadline(deadline)
                        .map_err(run_breach_failure)
                })
            {
                return Err(self.cleanup_composite_failure(token, connection_id, told(failure)));
            }
            token
        } else {
            token
        };
        // Workflow #429 R-0b (register §1.238): the direct run shows from its grant while it
        // executes, with the client's request and its package; its guard drops however the run
        // returns.
        let activity = self
            .begin_instance_activity(
                resolved.instance_id(),
                super::instance_activity::ActivityStart::DirectRun {
                    request_id: original.request_id(),
                    package_id: prepared.package_label().to_owned(),
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #429 R-12: the task the run's record names, which the routine summary counts.
        let task_label = prepared.task_label().to_owned();
        // Workflow #387 D1c-H (B1): the run's records count for direction ① only under
        // `rules.direct_runs = trigger`; the counter sees its key held by the run's
        // `DirectTaskRun` claim, the fence's manual set.
        let executed = self.execute_contained_task_with_lease(
            original,
            request,
            instance_alias,
            connection_id,
            prepared,
            prerequisites,
            standard_pack,
            task_request,
            token,
            task_id,
            run_id,
            ExecutionBackendProvenance::PhysicalDevice,
            None,
            active_run.control(),
            None,
            None,
            None,
        );
        // R-0b: the run's execution ended and its lease is released.
        drop(activity);
        // Workflow #429 R-12 (register §1.264): the routine summary counts the run as it settled.
        self.note_routine_run(instance_alias, &task_label, &executed)
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #191 ps2: the client of a cancelled run resets the instance next
        // (`SafeReset` on this connection); an instance pause hands the device back only after
        // that. Noted while the run is still registered, so a draining pause sees it. Workflow
        // #429 R-6: a run a `StopInstanceRun` stopped was reset by the Runtime itself, and its
        // client owes nothing.
        let awaited = match &executed {
            Ok(OperationSuccess {
                result: RuntimeResult::ContainedTaskCancelled { .. },
                ..
            }) if !active_run.control.reset_by_runtime() => {
                self.await_client_reset(instance_alias, connection_id)
            }
            _ => Ok(()),
        };
        // Workflow #369-3 (coordinator ruling Q1): a direct run (CLI or console task-run, MCP
        // `ac_run_pack`) starts no stuck-recovery ladder by default; whoever ran it has the
        // receipt and decides. Workflow #387 D1c: `rules.direct_runs = trigger` lets its failed
        // end queue one (`ladder_after_direct_run`).
        with_recovery_ladder_staging(executed, awaited)
    }

    /// Workflow #463 S3-8 (`contracts/runtime-interface.md`, "The variable values of a contained
    /// run"; `contracts/package-variables.md`, "Runs without a dispatch"): a direct run's given
    /// values, judged after its package and prerequisite chain are read and before any record,
    /// claim or lease, each in the order of its name: a name the package `prepared` declares no
    /// variable of is `run_variable_undeclared`; a variable that does not apply in the instance's
    /// game root now, as the variable table a dispatch reads says it, `run_variable_not_applying`
    /// with the root's word; a value the variable does not take whole, as the dispatch's own
    /// judgement answers it (the policy crate's `resolve_variable`, the value given as the entry an
    /// application holds, set through the request's channel now), `run_variable_value_refused`
    /// with its word. Each is Denied with the package and the name. A request without values passes
    /// unchanged and reads nothing. Fix round of the 0.12.68 train: a judgement that gives neither
    /// the value nor a word, which cannot happen, is `run_variable_unjudged`, Denied as the others.
    /// Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"): first, a
    /// variable the package declares that only a rule gives and the request gives no value for is
    /// `run_variable_missing` (the first in declaration order), Denied with the package and the
    /// name: it has no default to read. A given value of such a variable is judged whole by the
    /// contract crate's one check (`PackageVariable::takes_whole`), no stored value being read for
    /// it.
    fn check_run_variables(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        task_request: &ContainedTaskRequest,
        prepared: &PreparedContainedTask,
    ) -> Result<(), RequestFailure> {
        let given = task_request.variables();
        if let Some(missing) = prepared
            .declared_variables()
            .iter()
            .find(|variable| variable.rule_given() && !given.contains_key(&variable.name))
        {
            return Err(run_variable_refused(
                HostCode::RunVariableMissing,
                prepared.package_label(),
                &missing.name,
                None,
            ));
        }
        if given.is_empty() {
            return Ok(());
        }
        let channel = request
            .channel()
            .map(|binding| binding.channel)
            .ok_or_else(|| {
                RequestFailure::request(
                    RuntimeHostError::request(
                        HostCode::ChannelBindingMissing,
                        HostLocation::CheckRunVariables,
                        RuntimeErrorCode::InvalidRequest,
                    ),
                    RuntimeReceiptState::Denied,
                    None,
                )
            })?;
        let set_by = actingcommand_policy::VariableSetBy {
            set_unix_ms: self.runtime_clock_sample()?.unix_ms,
            channel,
        };
        // The instance's game, as the policy's inputs bind it; an instance they bind to no game
        // is one no check judges.
        let game = lock(&self.policy_inputs, HostLocation::CheckRunVariables)?
            .as_ref()
            .and_then(|inputs| {
                inputs
                    .facts()
                    .instances
                    .iter()
                    .find(|instance| instance.instance_id == instance_alias)
                    .map(|instance| instance.game_id.clone())
            });
        let table = self.run_variable_table()?;
        let package_id = prepared.package_label();
        for (name, value) in given {
            let Some(variable) = prepared
                .declared_variables()
                .iter()
                .find(|variable| variable.name == *name)
            else {
                return Err(run_variable_refused(
                    HostCode::RunVariableUndeclared,
                    package_id,
                    name,
                    None,
                ));
            };
            let root = match &game {
                Some(game) => table.root_word(game, name),
                None => Some(actingcommand_contract::VariableProblem::RootUnchecked),
            };
            if let Some(word) = root {
                return Err(run_variable_refused(
                    HostCode::RunVariableNotApplying,
                    package_id,
                    name,
                    Some(word),
                ));
            }
            let entry = actingcommand_policy::StoredEntry {
                value: value.clone(),
                set_by: Some(set_by),
            };
            // Workflow #455 TK-1: a variable only a rule gives resolves to nothing (no stored
            // value is read for it); its given value is judged whole by the contract crate's one
            // check, which is what the resolution judges a stored value by.
            let Some(resolved) =
                actingcommand_policy::resolve_variable(variable, Some(&entry), None)
            else {
                if let Err(problem) = variable.takes_whole(value) {
                    return Err(run_variable_refused(
                        HostCode::RunVariableValueRefused,
                        package_id,
                        name,
                        Some(problem),
                    ));
                }
                continue;
            };
            match (resolved.source, resolved.problem) {
                (actingcommand_contract::VariableSource::Set, None) => {}
                // Not taken, or taken only in part (`keys_left_out`): the judgement's word.
                (_, Some(problem)) => {
                    return Err(run_variable_refused(
                        HostCode::RunVariableValueRefused,
                        package_id,
                        name,
                        Some(problem),
                    ));
                }
                // Fix round 1: not reachable. Given an entry whose setter is known and no root
                // word, `resolve_variable` answers `set` (with `keys_left_out` when it took the
                // value in part) or the default with the judgement's word, never a default
                // without a word. Fix round of the 0.12.68 train: should it ever answer one, this
                // run alone is refused (`run_variable_unjudged`), as the refusals above; a panic
                // here would stop the whole Runtime at the connection's boundary.
                (_, None) => {
                    return Err(run_variable_refused(
                        HostCode::RunVariableUnjudged,
                        package_id,
                        name,
                        None,
                    ));
                }
            }
        }
        Ok(())
    }

    /// Workflow #463 S3-8: the variable table a dispatch reads now: the scheduler workbench's with
    /// a composed standard pack, else the one the last evaluation's remedy table built, else an
    /// empty one, by which no game's root is judged (`root_unchecked`). Fix round 1: the
    /// workbench's table is read by the function the policy cycle reads it by
    /// (`standard_pack_variables`), which copies nothing of the roots.
    fn run_variable_table(
        &self,
    ) -> Result<std::sync::Arc<actingcommand_policy::VariableTable>, RequestFailure> {
        if let Some(table) = self.standard_pack_variables()? {
            return Ok(table);
        }
        let policy = lock(self.policy()?, HostLocation::CheckRunVariables)?;
        Ok(std::sync::Arc::new(
            policy
                .built_table()
                .map(|table| table.variables().clone())
                .unwrap_or_default(),
        ))
    }

    pub(super) fn package_material_deadline(
        &self,
        deadline_monotonic_ms: u64,
    ) -> Result<Instant, RequestFailure> {
        let now = self
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        Instant::now()
            .checked_add(Duration::from_millis(
                deadline_monotonic_ms.saturating_sub(now),
            ))
            .ok_or_else(|| contained_task_package_failure(HostCode::ContainedTaskDeadlineOverflow))
    }

    fn contained_task_deadline(
        &self,
        request: &ContainedTaskRequest,
        token: &LeaseToken,
    ) -> Result<u64, RequestFailure> {
        let requested = self.run_receipt_deadline(request.response_deadline_ms())?;
        self.contained_task_deadline_until(requested, token)
    }

    /// Workflow #437 MAPP-2a: the deadline of a run on a borrowed key: as
    /// [`Self::contained_task_deadline`], and no later than the key's expiry less the time the
    /// key's holder needs on it after this run (`need`); refused when it has passed. Workflow #437
    /// MAPP-2d: a holder that renews after this run needs nothing, so the run takes what is left
    /// of the key (the earlier of its response deadline and the key's expiry less the reserve).
    fn borrowed_key_deadline(
        &self,
        request: &ContainedTaskRequest,
        token: &LeaseToken,
        need: super::switch::RunNeed,
    ) -> Result<u64, RequestFailure> {
        let requested = self.run_receipt_deadline(request.response_deadline_ms())?;
        let handed_back = token
            .expires_at_monotonic_ms()
            .saturating_sub(need.after_ms());
        self.contained_task_deadline_until(requested.min(handed_back), token)
    }

    /// The earlier of `requested` and the lease boundary; refused when it has passed. Workflow
    /// #369 W-3: a direct run passes its receipt deadline, so its deadline stays anchored at
    /// receipt however long it waited for its grant.
    fn contained_task_deadline_until(
        &self,
        requested: u64,
        token: &LeaseToken,
    ) -> Result<u64, RequestFailure> {
        let now = self
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        let reserve = lock(
            &self.scheduler,
            HostLocation::ReadContainedTaskDeadlineConfig,
        )?
        .config()
        .maximum_client_heartbeat_interval_ms;
        // RUN-SCOPE (0.12.149; H3): a lease that expires before its reserve is this run's
        // deadline out of reach, a breach of the run ([`run_breach`]).
        let lease_boundary = token
            .expires_at_monotonic_ms()
            .checked_sub(reserve)
            .ok_or_else(|| {
                run_breach(
                    HostCode::ContainedTaskLeaseDeadlineInvalid,
                    HostLocation::DeriveContainedTaskDeadline,
                )
            })?;
        let deadline = requested.min(lease_boundary);
        if deadline <= now {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ContainedTaskDeadlineUnavailable,
                    HostLocation::DeriveContainedTaskDeadline,
                    RuntimeErrorCode::ContainedTaskDeadlineExceeded,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        Ok(deadline)
    }

    pub(super) fn contained_task_lease_ttl(
        &self,
        request: &ContainedTaskRequest,
    ) -> Result<u64, RequestFailure> {
        let reserve = lock(
            &self.scheduler,
            HostLocation::ReadContainedTaskLeaseTtlConfig,
        )?
        .config()
        .maximum_client_heartbeat_interval_ms;
        request
            .response_deadline_ms()
            .checked_add(reserve)
            .ok_or_else(|| {
                RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                    HostCode::ContainedTaskLeaseTtlOverflow,
                    HostLocation::DeriveContainedTaskLeaseTtl,
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })
    }

    /// Workflow #369 S3a: everything a host package run does before its lease: identity,
    /// capacity, admission, prerequisite chain, entry checks and its command lifecycle. The run
    /// will hold `holder_id`'s lease; a refusal here takes no lease.
    pub(super) fn prepare_package_run(
        &self,
        pending: &startup_package::PendingStartupPackage,
        holder_id: actingcommand_contract::HolderId,
    ) -> Result<PreparedPackageRun<'_>, RequestFailure> {
        let instance_alias = pending.instance_alias.as_str();
        let task_request = &pending.request;
        let resolved = self.resolve_instance(instance_alias)?;
        // RUN-SCOPE (0.12.149; H2): a breach of the host's run before it has a request of its own
        // is told under the instance and the request that asked for the run, and refuses the run,
        // which takes no lease here.
        let told = |failure: RequestFailure| -> RequestFailure {
            let links = match self.events.system_links() {
                Ok(links) => links.with_instance_id(
                    self.events
                        .issuer()
                        .issue_registered_instance(resolved.instance_id()),
                ),
                Err(error) => return RequestFailure::poison_without_terminal(error),
            };
            self.told_breach(failure, instance_alias, pending.control_request_id, links)
        };
        if resolved.instance_id() != pending.instance_id {
            return Err(told(run_breach(
                HostCode::StartupPackageInstanceMismatch,
                HostLocation::RunStartupPackage,
            )));
        }
        let execution_provenance = resolved.provenance();
        let (task_actor, task_source) = scheduled_request_transport_origin(execution_provenance);
        let issuer = self.events.issuer();
        let identifier = || RequestFailure::poison_without_terminal(runtime_identifier_error());
        let request_id = issuer.mint_request_id().map_err(|_| identifier())?;
        let correlation_id = issuer.mint_correlation_id().map_err(|_| identifier())?;
        let task_id = issuer.mint_task_id().map_err(|_| identifier())?;
        let run_id = issuer.mint_run_id().map_err(|_| identifier())?;
        let task_request_message = RuntimeRequest::new(
            request_id,
            correlation_id,
            Some(pending.causation_id),
            task_actor,
            task_source,
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
            RuntimeOperation::RunContainedTask {
                instance_alias: instance_alias.to_owned(),
                holder_id,
                request: task_request.clone(),
            },
        )
        .map_err(|_| told(startup_package_request_invalid()))?;
        let validated = task_request_message
            .validate()
            .map_err(|_| told(startup_package_request_invalid()))?;
        self.require_business_capacity(self.events.request_links(
            &validated,
            Some(resolved.instance_id()),
            None,
            None,
        ))?;
        // Workflow #390 EXEC-3: a startup package or a ladder rung's package, marked as the host's
        // own run before it enters the registry.
        let active_run = self.begin_contained_run(
            task_request_message.request_id(),
            resolved.instance_id(),
            false,
            true,
        )?;
        // Workflow #526 A2: the idle check's rest, marked before it executes. Workflow #526 standby:
        // one on the standby package too, and that it is one. Workflow #526 rest here: and the
        // startup package of the member an idle device is moved to.
        if matches!(
            pending.run,
            startup_package::HostPackageRun::IdleReturnHome
                | startup_package::HostPackageRun::IdleStandby
                | startup_package::HostPackageRun::IdleStartup
        ) {
            active_run.control.note_idle_rest();
        }
        if pending.run == startup_package::HostPackageRun::IdleStandby {
            active_run.control.note_idle_standby();
        }
        let receipt_deadline = self
            .run_receipt_deadline(task_request.response_deadline_ms())
            .map_err(told)?;
        active_run
            .control
            .set_deadline(receipt_deadline)
            .map_err(|error| told(run_breach_failure(error)))?;
        let material_deadline = self.package_material_deadline(active_run.control.deadline())?;
        let (prepared, package_load) = prepare_measured_contained_task(
            instance_alias,
            task_request,
            self.execution()?.vision_provider(),
            material_deadline,
            &self.instance_templates(instance_alias)?,
        )
        .map_err(|failure| match pending.run {
            startup_package::HostPackageRun::StartupPackage
            | startup_package::HostPackageRun::IdleStartup => {
                startup_package_admission_failure(failure)
            }
            // IDLE-2: a rest's package keeps its own refusal, as the ladder's return-home does.
            startup_package::HostPackageRun::ReturnHome
            | startup_package::HostPackageRun::IdleReturnHome
            | startup_package::HostPackageRun::IdleStandby => failure,
        })?;
        active_run.control.note_package_load(package_load);
        self.note_run_runners(&active_run.control, &prepared)?;
        // Workflow #336 L2d: the registry's return-home package on the ladder's first rung
        // passes the checks of a return-home chain layer against the failed package and
        // declares no prerequisite package, before its chain and any lease. Workflow #336 PKG-S4
        // (M-PKG D7): first, it is the package its registry entry names by `package_id`
        // (Workflow #373 NAV-3a).
        if let Some(configured) = &pending.configured_return_home {
            prepared
                .package_descriptor()
                .require_configured_package_id(&configured.package_id)
                .map_err(prerequisite::kernel_refusal)?;
            if let Some(detail) =
                prerequisite::configured_return_home_incompatibility(&prepared, &configured.failed)
            {
                return Err(prerequisite::configured_return_home_refusal(detail));
            }
        }
        // Workflow #373 NAV-5: a run the host starts itself never navigates (M-373 §4.4).
        let prerequisites =
            self.resolve_prerequisite_chain(instance_alias, &prepared, false, || {
                Ok(material_deadline)
            })?;
        // Workflow #526 standby: whether the package read just now, with the packages its chain runs
        // before it, may be a standby package, before anything reaches the device.
        if let Some(judgement) = &pending.standby {
            self.judge_standby_run(
                instance_alias,
                &prepared,
                &prerequisites,
                judgement,
                material_deadline,
            )?;
        }
        // Workflow #373 NAV-6: the run's shared interrupt pages, read in its preparation
        // (Workflow #392 DA-2a: with its game's display declaration; Workflow #357 DB-2: and the
        // shared tables of its package and its prerequisite layers; Workflow #392 DA-2b-B: a game
        // that declares no display layout maps under the instance's own rule, when it declares one).
        let mut standard_pack = self.prepare_run_standard_pack(instance_alias, &prepared)?;
        for layer in &prerequisites {
            self.bind_run_tables(layer, &mut standard_pack.tables)?;
        }
        if pending.recovery_rung {
            let (capture, input) = prepared.recovery_entry_channels();
            if let Some(code) = self
                .recovery_entry_unavailable(resolved.instance_id(), capture, input)
                .map_err(RequestFailure::poison_without_terminal)?
            {
                return Err(RequestFailure::request(
                    RuntimeHostError::request(
                        code,
                        HostLocation::RunStartupPackage,
                        RuntimeErrorCode::BackendOperationFailed,
                    ),
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
        }
        // Every caller holds the package's own or borrowed key already. Check once before the
        // first ADB query (which may connect), including a package that needs no baseline.
        self.confirm_emulator_before_access(resolved.instance_id())?;
        // An application action needs ADB independently of input/capture. Other recovery
        // entries use their configured providers and let those owners establish channels.
        if (!pending.recovery_rung || prepared.has_application_effect())
            && let Err(error) = self.execution()?.probe_adb_baseline_until(
                instance_alias,
                Instant::now() + Duration::from_secs(30),
                &|| self.fatal.is_shutdown_requested(),
            )
        {
            // Workflow #387 D1c-G: the probe's own adb child or pipe left unconfirmed fences the
            // instance (a startup run, a rung's startup run or a return-home run alike) and the
            // run fails with the fence; only where no fence may take it is it the Runtime's fatal.
            if error.resource_quiescence() == Some(ResourceQuiescence::Unconfirmed) {
                let links =
                    self.events
                        .request_links(&validated, Some(resolved.instance_id()), None, None);
                return Err(
                    match self.settle_unconfirmed_adb(
                        RuntimeHostError::execution(HostLocation::RunStartupPackage, &error),
                        resolved.instance_id(),
                        links,
                    ) {
                        Ok(fence) => RequestFailure::fence_without_terminal(fence),
                        Err(fatal) => RequestFailure::poison_without_terminal(fatal),
                    },
                );
            }
            let mut host_error = RuntimeHostError::request(
                pending.run.adb_not_ready_code(),
                HostLocation::RunStartupPackage,
                RuntimeErrorCode::BackendOperationFailed,
            )
            .with_native_detail(format!(
                "instance_alias={instance_alias}; adb_failed={error}"
            ));
            host_error.lifecycle.instance_id = Some(resolved.instance_id());
            return Err(RequestFailure::request(
                host_error,
                RuntimeReceiptState::Failed,
                None,
            ));
        }
        // Workflow #335 S5b: a startup or return-home package writes no instance facts; one
        // that declares resource readings is refused before any lease and any input.
        // STORE-FG-2 (review L5): a store update package is no startup package or ladder rung;
        // it is refused as such, `startup_package_admission_failed` with `reason=store_update`,
        // not as a resource reading.
        if let Some(reason @ "store_update") = prepared.startup_incompatibility() {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::StartupPackageAdmissionFailed,
                    HostLocation::RunStartupPackage,
                    RuntimeErrorCode::PackageInvalid,
                )
                .with_native_detail(format!(
                    "instance_alias={instance_alias}; package_id={}; reason={reason}",
                    prepared.package_label()
                )),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        if prepared.startup_incompatibility().is_some() {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ContainedTaskResourceReadingRunKindUnsupported,
                    HostLocation::RunStartupPackage,
                    RuntimeErrorCode::PackageInvalid,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        let run_links = RuntimeRunLinks::new(task_id, run_id);
        self.append_scheduled_request_lifecycle(
            &task_request_message,
            &validated,
            resolved.instance_id(),
            run_links,
            execution_provenance,
        )?;
        Ok(PreparedPackageRun {
            instance_id: resolved.instance_id(),
            instance_alias: instance_alias.to_owned(),
            task_request: task_request.clone(),
            task_request_message,
            prepared,
            prerequisites,
            standard_pack,
            task_id,
            run_id,
            run_links,
            execution_provenance,
            active_run,
            control_request_id: pending.control_request_id,
            activity_key: if pending.recovery_rung {
                super::instance_activity::KeyHold::Borrowed
            } else {
                super::instance_activity::KeyHold::Own
            },
        })
    }

    /// Workflow #369 S3a: runs a prepared host package under `held`, a key its caller holds
    /// (the startup claim's, or the ladder's), so the run takes no lease of its own. The
    /// caller first renews `held` to the run's response deadline plus the heartbeat reserve
    /// (5 s; H-3), because the run's deadline is the earlier of its response deadline and the
    /// lease's expiry less that reserve. `held` must be the lease of the prepared request's
    /// instance and holder. The run releases the lease once, under its own run links (C9), as
    /// every contained run does, a refused deadline included (through the run-linked
    /// cleanup). Only a poison exit before the run (an invalid prepared request, a key of
    /// another instance or holder, an invalid deadline state) leaves the lease where it is:
    /// the Runtime is then poisoned, and the host's close releases it.
    pub(super) fn run_prepared_package(
        &self,
        run: PreparedPackageRun<'_>,
        held: HeldPackageLease,
    ) -> Result<OperationSuccess, RequestFailure> {
        self.run_held_package(run, held, None)
    }

    /// Workflow #437 MAPP-2a (`contracts/device-group.md`, "The switch before a run", step 3): runs
    /// a prepared host package on `held`, a key another run holds and gets back (a member's
    /// startup package in the switch before its run). As [`Self::run_prepared_package`], except
    /// that the key is never renewed (a renewal replaces the token, and the run the key goes back
    /// to holds the one it lent) and never ended: the run's end, a failed one included, leaves
    /// the key with its holder (`ContainedRunControl::borrows_key`). The run's deadline is the
    /// earlier of its response deadline and the key's expiry less `need`, the time the holder's
    /// own run needs on the key afterwards, so a run that ends by its deadline leaves that time.
    /// Workflow #437 MAPP-2d: a member's run renews the key itself once this run handed it back,
    /// so it needs nothing and this run takes what is left of the key.
    pub(super) fn run_prepared_package_on_borrowed_key(
        &self,
        mut run: PreparedPackageRun<'_>,
        held: HeldPackageLease,
        need: super::switch::RunNeed,
    ) -> Result<OperationSuccess, RequestFailure> {
        // Only a member of a device group of several borrows a key so, and (Workflow #479
        // IOS-ENTRY) an iOS handset alone on its device and (SWITCH-LONE) an instance alone that
        // declares a startup package; nothing runs for any other instance, and the key is left as
        // it is.
        if !self
            .switches_before_run(held.token.instance_id())
            .map_err(RequestFailure::poison_without_terminal)?
        {
            return Err(RequestFailure::request(
                super::switch::member_mismatch(),
                RuntimeReceiptState::Failed,
                None,
            ));
        }
        run.activity_key = super::instance_activity::KeyHold::Borrowed;
        run.active_run.control.note_borrowed_key();
        self.run_held_package(run, held, Some(need))
    }

    /// Workflow #437 MAPP-2a: whether the registered run of `request_id` executes on a borrowed
    /// key ([`ContainedRunControl::borrows_key`]); `false` when no run is registered for it.
    pub(super) fn run_borrows_key(&self, request_id: RequestId) -> RuntimeHostResult<bool> {
        Ok(
            lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
                .get(&request_id)
                .is_some_and(|control| control.borrows_key()),
        )
    }

    /// [`Self::run_prepared_package`], and with `borrowed_need` its borrowed-key form
    /// ([`Self::run_prepared_package_on_borrowed_key`]).
    fn run_held_package(
        &self,
        run: PreparedPackageRun<'_>,
        held: HeldPackageLease,
        borrowed_need: Option<super::switch::RunNeed>,
    ) -> Result<OperationSuccess, RequestFailure> {
        // RUN-SCOPE fix round 1 (U1), tests only: the first identifier of the window a test
        // watches, issued as the host's run begins.
        #[cfg(test)]
        let entered_for_test = self.held_package_probe_for_test();
        let PreparedPackageRun {
            instance_id,
            instance_alias,
            task_request,
            task_request_message,
            prepared,
            prerequisites,
            standard_pack,
            task_id,
            run_id,
            run_links,
            execution_provenance,
            active_run,
            control_request_id,
            activity_key,
        } = run;
        let HeldPackageLease {
            token,
            connection_id,
        } = held;
        // RUN-SCOPE (0.12.149; H2, H3): a breach of the host's run before it executes is told once
        // under the run's links and refuses the run; the key it was handed stays with its holder,
        // who ends it, until its deadline is derived, and a breach from there on ends it under the
        // run's links as a refused deadline does. RUN-SCOPE fix round 1 (U1): the links are made
        // for a breach only, so a run that meets none issues no identifier more than it did before
        // 0.12.149: a request that does not validate is told under links issued for it then (as
        // `prepare_package_run` tells its own), every later breach under the run's own request.
        let validated = match task_request_message.validate() {
            Ok(validated) => validated,
            Err(_) => {
                let links = match self.events.system_links() {
                    Ok(links) => links
                        .with_instance_id(
                            self.events.issuer().issue_registered_instance(instance_id),
                        )
                        .with_task_id(task_id)
                        .with_run_id(run_id),
                    Err(error) => return Err(RequestFailure::poison_without_terminal(error)),
                };
                return Err(self.told_breach(
                    startup_package_request_invalid(),
                    &instance_alias,
                    task_request_message.request_id(),
                    links,
                ));
            }
        };
        let told = |failure: RequestFailure| {
            self.told_breach(
                failure,
                &instance_alias,
                task_request_message.request_id(),
                self.events
                    .request_links(&validated, Some(instance_id), None, None)
                    .with_task_id(task_id)
                    .with_run_id(run_id),
            )
        };
        let holder_matches = matches!(
            task_request_message.operation(),
            RuntimeOperation::RunContainedTask { holder_id, .. } if *holder_id == token.holder_id()
        );
        if token.instance_id() != instance_id || !holder_matches {
            return Err(told(run_breach(
                HostCode::HostPackageLeaseIdentityMismatch,
                HostLocation::RunPreparedPackage,
            )));
        }
        let deadline = match borrowed_need {
            None => self.contained_task_deadline(&task_request, &token),
            Some(need) => self.borrowed_key_deadline(&task_request, &token, need),
        }
        .and_then(|deadline| {
            active_run
                .control
                .set_deadline(deadline)
                .map_err(run_breach_failure)
        });
        if let Err(failure) = deadline {
            return Err(self.cleanup_composite_failure_with_run_links(
                &validated,
                token,
                connection_id,
                Some(run_links),
                told(failure),
            ));
        }
        // The name was checked before the package's ADB probe. A watch hold since then
        // still stops the run, without a second provider call.
        if let Err(error) = self.check_held_emulator(instance_id) {
            let failure = if error.is_fatal() {
                RequestFailure::poison_without_terminal(error)
            } else {
                RequestFailure::request(error, RuntimeReceiptState::Failed, None)
            };
            return Err(self.cleanup_composite_failure_with_run_links(
                &validated,
                token,
                connection_id,
                Some(run_links),
                failure,
            ));
        }
        // Workflow #429 R-0b (register §1.238): the host's run shows while it executes, on its
        // claim's key or on the ladder's; its guard drops however the run returns. Workflow #526
        // rest here: the idle check's rest shows alike and counts as no work of the device.
        let start = super::instance_activity::ActivityStart::HostRun {
            request_id: task_request_message.request_id(),
            package_id: prepared.package_label().to_owned(),
            key: activity_key,
        };
        let _activity = if active_run.control.is_idle_rest() {
            self.begin_idle_rest_activity(instance_id, start)
                .map_err(RequestFailure::poison_without_terminal)?
        } else {
            self.begin_instance_activity(instance_id, start)
                .map_err(RequestFailure::poison_without_terminal)?
        };
        // RUN-SCOPE fix round 1 (U1), tests only: the window's last identifier, issued just before
        // the run executes.
        #[cfg(test)]
        self.note_held_package_window_for_test(entered_for_test);
        self.execute_contained_task_with_lease(
            &task_request_message,
            &validated,
            &instance_alias,
            connection_id,
            prepared,
            prerequisites,
            standard_pack,
            &task_request,
            token,
            task_id,
            run_id,
            execution_provenance,
            Some(run_links),
            active_run.control(),
            Some(control_request_id),
            None,
            None,
        )
    }

    pub(super) fn run_scheduled_contained_task(
        &self,
        context: &PolicyRunContext,
        task_request: &ContainedTaskRequest,
    ) -> Result<(RuntimeRequest, OperationSuccess), RequestFailure> {
        // Workflow #336 L6: the settlement reads what this path resolves (§5.2.1 last item);
        // Workflow #490 ENTRY-A: and what is known now of the instance's entry blocks.
        self.register_scheduled_resolution(
            context.decision_id(),
            context.run_id(),
            context.lease_token().instance_id(),
        )?;
        lock(self.policy()?, HostLocation::ValidatePolicyRunContext)?
            .validate_run_context(context)
            .map_err(|error| {
                if error.is_fatal() {
                    RequestFailure::poison_without_terminal(error)
                } else {
                    RequestFailure::request(error, RuntimeReceiptState::Denied, None)
                }
            })?;
        let token = context.lease_token();
        // CTX (the coordinator's ruling of 12-10, X1, X2): each check below of the scheduling
        // context against the run's request, its instance and its package refuses only this run,
        // before any device read or write, with its own code (`refuse_policy_run_context`; fix
        // round 1, V13: the fifth too, after the run's preparation); its settlement releases the
        // dispatch's lease and records a failure that is not severe. Nothing latches.
        let RuntimeOperation::AcquireLease {
            instance_alias,
            holder_id,
        } = context.request().operation()
        else {
            return Err(self.refuse_policy_run_context(context, HostCode::PolicyRunRequestInvalid));
        };
        // Workflow #336 PKG-S3 (M-PKG §4.4): a run executes the request its procedure's binding
        // locates, when the binding names a location (the configuration builds both from one
        // `scheduled_execution.package_path`). No package digest is compared.
        let bound_path = lock(
            &self.procedure_manifest,
            HostLocation::RunScheduledContainedTask,
        )?
        .as_ref()
        .and_then(|manifest| manifest.binding(context.procedure_ref()))
        .and_then(|binding| binding.package_path().map(str::to_owned));
        if context.correlation_id() != context.request().correlation_id()
            || context.instance_alias() != instance_alias
            || context.lease_token().owner_epoch() != self.owner_epoch
            || context.lease_token().holder_id() != *holder_id
            || bound_path
                .as_deref()
                .is_some_and(|bound_path| bound_path != task_request.package_path())
        {
            return Err(
                self.refuse_policy_run_context(context, HostCode::PolicyRunIdentityMismatch)
            );
        }
        let resolved = self.resolve_instance(instance_alias)?;
        if resolved.instance_id() != token.instance_id() {
            return Err(
                self.refuse_policy_run_context(context, HostCode::PolicyRunLeaseInstanceMismatch)
            );
        }
        let execution_provenance = resolved.provenance();
        let (task_actor, task_source) = scheduled_request_transport_origin(execution_provenance);
        let request_id = self
            .events
            .issuer()
            .mint_request_id()
            .map_err(|_| RequestFailure::poison_without_terminal(runtime_identifier_error()))?;
        let task_request_message = RuntimeRequest::new(
            request_id,
            context.issued_correlation_id(),
            None,
            task_actor,
            task_source,
            unix_ms_now().map_err(RequestFailure::poison_without_terminal)?,
            RuntimeOperation::RunContainedTask {
                instance_alias: instance_alias.clone(),
                holder_id: *holder_id,
                request: task_request.clone(),
            },
        )
        .map_err(|_| self.refuse_policy_run_context(context, HostCode::PolicyTaskRequestInvalid))?;
        let validated = task_request_message.validate().map_err(|_| {
            self.refuse_policy_run_context(context, HostCode::PolicyTaskRequestInvalid)
        })?;
        let connection_id = ConnectionId::new(POLICY_CONNECTION_VALUE).map_err(|error| {
            RequestFailure::poison_without_terminal(RuntimeHostError::scheduler(
                HostLocation::BuildPolicyConnection,
                &error,
            ))
        })?;
        self.require_business_capacity(self.events.request_links(
            &validated,
            Some(resolved.instance_id()),
            Some(token.lease_id()),
            None,
        ))?;
        // Workflow #336 PKG-S1: every package is read by its path, under the run's deadline. That
        // deadline is bounded by the lease, so the lease is fenced first: a run whose lease has
        // expired is `lease_mismatch`, never a deadline that has passed (host gate key 29).
        self.validated_instance(&validated, token, connection_id)?;
        // RUN-SCOPE (0.12.149; H2, H3): a breach of the run before it executes is told once and
        // refuses the run; its settlement ends the dispatch's lease, as for the run's other
        // refusals before it executes.
        let told = |failure: RequestFailure| {
            self.told_breach(
                failure,
                instance_alias,
                task_request_message.request_id(),
                self.events.request_links(
                    &validated,
                    Some(resolved.instance_id()),
                    Some(token.lease_id()),
                    None,
                ),
            )
        };
        let source_deadline = self
            .contained_task_deadline(task_request, token)
            .map_err(told)?;
        let material_deadline = self.package_material_deadline(source_deadline)?;
        // Workflow #336 L2b: a prerequisite package's admission deadline is the run's own,
        // derived when its layer is admitted.
        let prerequisite_deadline = || {
            self.contained_task_deadline(task_request, token)
                .map_err(told)
                .and_then(|deadline| self.package_material_deadline(deadline))
        };
        // Workflow #429 R-6b2 (register §1.314 answer 8, §1.316): the run's control enters the
        // run registry before its package's preparation, for either provenance, so that a
        // `StopInstanceRun` that names the run while it prepares reaches it and the run ends at
        // its first checkpoint. Its deadline is the one the preparation reads under. A preparation
        // that fails ends as before: its refusal returns, and the run leaves the registry with it.
        let active_run = self.begin_contained_run(
            task_request_message.request_id(),
            resolved.instance_id(),
            false,
            false,
        )?;
        // Workflow #369 H-1 (review M-1): only this path gives its failed lease end a ladder
        // trigger.
        active_run
            .control
            .note_ladder_source(super::recovery_ladder::LadderSource {
                correlation_id: context.issued_correlation_id(),
                recovery: task_request.recovery().cloned(),
                direct: false,
            })
            .map_err(|error| told(run_breach_failure(error)))?;
        let receipt_deadline = self
            .run_receipt_deadline(task_request.response_deadline_ms())
            .map_err(told)?;
        active_run
            .control
            .set_deadline(receipt_deadline)
            .map_err(|error| told(run_breach_failure(error)))?;
        active_run
            .control
            .set_deadline(source_deadline)
            .map_err(|error| told(run_breach_failure(error)))?;
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ScheduledPreparation,
            ContainedTaskCheckpointIdentity::new(
                task_request_message.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        let prepared = if execution_provenance == ExecutionBackendProvenance::PhysicalDevice {
            Some(self.prepare_scheduled_package(
                context.decision_id(),
                instance_alias,
                task_request,
                material_deadline,
                prerequisite_deadline,
            )?)
        } else {
            None
        };
        let admitted_instance = self.validated_instance(&validated, token, connection_id)?;
        // CTX fix round 1 (V13): told as the four checks above are, under the dispatch's run links
        // with the admission's request.
        if admitted_instance.instance_id() != resolved.instance_id()
            || admitted_instance.provenance() != execution_provenance
        {
            return Err(self
                .refuse_policy_run_context(context, HostCode::PolicyRunExecutionIdentityMismatch));
        }
        let (prepared, prerequisites, package_load, standard_pack) = match prepared {
            Some(prepared) => prepared,
            None => self.prepare_scheduled_package(
                context.decision_id(),
                instance_alias,
                task_request,
                material_deadline,
                prerequisite_deadline,
            )?,
        };
        active_run.control.note_package_load(package_load);
        self.note_run_runners(&active_run.control, &prepared)?;
        // Workflow #384 D2-S4 (D2 model §3.2 check 1, at dispatch): a fact refresh runs its
        // package only while the package still qualifies as a reader; one that no longer does is
        // refused before any input, `fact_reader_binding_invalid` with its reader problem.
        let reading_keys = crate::fact_refresh::requested_keys(context);
        if reading_keys.is_some() {
            let descriptor = prepared.package_descriptor();
            if let Some(problem) = descriptor.recognition_problem() {
                return Err(RequestFailure::request(
                    RuntimeHostError::request(
                        HostCode::FactReaderBindingInvalid,
                        HostLocation::RunScheduledContainedTask,
                        RuntimeErrorCode::PackageInvalid,
                    )
                    .with_outcome_values(|outcome| {
                        outcome
                            .instance_id(instance_alias.as_str())
                            .path(Path::new(task_request.package_path()))
                            .reader_problem(problem)
                            .package_id(descriptor.package_id())
                    }),
                    RuntimeReceiptState::Denied,
                    None,
                ));
            }
        }
        // Workflow #373 NAV-6: the run's shared interrupt pages were read in its preparation
        // (Workflow #373 NAV-5: before its prerequisite chain, `prepare_scheduled_package`).
        let outcome_references = lock(
            self.policy()?,
            HostLocation::ValidatePolicyOutcomeDeclaration,
        )?
        .outcome_key_references(context)
        .map_err(|error| {
            if error.is_fatal() {
                RequestFailure::poison_without_terminal(error)
            } else {
                RequestFailure::request(error, RuntimeReceiptState::Denied, None)
            }
        })?;
        let declared_outcome_keys = prepared
            .scheduling_outcome()
            .into_iter()
            .flat_map(|declaration| declaration.outcome_keys())
            .map(str::to_owned)
            .collect::<BTreeSet<_>>();
        // Workflow #390 OUT-1 (FCM O-03): the catalog may reference a subset of the outcomes the
        // package declares; it is refused only for a key the package does not declare. #503 SPC-1
        // (register §1.567): by the policy crate's one comparison, which the standard pack's
        // check, the installer's placement and the workbench's activation call too.
        if !actingcommand_policy::undeclared_outcome_keys(
            &outcome_references,
            context.catalog_task_id(),
            &declared_outcome_keys,
        )
        .is_empty()
        {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::PolicyRunOutcomeDeclarationMismatch,
                    HostLocation::RunScheduledContainedTask,
                    RuntimeErrorCode::InvalidRequest,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        // Since 0.12.200 (`emulator_name.rs`): the emulator under the instance's number is asked for its
        // name before the switch below touches it. Refused, the run ends as one whose switch failed:
        // no record of the run and no terminal, and its failed settlement releases the key.
        self.confirm_emulator_before_access(resolved.instance_id())?;
        // Workflow #437 MAPP-2b (`contracts/device-group.md`, "The switch before a run"): a
        // member of a device group of several brings its application to the front on the run's
        // key, after the run's own checks (so a run they refuse stops nothing) and before its
        // request lifecycle. The switch's time is left out of the run's own: the run's deadline
        // moves on by it and its settlement subtracts it. A failed switch ends the run here, with
        // no record of the run and no terminal, so its failed settlement releases the key with no
        // ladder; the member's switch cooldown has started. An instance alone on its device
        // never comes here. Workflow #437 MAPP-2d: the switch runs inside the dispatch's lease and
        // the run renews it after the switch's startup run; the context keeps the granted token,
        // so from the switch on the run's key is the lease as the scheduler holds it
        // (`HostShared::run_token`): the token the renewal returned, or the granted one when
        // nothing was renewed. The failed settlement's release resolves it the same way
        // (`ensure_scheduled_policy_lease_released`). Workflow #479 IOS-ENTRY (0.12.119): an iOS
        // handset alone on its device switches so too (`HostShared::switches_before_run`): its
        // application not in front, its own startup package brings it there before the run.
        // SWITCH-LONE (0.12.146; the coordinator's ruling of 12-08): so does any instance alone
        // that declares a startup package, on the same path (a fact refresh's run included; a
        // person's direct run of it does not, fix round 1).
        let switched_token = if self
            .run_switch_applies(token.instance_id())
            .map_err(RequestFailure::poison_without_terminal)?
        {
            let links = self.events.request_links(
                &validated,
                Some(resolved.instance_id()),
                Some(token.lease_id()),
                None,
            );
            let lease_ttl_ms = self.contained_task_lease_ttl(task_request)?;
            let (switch_ms, switched) = self
                .switch_before_run(links, &validated, token, connection_id, lease_ttl_ms)
                .map_err(super::switch::switch_runtime_failure)?;
            self.note_policy_run_switch(context.decision_id(), switch_ms)
                .map_err(RequestFailure::poison_without_terminal)?;
            if let Err(failure) = switched {
                return Err(RequestFailure::request(
                    failure,
                    RuntimeReceiptState::Failed,
                    None,
                ));
            }
            active_run.control.postpone_deadline(switch_ms);
            let current = self
                .run_token(token, connection_id)
                .map_err(RequestFailure::poison_without_terminal)?;
            #[cfg(test)]
            if let Some(failure) = self.take_run_failure_after_switch_for_test() {
                return Err(failure);
            }
            Some(current)
        } else {
            None
        };
        let token = switched_token.as_ref().unwrap_or(token);
        let run_links = RuntimeRunLinks::new(context.issued_task_id(), context.issued_run_id());
        self.append_scheduled_request_lifecycle(
            &task_request_message,
            &validated,
            resolved.instance_id(),
            run_links,
            execution_provenance,
        )?;
        if let Err(failure) =
            self.contained_task_deadline(task_request, token)
                .and_then(|deadline| {
                    active_run
                        .control
                        .set_deadline(deadline)
                        .map_err(run_breach_failure)
                })
        {
            return Err(self.cleanup_composite_failure_with_run_links(
                &validated,
                token.clone(),
                connection_id,
                Some(run_links),
                told(failure),
            ));
        }
        // Workflow #463 U1, fix round 2 (rule 6): where the run's admitted runtime budget ends, so
        // that a linear step's closing decision that would outlast it is not made
        // (`RuntimeContainedTask::run_time_left`); read after the switch, which the run's own
        // time leaves out. Fix round 3 (item 4): a read that fails is no failure of the run: the
        // run goes on as it would without the note, nothing is poisoned or recorded, and no
        // closing decision is made in it; the settlement reads the same budget by its own rule
        // and reports what it meets there, as on a Runtime without this read.
        match self.policy_run_budget_end_ms(context.decision_id()) {
            Ok(Some(end_monotonic_ms)) => active_run
                .control
                .note_runtime_budget_end(RuntimeBudgetEnd::At(end_monotonic_ms)),
            Ok(None) => {}
            Err(_) => active_run
                .control
                .note_runtime_budget_end(RuntimeBudgetEnd::Unread),
        }
        // Workflow #463 U1b (`contracts/policy-suspension.md`, "A failure that pauses at its first
        // occurrence"): a pair past the break-in of the package content this run was prepared
        // with ends an unrecorded verdict with `page_confirmation_failed`; the keys are read now,
        // so a value set while the Runtime runs counts from the next run. Fix round 2 (review
        // item 2): a break-in that cannot be read aborts no run, as the budget's end above does
        // not: the run goes on as one outside its break-in, and the host records
        // `policy_break_in_unread` (`HostShared::scheduled_run_past_break_in`). Fix round 3: a
        // content its preparation did not measure too (`content_unmeasured`); what goes up here
        // is what goes up everywhere: a broken lock of the host's run state, or the record that
        // cannot be written.
        if self
            .scheduled_run_past_break_in(context)
            .map_err(RequestFailure::poison_without_terminal)?
        {
            active_run.control.note_past_break_in();
        }
        // Workflow #506 S1 (`contracts/linear-steps.md`, "A bounded loop"): the run is the policy's
        // dispatch, so its package's loop takes its rounds from what the dispatch carries.
        active_run.control.note_policy_dispatch();
        // Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, ruling 12): while books are in
        // use, the catalog task the run is a dispatch of, whose pools' keys its run's end stops
        // when its package books none of them. Workflow #522 BOOK-B4b-1: with those keys by the
        // catalog the dispatch was judged by, which its end adds to those of the catalog in force
        // then; and for a run whose package books, the first of the host among them. Workflow #522
        // BOOK-RB: and for one whose package leaves a key to its own later reading, while the
        // instance's switch is on.
        let reads_back =
            self.note_read_back_keys(active_run.control.run_book(), instance_alias, &prepared);
        if self.book_use.since().is_some() || prepared.has_resource_bookings() || reads_back {
            self.note_book_dispatch(active_run.control.run_book(), context);
        }
        // Workflow #429 R-0b (register §1.238): the policy run shows while it executes, with the
        // request it runs as (the one `contained_runs` tracks) and its package; its guard drops
        // however the run returns.
        let activity = self
            .begin_instance_activity(
                resolved.instance_id(),
                super::instance_activity::ActivityStart::PolicyRun {
                    request_id: task_request_message.request_id(),
                    package_id: prepared.package_label().to_owned(),
                },
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        // Workflow #429 R-12: the task the run's record names, which the routine summary counts.
        let task_label = prepared.task_label().to_owned();
        let executed = self.execute_contained_task_with_lease(
            &task_request_message,
            &validated,
            instance_alias,
            connection_id,
            prepared,
            prerequisites,
            standard_pack,
            task_request,
            token.clone(),
            context.issued_task_id(),
            context.issued_run_id(),
            execution_provenance,
            Some(run_links),
            active_run.control(),
            Some(context.request().request_id()),
            reading_keys,
            crate::fact_refresh::dispatch_parameters(context),
        );
        // R-0b: the run's execution ended (its lease is released, or handed to its ladder).
        drop(activity);
        // Workflow #463 U1b fix round 2 (review item 3): a run that began its package counts in
        // its pair's break-in when it is settled; one that ended before (a refusal of the
        // handset's start gate, a stop at its entry) does not.
        if active_run.control.package_began() {
            self.note_scheduled_package_began(context.decision_id())
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        // Workflow #429 R-12 (register §1.264): the routine summary counts the run as it settled.
        self.note_routine_run(instance_alias, &task_label, &executed)
            .map_err(RequestFailure::poison_without_terminal)?;
        // #385 P-k (Tk-10): a run with a factor segment above 1000 is settled on its budget
        // time; the time its budget clock did not count stays with its dispatch's clock.
        if let Some(reduction) = active_run.control.paced_reduction() {
            self.note_policy_run_pacing(context.decision_id(), reduction)
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        // Slice #316-B4: a scheduled run has no client receipt; its failure returns to the
        // policy driver on this thread. Workflow #369 H-1: its ladder, if any, already holds
        // the instance: the failed lease end handed the key over.
        Ok((task_request_message, executed?))
    }

    #[allow(clippy::too_many_arguments, clippy::let_and_return)]
    fn execute_contained_task_with_lease(
        &self,
        original: &RuntimeRequest,
        request: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        connection_id: ConnectionId,
        prepared: PreparedContainedTask,
        prerequisites: Vec<PreparedContainedTask>,
        standard_pack: super::standard_pack::RunStandardPack,
        task_request: &ContainedTaskRequest,
        token: LeaseToken,
        task_id: IssuedTaskId,
        run_id: IssuedRunId,
        execution_provenance: ExecutionBackendProvenance,
        run_links: Option<RuntimeRunLinks>,
        control: Arc<ContainedRunControl>,
        admission_request_id: Option<RequestId>,
        reading_keys: Option<BTreeSet<String>>,
        dispatched_parameters: Option<crate::fact_refresh::DispatchedParameters>,
    ) -> Result<OperationSuccess, RequestFailure> {
        let scheduled = run_links.is_some();
        // LEASE-GONE (the coordinator's ruling of 12-10, G1): from here on the run executes under
        // its lease, which the lease sweep leaves to it, lapsed, until its host deadline plus the
        // end grace (`HostShared::run_keeps_lease`).
        control.note_lease(token.lease_id());
        // Workflow #455 TK-1 fix round 1 (contracts/package-variables.md, "A variable a rule
        // gives"): of a variable the prepared package says only a rule gives, a policy run reads
        // the dispatched value only when the dispatch took it from its task's rule. A default or
        // a stored value its dispatch resolved under an earlier declaration of the package is
        // left out here, once, for the admission record and the run's parameters alike, so the
        // run holds no value of it and the kernel refuses it below.
        let dispatched_parameters =
            dispatched_parameters.map(|dispatched| dispatched.for_run_of(&prepared));
        // Workflow #463 CH-1 (contracts/package-variables.md, "The run's admission record"): the
        // values handed to the run from outside, as its admission record carries them: a policy
        // run's, those of its dispatch it reads under its prepared package's declaration
        // (`dispatched_variables_read`, the rule `dispatched_variable_values` applies below); a
        // direct run's, those its request gives (judged before its admission, so each is read
        // whole); none for any other run. Fix round 1: each value is handed on as its compact
        // JSON text, here alone, and `AdmittedVariable::list` makes the record by its one rule.
        let read_from_dispatch = dispatched_parameters
            .as_ref()
            .map(|dispatched| prepared.dispatched_variables_read(&dispatched.variables));
        let handed: Vec<(&String, &serde_json::Value)> = match &read_from_dispatch {
            Some(read) => read.iter().map(|entry| (&entry.0, &entry.1)).collect(),
            None => task_request.variables().iter().collect(),
        };
        let admitted_variables = actingcommand_contract::AdmittedVariable::list(
            handed
                .into_iter()
                .map(|(name, value)| (name.as_str(), value.to_string())),
        );
        // Workflow #522 BOOK-B4b-1: whether the run was told to make one turn, by the schedule values
        // it is handed below; a run no policy dispatched makes what its package asks for.
        let one_turn = control.policy_dispatch()
            && crate::resource_booking::told_one_turn(
                dispatched_parameters
                    .as_ref()
                    .map(|dispatched| dispatched.schedule.as_slice())
                    .unwrap_or_default(),
            );
        // Workflow #411 B15 R5 (contracts/remedies.md section 4): a policy run reads the values
        // its dispatch carries, observed at its admission; any other run reads its package's
        // declared defaults. Workflow #411 B8: a policy run also reads the schedule values its
        // dispatch carries, observed at its admission; any other run reads none. Workflow #463
        // V2: a policy run reads the variable values its dispatch carries (`variable_values`),
        // any other run its package's variable defaults. Workflow #463 S3-8: a direct run whose
        // request gives values (judged before its admission, `check_run_variables`) reads them as
        // a policy run reads its dispatch's, by the same overlay; the others their defaults.
        let run_parameters = match dispatched_parameters {
            Some(dispatched) => match dispatched.values {
                Some(values) => {
                    prepared.dispatched_run_parameters(values, dispatched.admitted_at_unix_ms)
                }
                None => prepared.default_run_parameters(),
            }
            .with_variables(prepared.dispatched_variable_values(&dispatched.variables))
            .with_dispatch_schedule(dispatched.schedule, dispatched.admitted_at_unix_ms),
            None if task_request.variables().is_empty() => prepared.default_run_values(),
            None => {
                let given = task_request
                    .variables()
                    .iter()
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect::<Vec<_>>();
                prepared
                    .default_run_parameters()
                    .with_variables(prepared.dispatched_variable_values(&given))
            }
        };
        // Workflow #463 V2 fix round 1, test only: what the run's snapshots are overlaid with.
        #[cfg(test)]
        self.run_parameters_for_test
            .lock()
            .expect("the run parameters of the gate tests")
            .push(run_parameters.clone());
        // Workflow #373 NAV-6: the steps the run's own layers can execute.
        let planned_steps = prerequisites
            .iter()
            .chain(std::iter::once(&prepared))
            .fold(0_u32, |planned, package| {
                planned.saturating_add(package.maximum_executed_steps())
            });
        // Workflow #332 H2f M1: a manual run's release also carries its task/run links, so
        // its run scope closes in its own epoch; `scheduled` keeps the original meaning.
        let release_links = run_links.or(Some(RuntimeRunLinks::new(task_id, run_id)));
        let scheduling_outcome = prepared
            .scheduling_outcome()
            .cloned()
            .map(|declaration| (prepared.game().to_owned(), declaration));
        let expected_stability_declaration = prepared.stability_termination().cloned();
        // R25-2: a `linear_steps` main package's non-poisoning device backend failure is rerun
        // only, so its terminal is not severe (`terminal_failure_severe`).
        let linear_main = prepared.execution_mode() == "linear_steps";
        let expects_post_admission_ocr = prepared.has_post_admission_ocr();
        // RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P1, P4): a breach of the run
        // before it executes ([`run_breach`]) is told once and ends the run's lease as a failed
        // run's, with no terminal, as the run's other refusals before it executes end.
        let breach_before_run = |failure: RequestFailure| {
            let links = self
                .events
                .request_links(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    None,
                )
                .with_task_id(task_id)
                .with_run_id(run_id);
            if let Err(warning) =
                self.warn_run_breach(&failure.error, instance_alias, control.request_id, links)
            {
                return warning;
            }
            self.cleanup_composite_failure_with_run_links(
                request,
                token.clone(),
                connection_id,
                run_links,
                failure,
            )
        };
        let sampling_run_seed = Some(
            contained_task_sampling_seed(&("xorshift64_uniform_rect_v1/run", run_id.transport()))
                .map_err(|_| breach_before_run(sampling_seed_unencoded()))?,
        );
        control.note_package(&prepared).map_err(|_| {
            breach_before_run(run_breach(
                HostCode::ContainedTaskPackageStateInvalid,
                HostLocation::NoteContainedTaskPackage,
            ))
        })?;
        // Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): what the run's end
        // books: its instance, its package's bookings and the keys its adjustments change; a
        // package that books nothing notes nothing while books are not in use.
        // BOOK-B4b-1: and what of the turns it was told to make its bookings count, and its content.
        self.note_book_package(
            &control,
            instance_alias,
            run_id.transport(),
            &prepared,
            one_turn,
        );
        // Workflow #522 BOOK-B4b-4a: the book is written beside the run's terminal. From here on every way
        // out of this function that wrote none (each return below, one added later, a panic) ends the
        // rows in force of the run's instance as this value drops.
        let _book = super::resource_book::BookUntilTerminal::of(self, Arc::clone(&control));
        let mut runtime = RuntimeContainedTask {
            host: self,
            request,
            token: &token,
            instance_alias,
            connection_id,
            task_id,
            run_id,
            execution_provenance,
            control: Arc::clone(&control),
            declared_game_server: (prepared.game().to_owned(), prepared.server().to_owned()),
            admitted_content_hash: control
                .package_load()
                .and_then(|load| load.content_hash.clone()),
            admitted_variables,
            last_frame_id: None,
            last_frame_captured_at: None,
            reading_frames: Vec::new(),
            joined_reading_frames: 0,
            reading_frames_before_effect: 0,
            taken_resource_readings: Vec::new(),
            list_end_frame: None,
            taken_list_readings: Vec::new(),
            unkept_list: None,
            run_readings: RunReadings::default(),
            list_bundle_hash: resource_reading_bundle_hash(prepared.package_label()),
            entry_task_label: prepared.task_label().to_owned(),
            last_step_finished: None,
            adjustment_confirmations: Vec::new(),
            joined_adjustment_confirmations: 0,
            taken_adjustments: Vec::new(),
            adjustment_plan: None,
            diagnostic_frame: None,
            geometry_session: None,
            geometry_frame: None,
            geometry_current: None,
            geometry_basis: None,
            geometry_map: None,
            input_boxes: None,
            display_layout: standard_pack.display_layout,
            display_calibration: standard_pack.display_calibration,
            display_base: {
                let (width, height) = prepared.resolution();
                CaptureExtent::new(width, height)
            },
            geometry_deadline: None,
            geometry_rechecked: false,
            frames_retained: 0,
            effect_before_first_frame: false,
            last_no_picture: None,
            captures_without_picture: 0,
            last_unmeasured: None,
            first_entry_pages: None,
            input_step_action_id: None,
            post_input_action_id: None,
            step_touch_response_us: None,
            pending_input_floor: None,
            last_frame_sequence: None,
            last_capture_input_action_id: None,
            last_capture_acquire_us: None,
            capture_timings: super::capture_timing::CaptureTimings::default(),
            expected_stability_declaration,
            stability: None,
            expects_post_admission_ocr,
            collects_ocr_fields: prepared.has_ocr_fields(),
            post_admission_ocr_observations: 0,
            post_admission_ocr_comparison_recorded: false,
            current_recognition_id: None,
            step_actions: BTreeMap::new(),
            step_index_offset: 0,
            executed_steps: Some(0),
            own_executed_steps: None,
            interrupts: standard_pack.interrupts,
            tables: standard_pack.tables,
            interrupt_steps: 0,
            interrupt_configurations: 0,
            planned_steps,
            next_free_step_index: 0,
            step_shift: 0,
            pinned_step: None,
            interrupt_layer: false,
            entry_preflight_recorded: false,
            retain_entry_scene: false,
            entry_scene: None,
            way_home: false,
            own_package_label: prepared.package_label().to_owned(),
            effects_sent: 0,
            sampling_run_seed,
            used_action_seeds: BTreeSet::new(),
            action_gap_draws: 0,
            finalizing: None,
            capture_evidence: CaptureEvidenceAccumulator::default(),
            configuration_records: 0,
            configuration_capture_recorded: false,
            configuration_input_recorded: false,
            diagnostic_stream: None,
            diagnostic_records: 0,
            task_timing: task_timing::TaskTimingObserver::new(
                control.request_id,
                admission_request_id,
                request.correlation_id(),
                *task_id.transport(),
                *run_id.transport(),
            )
            // Workflow #385 MEM-1: the run's package load, when its preparation measured it.
            .with_package_load(
                control
                    .package_load()
                    .map(|load| (load.elapsed_ms, load.bytes)),
            ),
            diagnostic_step: None,
            diagnostic_physical: None,
            unwritten_selection_record: None,
            reading_keys,
            kernel_clock_failure: None,
            pacing: RunPacing::UNPACED,
            run_parameters,
            breach: None,
            breach_told: false,
            breach_refusal: None,
            external_steps: prepared.external_steps(),
            pending_external_effect: None,
            external_terminal_result: None,
        };
        // Workflow #373 NAV-5 (M-373 §4.4, 「不递归」): a run the host starts itself (a startup
        // package, a ladder rung) keeps today's gate; it never navigates.
        if control.is_host_package()
            && let Some(interrupts) = runtime.interrupts.as_mut()
        {
            interrupts.navigation = None;
        }
        // Zero-input fields confirm the required entry in the interpreter's first capture.
        // Workflow #398 RD-5b (model-398 v1.1 §7.2): a handset's start gate runs before the
        // run's first step; its refusal ends the run with its own code and no input.
        // STORE-FG-2 (design-store-fg §2.2, §2.6): the run's own store update package names its
        // store; the allowlist is checked before the start gate and any capture (an entry check
        // captures before the kernel's own admission), and the start gate does not count that
        // store as another application in front.
        let store_application_id = prepared.store_application_id();
        let started = runtime
            .begin_diagnostic()
            .and_then(|()| runtime.record_initial_configuration(task_request, &prepared));
        // RUN-SCOPE (0.12.149), tests only: a test's requests of the run, before its kernel's.
        #[cfg(test)]
        if started.is_ok() {
            self.run_before_kernel_for_test(instance_alias, &mut runtime);
        }
        let mut execution = if let Err(failure) = started {
            Err(ContainedTaskRunError::Boundary(failure))
        } else if let Err(error) = prepared.refuse_maximum_press(&mut runtime) {
            // Workflow #506 S4 (`contracts/linear-steps.md`, "The maximum"): a package that presses
            // a dialog's maximum, in a run whose spending something may bound, is refused once the
            // run's start is recorded and before anything touches the device: the store's
            // foreground, a handset's start gate, an entry gate's first capture, a prerequisite or
            // navigation layer, the package's own first capture. The kernel's own run asks the
            // same again before its first capture, with the same answer.
            Err(error)
        } else if let Err(error) = prepared.refuse_unready_runners(&mut runtime) {
            // Workflow #501 S4 (the coordinator's ruling, item 1 of what S3 left to S4): a package
            // whose external step names a runner the configuration does not name, or one whose
            // files do not pass their check now, is refused here, before anything touches the
            // device and before any prerequisite, navigation or return-home layer runs
            // (`external_runner_unknown`, `external_runner_hash_mismatch`); the kernel's own run
            // asks the same again after `RunStarted`.
            Err(error)
        } else if let Err(failure) = store_application_id
            .map_or(Ok(()), |store| {
                self.admit_store_foreground(control.instance_id, instance_alias, store)
            })
            .and_then(|()| {
                self.device_state_gate(
                    control.instance_id,
                    instance_alias,
                    &token,
                    connection_id,
                    store_application_id,
                    control.is_idle_rest(),
                )
            })
            // Workflow #373 NAV-5 (§4.4): an entry the page list does not hold is recorded.
            .and_then(|()| runtime.note_unlisted_entry())
        {
            Err(ContainedTaskRunError::Boundary(failure))
        } else if let Err(error) = prepared.refuse_missing_variable(&runtime.run_parameters) {
            // Workflow #455 TK-1 (`contracts/package-variables.md`, "A variable a rule gives"):
            // a run that holds no value of a variable its package declares only a rule gives
            // (a package changed since its dispatch, or a run the host starts itself) has no
            // default to read: the kernel refuses it before any input, a task failure of its own.
            Err(ContainedTaskRunError::Task(error))
        } else if !prerequisites.is_empty() {
            // Workflow #336 L2b: a package with prerequisite packages runs through their gate;
            // Workflow #373 NAV-3a, a page-graph package that declares one included (its entry
            // is checked by the gate, not by the home entry below).
            prerequisite::run_gated(&prepared, &prerequisites, &mut runtime)
        } else if runtime.navigates()
            && !(prepared.has_post_admission_ocr() && prepared.maximum_executed_steps() == 0)
            && (task_request.recovery().is_none() || prepared.required_entry_pages().is_none())
        {
            // Workflow #373 NAV-5 (M-373 §4.4 ②): with navigation data, the entry gate checks
            // every package whose entry pages are listed and navigates when it does not pass,
            // in place of the return-home fallback (R16, R23). A request's own recovery package
            // is an explicit layer (below), and the navigation follows it.
            runtime.run_navigated(&prepared)
        } else if prepared.required_entry_pages().is_some()
            && !(prepared.has_post_admission_ocr() && prepared.maximum_executed_steps() == 0)
        {
            self.run_preflighted_contained_task(
                instance_alias,
                task_request,
                &prepared,
                &mut runtime,
            )
        } else if let Some(keys) = runtime.reading_keys.clone() {
            // Workflow #384 D2-S4: a fact refresh run reads only its requested keys.
            let execution = prepared.run_for_reading_keys(&mut runtime, &keys);
            execution.and_then(|outcome| runtime.with_layer_end(outcome))
        } else if control.is_host_package() {
            // Workflow #390 EXEC-3 (R24): a run the host starts itself begins a page-graph
            // application entry with its effect; the kernel still owns its run loop.
            let execution = prepared.run_host_package(&mut runtime);
            execution.and_then(|outcome| runtime.with_layer_end(outcome))
        } else {
            let execution = prepared.run(&mut runtime);
            // Workflow #373 NAV-6: the run's steps include those of its interrupt layers.
            execution.and_then(|outcome| runtime.with_layer_end(outcome))
        };
        // Workflow #522 (since 0.12.205): a run the policy dispatched whose first frame gave its
        // calibrated instance no factor is recovered as one that met a page no package knows: the
        // return-home package's run measures anew, then the startup package's after the
        // application's restart. A person's run keeps the refusal as its end; so does a run the
        // host starts itself, a ladder's rung among them, whose climb then goes on to the next
        // rung at once.
        if control.policy_dispatch() {
            runtime.end_unmeasured_first_frame(&mut execution);
        }
        // RUN-SCOPE (0.12.149; the coordinator's ruling of 12-09, P2, P3; P5 B5): a run that met a
        // breach of its own account ends failed with its first one, whatever its kernel returned;
        // a success its `Finalizing` did not announce is such a breach. A failure that poisons
        // stays.
        runtime.settle_breach(&mut execution);
        // Workflow #398 RD-2 (model-398 v1.1 §4.4): a device failure met while the watch sees the
        // instance's handset at another state than `device` ends the run with `device_link_lost`,
        // the device failure its `caused_by` link; the run sends nothing more to the device. Since
        // 0.12.197 a failure of the run's display map or task geometry, and any failure while the
        // link is `unwatched`, keeps its own code; since 0.12.198 so does a verdict of the run
        // itself (its navigation, a page or a dialog it met). The lost link explains the failure,
        // so a device failure the device layer called fatal no longer poisons the Runtime (only
        // this handset's run ends); a select record's poison below still joins.
        // RUN-SCOPE: a breach of the run is no device failure and keeps its code.
        if let Err(
            ContainedTaskRunError::Boundary(failure)
            | ContainedTaskRunError::NonfatalOperation(failure),
        ) = &mut execution
            && !is_run_breach(failure)
            && let Some(lost) = self
                .device_link_lost(control.instance_id, &failure.error)
                .map_err(RequestFailure::poison_without_terminal)?
        {
            failure.poison_runtime = lost.is_fatal();
            // A scheduled run's terminal outcome is its task failure's: the lost link, which
            // pauses no task by itself.
            if let Some(evidence) = &mut failure.task_failure {
                evidence.outcome = lost.outcome();
                evidence.severe = lost.is_fatal();
            }
            *failure.error = lost;
        }
        // Workflow #308: a select record that could not be written after the confirmation
        // capture ended the run is already in the ledger as its own failure; the run's failure
        // keeps its code, carries its poison, and joins it only when the ledger refused it.
        if let Some((poisoned, unrecorded)) = runtime.unwritten_selection_record.take() {
            let poison = poisoned.is_some();
            match &mut execution {
                Err(
                    ContainedTaskRunError::Boundary(failure)
                    | ContainedTaskRunError::NonfatalOperation(failure),
                ) => {
                    if let Some(record_error) = &unrecorded {
                        *failure.error = failure
                            .error
                            .as_ref()
                            .clone()
                            .with_related_failure("selection_record", record_error);
                    }
                    failure.poison_runtime |= poison || unrecorded.is_some();
                }
                // The interpreter returns a run-ending error whenever it leaves a select record
                // to the runtime. A record the ledger refused, or whose own failure poisoned,
                // stays the Runtime's; RUN-SCOPE fix round 1 (U4): with that record's own failure
                // (joined with the ledger's refusal of its failure record, when there is one),
                // never `contained_task_selection_record_unreturned`.
                // RUN-SCOPE (0.12.149; P5 B10): any other return is a breach of this run's own
                // account ([`run_breach`]), met once its kernel returned and before any terminal:
                // the run ends failed with `contained_task_selection_record_unreturned`, told once.
                _ => {
                    execution = Err(match unrecorded.or(poisoned) {
                        Some(selection_failure) => ContainedTaskRunError::Boundary(
                            RequestFailure::poison_without_terminal(selection_failure),
                        ),
                        None => {
                            let breach = run_breach(
                                HostCode::ContainedTaskSelectionRecordUnreturned,
                                ContractLocation::RunContainedTask,
                            );
                            match runtime.keep_breach(&breach.error) {
                                Ok(()) => ContainedTaskRunError::NonfatalOperation(breach),
                                Err(warning) => ContainedTaskRunError::Boundary(warning),
                            }
                        }
                    });
                }
            }
        }
        if let Err(ContainedTaskRunError::Task(error)) = &execution {
            runtime
                .task_timing
                .task_failure(error.timing(), error.timing_check_position());
        }
        runtime.recheck_task_geometry(&mut execution);
        // Workflow #479 IOS-ENTRY (0.12.119; `contracts/device-binding.md`, "An iOS handset", "A
        // portrait frame at the entry"): on an iOS handset, a run's first frame that its frame gate
        // refused for the other orientation than its package's (`orientation_mismatch` at
        // `display_map_build`), before its main package started, shows no page of the game, which
        // is not in front in its orientation: the run ends with `contained_task_page_unknown`,
        // the gate's refusal whole as its cause, so the entry's block and its recovery take it as
        // any screen the package does not know. Any other refusal, a later frame, a run whose main
        // package started (an entry fact that says so, or an application entry's effect before
        // the frame, as a startup run's restart) and every other instance end as before. Workflow
        // #522 (since 0.12.205): so does a run on any other handset, but for one the host starts
        // itself, a ladder's rung among them, whose climb goes on to its next rung at once; and on
        // every handset, where the run's entry check asked for that frame, the check is recorded
        // as any that matched no page and closed with this failure, so the run failed at its entry.
        if let Err(ContainedTaskRunError::Task(error)) = &mut execution
            && runtime.frames_retained == 1
            && !runtime.effect_before_first_frame
            && !control.run_entry().started
            && orientation_refusal(error)
            && self
                .portrait_start_is_unknown(control.instance_id, control.is_host_package())
                .map_err(RequestFailure::poison_without_terminal)?
        {
            error.end_as(SharedCode::ContainedTaskPageUnknown.code());
            let ended = error.outcome();
            if let Err(failure) = runtime.close_first_entry_check(&ended) {
                execution = Err(ContainedTaskRunError::Boundary(failure));
                runtime.settle_breach(&mut execution);
            }
        }
        // Workflow #479 IOS-BLACK (since 0.12.135; `contracts/device-binding.md`, "The black
        // picture"): a run that ends with a task failure while its latest captures saw no picture
        // (a wait for a page that spent its window on them) names the last of them as that
        // failure's cause, `caused_by`; the failure's code and everything else stay its own.
        if let Err(ContainedTaskRunError::Task(error)) = &mut execution
            && let Some(cause) = runtime.last_no_picture.take()
        {
            error.add_caused_by(cause);
        }
        // Workflow #522 (since 0.12.205; `contracts/display-adapter.md` section 15): so does one
        // whose latest capture gave its calibrated instance no factor (the wait after the
        // application's start that spent its window on such frames), unless the failure names that
        // refusal already (the handling of a screen no page is recognised on, which ends the run on
        // such a frame after a press).
        if let Err(ContainedTaskRunError::Task(error)) = &mut execution
            && let Some(cause) = runtime.last_unmeasured.take()
            && !names_cause(error, &cause)
        {
            error.add_caused_by(cause);
        }
        // #385 P-k (Tk-10): the run's last factor segment ends with its execution; the time its
        // budget clock did not count is kept for its settlement.
        if runtime.pacing.open.is_some() {
            let now = runtime.monotonic_now();
            runtime.pacing.close(now);
        }
        if let Some(reduction) = runtime.pacing.reduction {
            control.note_paced_reduction(reduction);
        }
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            ContainedTaskCheckpointPoint::ExecutionEnded,
            ContainedTaskCheckpointIdentity::new(
                request.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        // #411 A64 (ruling C-43): a run that reached its deadline enters its end phase before any
        // of its end work; its end runs under the lease its end grace renewed (`end_token`).
        // ISO-5a (#419, ISO-M rows A08, A11; C-43 point 3): so does every other run end (success,
        // another failure, a cancel) while it holds its lease; a failure that poisons (a ledger
        // failure) ends the run as before.
        let deadline_end = reached_deadline(&execution);
        let poisoned = matches!(&execution,
            Err(ContainedTaskRunError::Boundary(failure) | ContainedTaskRunError::NonfatalOperation(failure))
                if failure.poison_runtime);
        // LEASE-GONE (the coordinator's ruling of 12-10, G2): whatever the run ended with, its end
        // enters the end phase while the scheduler holds its lease, lapsed or not; G3: a lease the
        // scheduler holds no more ends the run here, with no terminal and nothing that needs the
        // lease (`HostShared::end_run_without_lease`). Fix round 1 (V4): a run at its deadline
        // whose failure poisons (a select record the ledger refused) and whose lease is gone ends
        // with that failure, which stays the Runtime's; G3 never makes it one run's.
        let end_token = if deadline_end || !poisoned {
            match self.enter_run_end_phase(
                request,
                &token,
                connection_id,
                &control,
                deadline_end,
            )? {
                RunEndLease::Kept(end_token) => end_token,
                RunEndLease::Gone(gone) => {
                    return Err(self.end_run_without_lease(&mut runtime, execution, *gone));
                }
            }
        } else {
            token.clone()
        };
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            ContainedTaskCheckpointPoint::EndWork,
            ContainedTaskCheckpointIdentity::new(
                request.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        runtime.task_timing.begin_finalization();
        let post_admission_ocr_failure_diagnostic = match &execution {
            Err(ContainedTaskRunError::Task(error)) => {
                runtime.record_post_admission_ocr_failure(error.code().as_str(), error.detail())
            }
            _ => Ok(()),
        };
        // RUN-SCOPE (0.12.149; P5 C3, B12): a failure diagnostic that breaches the run's own
        // account (a detail over its bound, a diagnostic its run cannot name) is not written; the
        // run keeps its own failure, and the breach is told once. Any other failure is as before.
        let post_admission_ocr_failure_diagnostic = match post_admission_ocr_failure_diagnostic {
            Err(failure) if is_run_breach(&failure) => runtime.keep_breach(&failure.error),
            diagnostic => diagnostic,
        };
        let fatal = post_admission_ocr_failure_diagnostic.is_err()
            || matches!(&execution,
                Err(ContainedTaskRunError::Boundary(failure) | ContainedTaskRunError::NonfatalOperation(failure))
                    if failure.poison_runtime || failure.error.is_fatal());
        let capacity_refused = matches!(&execution,
            Err(ContainedTaskRunError::Boundary(failure) | ContainedTaskRunError::NonfatalOperation(failure))
                if failure.error.code() == SharedCode::CapacityAdmissionRefused.as_str()
                    && !failure.error.is_fatal());
        // Workflow #531 (since 0.12.205): the run's one summary of what its captures measured, before
        // its terminal, whatever the run ended with but a failure of the Runtime's. Refused by the
        // ledger it is handled as a diagnostic that could not be ended, below.
        let summarized = if fatal {
            Ok(())
        } else {
            runtime.record_capture_timings()
        };
        // The refusal already carries its Ledger fact reference. Abort the unpublished
        // diagnostic if its new bytes were refused; task terminal/settlement still run.
        let diagnostic_result = summarized.and_then(|()| {
            if fatal || capacity_refused {
                runtime.abort_diagnostic()
            } else {
                runtime.finish_diagnostic(&execution)
            }
        });
        #[cfg(test)]
        self.consume_contained_task_checkpoint_for_test(
            ContainedTaskCheckpointPoint::DiagnosticEnded,
            ContainedTaskCheckpointIdentity::new(
                request.request_id(),
                token.instance_id(),
                token.lease_id(),
            ),
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        if let Err(mut failure) = diagnostic_result {
            failure.error = Box::new(match &execution {
                Err(ContainedTaskRunError::Task(error)) => {
                    let primary = match &post_admission_ocr_failure_diagnostic {
                        Err(prior) => prior
                            .error
                            .as_ref()
                            .clone()
                            .with_related_failure("diagnostic_cleanup", &failure.error),
                        Ok(()) => failure.error.as_ref().clone(),
                    };
                    primary.with_related_failure(
                        "prior_task",
                        &RuntimeHostError::relayed_request(
                            error.code().as_str(),
                            ContractLocation::RunContainedTask.as_str(),
                            RuntimeErrorCode::BackendOperationFailed,
                        ),
                    )
                }
                Err(
                    ContainedTaskRunError::Boundary(error)
                    | ContainedTaskRunError::NonfatalOperation(error),
                ) if error.error.is_fatal() => error
                    .error
                    .as_ref()
                    .clone()
                    .with_related_failure("diagnostic_cleanup", &failure.error)
                    .into_fatal(),
                Err(
                    ContainedTaskRunError::Boundary(error)
                    | ContainedTaskRunError::NonfatalOperation(error),
                ) => failure
                    .error
                    .as_ref()
                    .clone()
                    .with_related_failure("prior_task", &error.error),
                Ok(_) => *failure.error,
            });
            if let Err(cleanup) = runtime.abort_diagnostic() {
                failure.error = Box::new(
                    failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("diagnostic_cleanup", &cleanup.error),
                );
            }
            execution = Err(ContainedTaskRunError::Boundary(failure));
        }
        let task_timing = runtime.task_timing.snapshot();
        if let Err(
            ContainedTaskRunError::Boundary(failure)
            | ContainedTaskRunError::NonfatalOperation(failure),
        ) = &mut execution
        {
            failure.error.lifecycle.task_timing = Some(task_timing.clone());
        }
        let finalizing = runtime.finalizing;
        let executed_steps = runtime.executed_steps;
        let own_executed_steps = runtime.own_executed_steps;
        let taken_resource_readings = std::mem::take(&mut runtime.taken_resource_readings);
        // Workflow #428 S168-4: the lists the run read whole.
        let taken_list_readings = std::mem::take(&mut runtime.taken_list_readings);
        // MARK-LOUD: what the run judged of its readings, which only a success's end reads.
        let run_readings = std::mem::take(&mut runtime.run_readings);
        // Workflow #384 D2-S3: the plan of the run's adjustments and their confirmation frames.
        let adjustment_plan = runtime.adjustment_plan.take();
        let confirmation_frames = runtime
            .adjustment_confirmations
            .iter()
            .map(|(_, frame_id, _)| *frame_id)
            .collect::<Vec<_>>();
        let mut capture_evidence = std::mem::take(&mut runtime.capture_evidence);
        let breach_told = std::cell::Cell::new(runtime.breach_told);
        // Workflow #501 S4 (LD4): the result of the external step the run ended in, when its
        // program did not exit by itself; a failed or cancelled terminal carries it.
        let external_result = runtime.external_terminal_result.take();
        // Since 0.12.181 (the coordinator's ruling of 12-19): the span of the last input the
        // run's last step committed, which an unconfirmed step's failure names.
        let step_touch_response_us = runtime.step_touch_response_us;
        drop(runtime);
        // #411 A64 (ruling C-43): the terminal and the lease end use the renewed token.
        let token = end_token;
        // RUN-SCOPE (0.12.149; P4; P5 H5): a breach of the run's own account met in its end work
        // (its capture summary, the publication of its readings) is told under the run's links,
        // once per run with every breach the run met before.
        let end_links = self
            .events
            .request_links(
                request,
                Some(token.instance_id()),
                Some(token.lease_id()),
                None,
            )
            .with_task_id(task_id)
            .with_run_id(run_id);
        let warn_breach = |error: &RuntimeHostError| {
            if breach_told.replace(true) {
                return Ok(());
            }
            self.warn_run_breach(error, instance_alias, control.request_id, end_links.clone())
        };
        // Workflow #457: a direct run whose terminal step returns a failure that does not poison
        // (the fact store refused a list or a reading it would publish, a store update's refusal,
        // a refused settlement projection, each committing a failed terminal; a terminal already
        // committed) ends its lease before it answers, with the run's current token (`token`, the
        // end phase's). The coordinator's ruling on #1706: a failed run's lease ends as this
        // function ends it for a failed direct run whose terminal was written
        // (`cleanup_composite_failure_with_run_links`: the backend-failure lease end, the ladder
        // `rules.direct_runs` admits for the failure's own code, the lapsed session's close; a run
        // on a borrowed key leaves the key with the run that lent it, Workflow #437 MAPP-2a); a
        // cancelled run's as its cancel path below ends it. The run answers its own failure,
        // unchanged; a lease end that fails is the failure's `cleanup` link
        // (`RequestFailure::with_cleanup_failure`; a fatal one poisons, as at every lease end). A
        // policy run's or a host run's failure returns as before: its settlement
        // (`ensure_scheduled_policy_lease_released`) or the key's holder (`release_host_key`) ends
        // its lease; a failure that poisons is left to the request door, as before.
        let give_back = |held: LeaseToken, refused: RequestFailure, end: TerminalStepEnd| {
            if scheduled || refused.poison_runtime || refused.error.is_fatal() {
                return refused;
            }
            #[cfg(test)]
            if self
                .direct_run_terminal_release_off_for_test
                .load(Ordering::Acquire)
            {
                return refused;
            }
            // Workflow #522 BOOK-B4b-4a: nothing for a run whose terminal was written, failed or not.
            self.stop_book_of_unended_run(control.request_id);
            match end {
                TerminalStepEnd::FailedRun => self.cleanup_composite_failure_with_run_links(
                    request,
                    held,
                    connection_id,
                    run_links,
                    refused,
                ),
                // As the cancel path below: a reset that failed fenced the instance, and the
                // lease ends as a failed run's lease end does without its ladder.
                TerminalStepEnd::CancelledRun { reset_failed: true } => match self
                    .cleanup_token(&held, connection_id, LeaseReleaseReason::BackendFailure)
                    .and_then(|()| self.close_lapsed_run_session(&held))
                {
                    Ok(()) => refused,
                    Err(error) => refused.with_cleanup_failure(error),
                },
                TerminalStepEnd::CancelledRun {
                    reset_failed: false,
                } => match self.release_lease(
                    request,
                    original.request_id(),
                    &held,
                    connection_id,
                    release_links,
                ) {
                    Ok(_) => refused,
                    Err(release_failure) => self.cleanup_composite_failure_with_run_links(
                        request,
                        held,
                        connection_id,
                        run_links,
                        refused.with_cleanup_failure(*release_failure.error),
                    ),
                },
            }
        };
        // RUN-SCOPE fix round 1 (U6; the coordinator's ruling of 12-09, P3): a run that ends with
        // a breach of its own account hands its failed terminal to no recovery ladder, whatever
        // `recovery_ladder.triggers` lists (a code prefix that matches the breach's code
        // included): once the terminal is written, the run takes it off its own control, as a
        // boundary terminal's is taken below, so its lease end finds no trigger. Only the run's
        // own knowledge decides (its failure is a breach); the settlement and the ladder are as
        // before.
        let no_ladder_for_breach = |error: &RuntimeHostError| -> Result<(), RequestFailure> {
            if error.is_run_breach() {
                control
                    .take_failed_terminal()
                    .map_err(RequestFailure::poison_without_terminal)?;
            }
            Ok(())
        };
        let outcome = match execution {
            Ok(outcome) => outcome,
            Err(
                ContainedTaskRunError::Boundary(mut failure)
                | ContainedTaskRunError::NonfatalOperation(mut failure),
            ) => {
                let cancellation = if matches!(
                    failure.error.projection().code,
                    RuntimeErrorCode::ContainedTaskDeadlineExceeded
                        | RuntimeErrorCode::ContainedTaskCancelled
                        | RuntimeErrorCode::ContainedTaskPaused
                ) {
                    let reason = control.cancellation_reason(
                        self.monotonic_ms()
                            .map_err(RequestFailure::poison_without_terminal)?,
                    );
                    // RUN-SCOPE (0.12.149; P5 H5): a cancellation the run's control does not hold
                    // is a breach of the run's own account ([`run_breach`]): the run ends failed
                    // with `contained_task_cancellation_state_missing` as any failure below, told
                    // once.
                    if reason.is_none() {
                        let breach = run_breach(
                            HostCode::ContainedTaskCancellationStateMissing,
                            HostLocation::FinalizeContainedTaskCancellation,
                        );
                        warn_breach(&breach.error)?;
                        failure = breach;
                    }
                    reason
                } else {
                    None
                };
                if let Some(reason) = cancellation {
                    // Workflow #429 R-6 (register §1.302) and R-6b2 (§1.314 R6B-2, §1.316): a run
                    // that `StopInstanceRun` stopped, a client's direct run or a policy run, is
                    // reset by the Runtime with the run's own lease, before its terminal and its
                    // lease end; a direct run's client owes no `SafeReset`. A reset that failed
                    // fenced the instance only (#419), and the lease ends below as a failed one
                    // does. On a policy run only that stop asks `ClientRequested`.
                    let runtime_stop = reason == ContainedTaskCancellationReason::ClientRequested
                        && control.take_runtime_stop();
                    let reset_failed = runtime_stop
                        && self.reset_stopped_run(
                            request,
                            &token,
                            connection_id,
                            &control,
                            release_links,
                            execution_provenance,
                        )?;
                    let terminal_outcome = if scheduled {
                        TaskOutcome::Failure
                    } else {
                        TaskOutcome::Cancelled
                    };
                    let capture_summary = summary_unless_capacity_refused(
                        capture_evidence.finalize(terminal_outcome, self),
                        &warn_breach,
                    )
                    .map_err(|summary_failure| {
                        self.cleanup_composite_failure_with_run_links(
                            request,
                            token.clone(),
                            connection_id,
                            run_links,
                            summary_failure,
                        )
                    })?;
                    let (capture_summary, summary_refusal) = match capture_summary {
                        Ok(summary) => (Some(summary), None),
                        Err(refusal) => (None, Some(refusal)),
                    };
                    let task_terminal = self.append_contained_task_terminal(
                        request,
                        &token,
                        ContainedTaskTerminalDraft {
                            task_id,
                            run_id,
                            outcome: terminal_outcome,
                            intent_already_recorded: finalizing.is_some(),
                            final_page: None,
                            executed_steps,
                            own_executed_steps: None,
                            failure: Some(failure.error.outcome()),
                            failure_severe: false,
                            scheduling_outcome: None,
                            selected_scheduling_outcome: None,
                            designated_effect_caps: Vec::new(),
                            capture_summary,
                            task_timing: Some(task_timing.clone()),
                            resource_readings: None,
                            update_clear_alias: None,
                            external_result,
                        },
                    );
                    let task_terminal = task_terminal.map_err(|refused| {
                        give_back(
                            token.clone(),
                            refused,
                            TerminalStepEnd::CancelledRun { reset_failed },
                        )
                    })?;
                    if let Some(refusal) = &summary_refusal {
                        *failure.error = failure
                            .error
                            .as_ref()
                            .clone()
                            .with_related_failure("cleanup", refusal);
                    }
                    if scheduled {
                        failure.terminal = Some(terminal(&task_terminal));
                        failure.task_failure = Some(TaskFailureEvidence {
                            outcome: failure.error.outcome(),
                            severe: false,
                        });
                        // Workflow #429 R-6b2 (register §1.314 (i), (l), §1.316): a stopped policy
                        // run notes no ladder trigger, whatever `recovery_ladder.triggers` lists,
                        // also when its reset failed and fenced the instance: its committed
                        // terminal is taken off its control, so its lease ends as a failed run's
                        // and its terminal starts no ladder of its own. The fence a failed reset
                        // leaves is handed on as every fence is, by the lease sweep
                        // (`hand_resource_fences_to_ladders`), to a `resource_fence` ladder or to
                        // a person. Its settlement (`stopped`) follows on the policy lane.
                        if runtime_stop {
                            control
                                .take_failed_terminal()
                                .map_err(RequestFailure::poison_without_terminal)?;
                        }
                        return Err(self.cleanup_composite_failure_with_run_links(
                            request,
                            token,
                            connection_id,
                            run_links,
                            failure,
                        ));
                    }
                    if reset_failed {
                        // Workflow #429 R-6: the fenced instance's lease ends as a failed run's.
                        let release_reason = LeaseReleaseReason::BackendFailure;
                        let ended = self
                            .cleanup_token(&token, connection_id, release_reason)
                            .and_then(|()| self.close_lapsed_run_session(&token));
                        if let Err(error) = ended {
                            return Err(if error.is_fatal() {
                                RequestFailure::poison_without_terminal(error)
                            } else {
                                RequestFailure::request(
                                    error,
                                    RuntimeReceiptState::Failed,
                                    Some(terminal(&task_terminal)),
                                )
                            });
                        }
                    } else if let Err(release_failure) = self.release_lease(
                        request,
                        original.request_id(),
                        &token,
                        connection_id,
                        release_links,
                    ) {
                        return Err(self.cleanup_composite_failure_with_run_links(
                            request,
                            token,
                            connection_id,
                            run_links,
                            release_failure,
                        ));
                    }
                    return Ok(OperationSuccess {
                        state: RuntimeReceiptState::Cancelled,
                        terminal: Some(terminal(&task_terminal)),
                        result: RuntimeResult::ContainedTaskCancelled {
                            run_id: *run_id.transport(),
                            task_id: *task_id.transport(),
                            task_request_id: original.request_id(),
                            response_deadline_monotonic_ms: Some(control.deadline()),
                            reason,
                            lease_terminal: Some(ContainedTaskLeaseTerminal::Released),
                        },
                        failure_outcome: None,
                    });
                }
                let task_failure = if scheduled {
                    failure.task_failure.clone()
                } else {
                    None
                };
                let (task_outcome, severe) = match &task_failure {
                    Some(evidence) => (evidence.outcome.clone(), evidence.severe),
                    None => (
                        failure.error.outcome(),
                        failure.poison_runtime || failure.error.is_fatal(),
                    ),
                };
                let failure_severe = terminal_failure_severe(
                    severe,
                    &task_outcome,
                    failure.poison_runtime,
                    linear_main,
                );
                // A policy run whose failure carries no task failure evidence (a handset start
                // gate's refusal, among others) commits its terminal as a direct run does, with
                // the failure's own outcome, whenever
                // `policy_run_boundary_terminal` admits it; every other such run ends as before,
                // with no terminal: its own lease end below releases a lease still current, and
                // only a lease already gone gets its release from the run's settlement
                // (`ensure_scheduled_policy_lease_released`).
                let boundary_terminal = scheduled
                    && task_failure.is_none()
                    && self.policy_run_boundary_terminal(
                        &control,
                        &token,
                        &failure,
                        &task_outcome,
                        failure_severe,
                    )?;
                if task_failure.is_some()
                    || !scheduled && !failure.poison_runtime
                    || boundary_terminal
                {
                    let capture_summary = match summary_unless_capacity_refused(
                        capture_evidence.finalize(TaskOutcome::Failure, self),
                        &warn_breach,
                    ) {
                        Ok(Ok(summary)) => Some(summary),
                        // #411 A34: the run's terminal still comes; the refusal is kept.
                        Ok(Err(refusal)) => {
                            *failure.error = failure
                                .error
                                .as_ref()
                                .clone()
                                .with_related_failure("cleanup", &refusal);
                            None
                        }
                        // A policy run whose failure carries no task failure evidence writes no
                        // terminal when its capture summary failed for another cause than a
                        // capacity refusal, neither poisoning nor fatal: its own failure stays the
                        // primary one, with the summary's failure as its `cleanup` link (as a
                        // capacity refusal is kept above), and it ends with no terminal, as such a
                        // run ended before 0.12.147. Every other run returns the summary's
                        // failure, as before.
                        Err(summary_failure)
                            if boundary_terminal
                                && !summary_failure.poison_runtime
                                && !summary_failure.error.is_fatal() =>
                        {
                            *failure.error = failure
                                .error
                                .as_ref()
                                .clone()
                                .with_related_failure("cleanup", &summary_failure.error);
                            return Err(self.cleanup_composite_failure_with_run_links(
                                request,
                                token,
                                connection_id,
                                run_links,
                                failure,
                            ));
                        }
                        Err(summary_failure) => {
                            return Err(self.cleanup_composite_failure_with_run_links(
                                request,
                                token,
                                connection_id,
                                run_links,
                                summary_failure,
                            ));
                        }
                    };
                    let event = self.append_contained_task_terminal(
                        request,
                        &token,
                        ContainedTaskTerminalDraft {
                            task_id,
                            run_id,
                            outcome: TaskOutcome::Failure,
                            intent_already_recorded: finalizing.is_some(),
                            final_page: None,
                            executed_steps,
                            own_executed_steps: None,
                            failure: Some(task_outcome),
                            failure_severe,
                            scheduling_outcome: None,
                            selected_scheduling_outcome: None,
                            designated_effect_caps: Vec::new(),
                            capture_summary,
                            task_timing: Some(task_timing.clone()),
                            resource_readings: None,
                            update_clear_alias: None,
                            external_result,
                        },
                    );
                    let event = event.map_err(|refused| {
                        give_back(token.clone(), refused, TerminalStepEnd::FailedRun)
                    })?;
                    failure.terminal = Some(terminal(&event));
                    // Such a terminal is handed to no ladder, as a stopped policy run's is not
                    // (above): it is taken off the run's control here, so the run's lease end
                    // finds no trigger, starts no ladder at the task stage and notes no ladder
                    // hold for its settlement.
                    if boundary_terminal {
                        control
                            .take_failed_terminal()
                            .map_err(RequestFailure::poison_without_terminal)?;
                    }
                    // RUN-SCOPE fix round 1 (U6): nor is a breach's.
                    no_ladder_for_breach(&failure.error)?;
                    if failure.error.lifecycle.capacity.is_none()
                        && task_failure.as_ref().is_none_or(|evidence| {
                            evidence.outcome.code().as_str() == failure.error.code()
                        })
                    {
                        let _ = failure
                            .error
                            .diagnostics()
                            .recorded_event()
                            .set(*event.event_id());
                    }
                }
                return Err(self.cleanup_composite_failure_with_run_links(
                    request,
                    token,
                    connection_id,
                    run_links,
                    failure,
                ));
            }
            Err(ContainedTaskRunError::Task(error)) => {
                if spelled(
                    error.code().as_str(),
                    &[
                        ExecutionKernelCode::ContainedTaskGuardRefused.code(),
                        ExecutionKernelCode::ContainedTaskGuardTargetMissing.code(),
                        ExecutionKernelCode::ContainedTaskGuardTargetInvalid.code(),
                        SharedCode::ContainedTaskGuardEvaluationFailed.code(),
                    ],
                ) && let Err(pin_failure) =
                    capture_evidence.pin_last(PinnedFrameReason::GuardRejection)
                {
                    // RUN-SCOPE (0.12.149; P5 H5): a pin the run's own summary refuses is a
                    // breach of the run, told once; the run keeps its own failure and its
                    // terminal, without that pin.
                    let pin_failure = if is_run_breach(&pin_failure) {
                        warn_breach(&pin_failure.error).err()
                    } else {
                        Some(pin_failure)
                    };
                    if let Some(pin_failure) = pin_failure {
                        return Err(self.cleanup_composite_failure_with_run_links(
                            request,
                            token,
                            connection_id,
                            run_links,
                            pin_failure,
                        ));
                    }
                }
                let (capture_summary, summary_refusal) = match summary_unless_capacity_refused(
                    capture_evidence.finalize(TaskOutcome::Failure, self),
                    &warn_breach,
                ) {
                    Ok(Ok(summary)) => (Some(summary), None),
                    // #411 A34: the run's terminal still comes; the refusal is kept.
                    Ok(Err(refusal)) => (None, Some(refusal)),
                    Err(summary_failure) => {
                        return Err(self.cleanup_composite_failure_with_run_links(
                            request,
                            token,
                            connection_id,
                            run_links,
                            summary_failure,
                        ));
                    }
                };
                let mut task_error = RuntimeHostError::relayed_request(
                    error.code().as_str(),
                    ContractLocation::RunContainedTask.as_str(),
                    if error.code().as_str()
                        == SharedCode::ApplicationEffectRequiresAssignedApplication.as_str()
                    {
                        RuntimeErrorCode::InvalidRequest
                    } else {
                        RuntimeErrorCode::BackendOperationFailed
                    },
                );
                // Workflow #386 SR-1: a kernel failure that carries the values its code declares (a
                // sampling timeout's `attempts`, `timeout_ms` and `stage`; a sampling budget's
                // `required_ms` and `remaining_ms`) keeps them on the terminal and the receipt.
                // Workflow #463 U1b: a closing decision that found a screen the package never
                // recorded names its frame whichever code the run ends with, so the failure's
                // outcome gains `artifact_id` also where the code carries no values of its own.
                if error.has_values() || error.closing_found_unrecorded() {
                    let values = error.outcome();
                    // #411 A15: an unconfirmed step also names the frame of the run's `Failure`
                    // pin, and so (Workflow #463 U1) does a linear step that met a screen its
                    // package never recorded: the run's last frame, the decision's; #411 A30: a
                    // guard refusal names the frame the guard judged on, its `GuardRejection` pin.
                    // Each is read before the summary moves into the terminal's draft. Workflow
                    // #463 U1b: the linear step's pin follows the closing decision's verdict, not
                    // the code (`contained_task_linear_unrecorded_screen` in its break-in,
                    // `page_confirmation_failed` after it).
                    let frame_pin = if error.closing_found_unrecorded()
                        || error.code().as_str()
                            == ExecutionKernelCode::ContainedTaskStepUnconfirmed.as_str()
                    {
                        Some(PinnedFrameReason::Failure)
                    } else if error.code().as_str()
                        == ExecutionKernelCode::ContainedTaskGuardRefused.as_str()
                    {
                        Some(PinnedFrameReason::GuardRejection)
                    } else {
                        None
                    };
                    let failure_frame = frame_pin.and_then(|reason| {
                        capture_summary
                            .iter()
                            .flat_map(|summary| &summary.pinned)
                            .find(|pin| pin.reason == reason)
                            .and_then(|pin| pin.artifact.as_ref())
                            .map(|artifact| {
                                crate::failure_identity::identifier_text(artifact.artifact_id())
                            })
                    });
                    // Since 0.12.181 (the coordinator's ruling of 12-19): a step that was not
                    // confirmed names the backend's span of the last input it committed
                    // (`touch_response_us`), so a slow touch shows in the failure beside a page
                    // the package does not know; a step that committed none names none. The
                    // detail, the failure identity and every decision stay as they are.
                    let touch_response = step_touch_response_us.filter(|_| {
                        spelled(
                            error.code().as_str(),
                            &[
                                ExecutionKernelCode::ContainedTaskStepUnconfirmed.code(),
                                ExecutionKernelCode::PageConfirmationFailed.code(),
                            ],
                        )
                    });
                    task_error = task_error.with_outcome_values(|_| {
                        let values = values.operation(ContractLocation::RunContainedTask);
                        let values = match failure_frame {
                            Some(artifact_id) => values.artifact_id(artifact_id),
                            None => values,
                        };
                        match touch_response {
                            Some(span) => values.touch_response_us(span),
                            None => values,
                        }
                    });
                }
                // Ledger revision 3: the terminal carries the task failure as its outcome.
                let task_outcome = task_error.outcome();
                // Workflow #463 U1 (`contracts/policy-suspension.md`, "A failure that pauses at its
                // first occurrence"): a linear task that met a screen its package never recorded
                // pauses its task at once. The kernel raises the code only in a task's own run,
                // outside a restart segment; this is the failure point's verdict, which the policy
                // class follows (`scheduled_failure_class`), whatever the task's `on_failure`. Since
                // 0.12.194 so does one whose external step ended for want of the adb server's
                // process: its device has no fault, and another run would meet the same server. And so
                // does one that no adb guard was ready for: the installation is at fault, which the
                // daemon's log says with the guard's state.
                let guard_unready = super::external_adb::adb_guard_unready(&task_outcome);
                if guard_unready {
                    self.fatal.report_warning(&task_outcome);
                }
                let pauses_task = error.code().as_str()
                    == ExecutionKernelCode::ContainedTaskLinearUnrecordedScreen.as_str()
                    || super::external_adb::adb_server_untold(&task_outcome)
                    || guard_unready;
                let event = self.append_contained_task_terminal(
                    request,
                    &token,
                    ContainedTaskTerminalDraft {
                        task_id,
                        run_id,
                        outcome: TaskOutcome::Failure,
                        intent_already_recorded: finalizing.is_some(),
                        final_page: None,
                        executed_steps,
                        own_executed_steps: None,
                        failure: Some(task_outcome.clone()),
                        failure_severe: pauses_task,
                        scheduling_outcome: None,
                        selected_scheduling_outcome: None,
                        designated_effect_caps: Vec::new(),
                        capture_summary,
                        task_timing: Some(task_timing.clone()),
                        resource_readings: None,
                        update_clear_alias: None,
                        external_result,
                    },
                );
                let event = event.map_err(|refused| {
                    give_back(token.clone(), refused, TerminalStepEnd::FailedRun)
                })?;
                // Workflow #336 L2d: the page-graph home entry's refusal of a configured
                // return-home package carries its detail as a linear failure does. Workflow
                // #371-2: so does a page-graph step whose confirmation failed.
                let detailed = prepared.execution_mode() == "linear_steps"
                    || error.code().as_str() == prerequisite::INCOMPATIBLE
                    || spelled(
                        error.code().as_str(),
                        &[
                            ExecutionKernelCode::ContainedTaskStepUnconfirmed.code(),
                            ExecutionKernelCode::ContainedTaskErrorPageReached.code(),
                            ExecutionKernelCode::PageConfirmationFailed.code(),
                        ],
                    );
                if let Some(detail) =
                    resource_reading_failure_detail(error.code().as_str(), error.detail())
                {
                    task_error = task_error.with_native_detail(detail);
                } else if detailed && let Some(detail) = error.detail() {
                    // Workflow #336 L2c: a `linear_steps` package's failure always carries the
                    // kernel's detail.
                    task_error = task_error.with_native_detail(detail.to_owned());
                }
                // REC-CONTENT (test 6), tests only: the detail ends with a control character. A
                // detail made here is cleaned of it (NATIVE-DETAIL), so the detail is one read back
                // as a record holds it: such a value and an empty detail are what is left to have
                // the record refused.
                #[cfg(test)]
                if detailed
                    && self
                        .linear_detail_refusal_for_test
                        .swap(false, Ordering::AcqRel)
                {
                    let tainted: actingcommand_contract::LifecycleNativeDetail =
                        serde_json::from_value(serde_json::json!({
                            "text": format!(
                                "{}\u{7}",
                                error.detail().unwrap_or("linear failure")
                            ),
                            "truncated": false,
                            "declared_sensitivity": "sensitive"
                        }))
                        .expect("a native detail as a record holds it");
                    task_error = task_error.with_native_failure_detail(tainted);
                }
                let mut failure = RequestFailure::request(
                    task_error,
                    if error.code().as_str()
                        == SharedCode::ApplicationEffectRequiresAssignedApplication.as_str()
                    {
                        RuntimeReceiptState::Denied
                    } else {
                        RuntimeReceiptState::Failed
                    },
                    Some(terminal(&event)),
                );
                if let Some(refusal) = &summary_refusal {
                    *failure.error = failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("cleanup", refusal);
                }
                failure.task_failure = scheduled.then_some(TaskFailureEvidence {
                    outcome: task_outcome,
                    severe: pauses_task,
                });
                // Workflow #336 L2c: a linear failure with a detail also gets the run's runtime
                // lifecycle failure record, which carries the detail and names the terminal, as
                // an outcome with an extra native detail does, at the terminal's severity;
                // otherwise the terminal alone records the failure.
                let recorded = if detailed {
                    self.record_run_failure_detail(
                        &failure.error,
                        &event,
                        self.events
                            .request_links(
                                request,
                                Some(token.instance_id()),
                                Some(token.lease_id()),
                                None,
                            )
                            .with_task_id(task_id)
                            .with_run_id(run_id),
                        Some(event.severity()),
                    )
                } else {
                    let _ = failure
                        .error
                        .diagnostics()
                        .recorded_event()
                        .set(*event.event_id());
                    Ok(Ok(()))
                };
                // REC-CONTENT (the coordinator's ruling of 12-10, C6; revision W1, W2): the run's
                // terminal is written already, so a detail record whose own content the ledger's
                // check refused (`Ok(Err)`, apart by type from every failure after a write; the
                // kernel's detail is cleaned where it is made since NATIVE-DETAIL, so a control
                // character or a word of a secret in it has it refused no more, and what is left
                // to come here is a detail read back and an empty one) is dropped, and the
                // refusal is told once (`contained_task_breach_contained`, in the ledger and the
                // daemon's log), as a failure diagnostic of the run that could not be written is.
                // The run keeps its failure and its terminal: the failure goes on without the
                // refused detail and marked recorded by its terminal, as a failure without a detail
                // is above, so nothing that records it later (a scheduled run's failure record and
                // its lifecycle record, its settlement, a cleanup joined to it) meets that text.
                // Every other failure of the record (`Err`) is the Runtime's, as before.
                let recorded = match recorded {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(code)) => {
                        failure.error =
                            Box::new(failure.error.as_ref().clone().without_native_detail());
                        let _ = failure
                            .error
                            .diagnostics()
                            .recorded_event()
                            .set(*event.event_id());
                        warn_breach(
                            run_breach(code, HostLocation::AppendRuntimeLifecycleFailure)
                                .error
                                .as_ref(),
                        )
                        .map_err(|warning| *warning.error)
                    }
                    Err(error) => Err(error),
                };
                let failure = match post_admission_ocr_failure_diagnostic {
                    Ok(()) => failure,
                    Err(diagnostic_failure) => {
                        failure.replace_with_poison(*diagnostic_failure.error)
                    }
                };
                let failure = match recorded {
                    Ok(()) => failure,
                    Err(record_error) => failure.replace_with_poison(record_error),
                };
                return Err(self.cleanup_composite_failure_with_run_links(
                    request,
                    token,
                    connection_id,
                    run_links,
                    failure,
                ));
            }
        };
        // RUN-SCOPE (0.12.149; P5 B5): a success whose `Finalizing` did not announce it ended the
        // run failed before any of its end work (`RuntimeContainedTask::settle_breach`), so every
        // success here was announced.
        // #503 UPD-START (contracts/instance-fact-store.md, "Application update facts"): whether a
        // successful run is one of the instance's own startup package, the one its configuration
        // registers, told by location (`HostShared::runs_own_startup_package`); the fact store is
        // not read here. Its errors are the instance table's, each fatal: a table the start has
        // not admitted yet, or its lock poisoned (Workflow #513 B1-0).
        let own_startup = if outcome.outcome == TaskOutcome::Success {
            match self.runs_own_startup_package(token.instance_id(), task_request) {
                Ok(own) => own,
                Err(error) => {
                    return Err(self.cleanup_composite_failure_with_run_links(
                        request,
                        token,
                        connection_id,
                        run_links,
                        RequestFailure::poison_without_terminal(error),
                    ));
                }
            }
        } else {
            false
        };
        let capture_summary = match summary_unless_capacity_refused(
            capture_evidence.finalize(outcome.outcome, self),
            &warn_breach,
        ) {
            Ok(Ok(summary)) => summary,
            // #411 A34: a capacity refusal that left the summary unfinished fails the run,
            // which still commits its terminal.
            Ok(Err(refusal)) => {
                let event = self.append_contained_task_terminal(
                    request,
                    &token,
                    ContainedTaskTerminalDraft {
                        task_id,
                        run_id,
                        outcome: TaskOutcome::Failure,
                        intent_already_recorded: true,
                        final_page: None,
                        executed_steps: Some(outcome.executed_steps),
                        own_executed_steps,
                        failure: Some(refusal.outcome()),
                        failure_severe: false,
                        scheduling_outcome: None,
                        selected_scheduling_outcome: None,
                        designated_effect_caps: Vec::new(),
                        capture_summary: None,
                        task_timing: Some(task_timing),
                        resource_readings: None,
                        update_clear_alias: None,
                        // A run that succeeded ended in no external step's failure.
                        external_result: None,
                    },
                );
                let event = event.map_err(|refused| {
                    give_back(token.clone(), refused, TerminalStepEnd::FailedRun)
                })?;
                // RUN-SCOPE fix round 1 (U6): a breach of the run's own summary starts no ladder.
                no_ladder_for_breach(&refusal)?;
                let task_failure = scheduled.then(|| TaskFailureEvidence {
                    outcome: refusal.outcome(),
                    severe: false,
                });
                let mut failure = RequestFailure::request(
                    refusal,
                    RuntimeReceiptState::Failed,
                    Some(terminal(&event)),
                );
                failure.task_failure = task_failure;
                return Err(self.cleanup_composite_failure_with_run_links(
                    request,
                    token,
                    connection_id,
                    run_links,
                    failure,
                ));
            }
            Err(failure) => {
                return Err(self.cleanup_composite_failure_with_run_links(
                    request,
                    token,
                    connection_id,
                    run_links,
                    failure,
                ));
            }
        };
        let task_terminal = self.append_contained_task_terminal(
            request,
            &token,
            ContainedTaskTerminalDraft {
                task_id,
                run_id,
                outcome: outcome.outcome,
                intent_already_recorded: true,
                final_page: outcome.final_page.clone(),
                executed_steps: Some(outcome.executed_steps),
                own_executed_steps,
                failure: None,
                failure_severe: false,
                scheduling_outcome,
                selected_scheduling_outcome: outcome.selected_scheduling_outcome,
                designated_effect_caps: outcome.designated_effect_caps,
                capture_summary: Some(capture_summary),
                task_timing: Some(task_timing),
                resource_readings: (!taken_resource_readings.is_empty()
                    || adjustment_plan.is_some()
                    || !taken_list_readings.is_empty())
                .then(|| ContainedTaskResourceReadings {
                    instance_alias: instance_alias.to_owned(),
                    task_label: prepared.task_label().to_owned(),
                    resource_bundle_hash: resource_reading_bundle_hash(prepared.package_label()),
                    frames: taken_resource_readings,
                    confirmation_frames,
                    adjustments: adjustment_plan,
                    lists: taken_list_readings,
                }),
                // UPD-1 (design §3.3): a store update package's success clears the fact; #503
                // UPD-START: so does a success of the instance's own startup package, only while
                // the fact is true (read where it is written).
                update_clear_alias: (prepared.declares_store_update() || own_startup).then(|| {
                    UpdateClearAlias {
                        alias: instance_alias.to_owned(),
                        startup: !prepared.declares_store_update(),
                    }
                }),
                // Ledger revision 14 (Workflow #501 L-1): a successful terminal carries no
                // external step's result.
                external_result: None,
            },
        );
        // Workflow #457: a terminal step that failed (its terminal rewritten as failed) ends the
        // lease as a failed run's before the answer. RUN-SCOPE fix round 1 (U6): a breach of the
        // run's own account in that step (the publication of its readings) starts no ladder.
        let task_terminal = task_terminal.map_err(|refused| {
            if let Err(poison) = no_ladder_for_breach(&refused.error) {
                return poison;
            }
            give_back(token.clone(), refused, TerminalStepEnd::FailedRun)
        })?;
        // MARK-LOUD (the coordinator's ruling of 12-13; `contracts/resource-readings.md`, "A
        // reading the run left unresolved"): the success terminal is committed, its facts
        // published; a reading the run left unresolved whose state changed is the run's one Warning
        // `runtime.failed`, a reading read again the run's one info record, each under the run's
        // links and in the daemon's log, after the terminal and before the lease ends. The run's
        // receipt, terminal and facts stay as they are. A record the ledger refused stops the
        // Runtime, as every refused record does, and the run answers that refusal with its
        // terminal, as a lease end that fails after a terminal does.
        if outcome.outcome == TaskOutcome::Success
            && let Err(mut refused) = self.record_run_readings(
                instance_alias,
                prepared.package_label(),
                control.request_id,
                &run_readings,
                &end_links,
            )
        {
            refused.terminal = Some(terminal(&task_terminal));
            return Err(self.cleanup_composite_failure_with_run_links(
                request,
                token,
                connection_id,
                run_links,
                refused,
            ));
        }
        let completed = OperationSuccess {
            state: RuntimeReceiptState::Completed,
            terminal: Some(terminal(&task_terminal)),
            result: RuntimeResult::ContainedTaskCompleted {
                run_id: *run_id.transport(),
                task_id: *task_id.transport(),
                task_request_id: original.request_id(),
                response_deadline_monotonic_ms: Some(control.deadline()),
                task_result: outcome.outcome,
                final_page: outcome.final_page,
                executed_steps: outcome.executed_steps,
            },
            failure_outcome: None,
        };
        // Workflow #437 MAPP-2a: a run on a borrowed key leaves the key, still valid, with the
        // run that holds it.
        if control.borrows_key() {
            return Ok(completed);
        }
        match self.release_lease(
            request,
            original.request_id(),
            &token,
            connection_id,
            release_links,
        ) {
            Ok(_) => Ok(completed),
            Err(failure) => Err(self.cleanup_composite_failure_with_run_links(
                request,
                token,
                connection_id,
                run_links,
                failure,
            )),
        }
    }

    fn run_preflighted_contained_task(
        &self,
        instance_alias: &str,
        task_request: &ContainedTaskRequest,
        prepared: &PreparedContainedTask,
        runtime: &mut RuntimeContainedTask<'_>,
    ) -> Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>> {
        // Workflow #373 NAV-3b: the required entry is one page or an entry page set.
        let Some(required_pages) = prepared.required_entry_pages().map(<[String]>::to_vec) else {
            return runtime
                .run_main(prepared)
                .and_then(|outcome| runtime.with_layer_end(outcome));
        };

        runtime.first_entry_pages = Some(required_pages.clone());
        let initial_page = prepared.recognize_required_entry(runtime)?;
        let initial_home = initial_page.is_some();
        runtime
            .record_entry_fact(TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::Initial,
                required_pages: required_pages.clone(),
                matched_page: initial_page,
                matched: initial_home,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        runtime
            .record_entry_fact(TaskSemanticFact::EntryRecoveryDecision {
                required: !initial_home,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        runtime.entry_preflight_recorded = true;
        if initial_home {
            runtime
                .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                    disposition: TaskEntryTargetDisposition::Started,
                    outcome: None,
                })
                .map_err(ContainedTaskRunError::Boundary)?;
            return prepared
                .run(runtime)
                .and_then(|outcome| runtime.with_layer_end(outcome));
        }

        // Workflow #336 L2d (R23): a request that binds no recovery package takes the
        // return-home package of the package's game and server; Workflow #373 NAV-3a (M-373
        // §4.2, §4.3): the one the standard-pack registry of its game names, read now.
        // `configured` is that package's `package_id`.
        let (binding, configured) = match task_request.recovery() {
            Some(binding) => (binding.clone(), None),
            None => match self.registry_return_home(prepared.game(), prepared.server()) {
                Ok(Some(found)) => (found.binding, Some(found.package_id)),
                Ok(None) => {
                    return fail_contained_task_entry(
                        runtime,
                        HostCode::ContainedTaskHomeRecoveryBindingMissing.as_str(),
                    );
                }
                Err(failure) if failure.poison_runtime || failure.error.is_fatal() => {
                    return Err(ContainedTaskRunError::Boundary(failure));
                }
                // A broken game root closes the entry with its own outcome.
                Err(mut failure) => {
                    let outcome = failure.error.outcome();
                    runtime
                        .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                            disposition: TaskEntryTargetDisposition::FailClosed,
                            outcome: Some(outcome.clone()),
                        })
                        .map_err(ContainedTaskRunError::Boundary)?;
                    failure.state = RuntimeReceiptState::Failed;
                    failure.task_failure = Some(TaskFailureEvidence {
                        outcome,
                        severe: false,
                    });
                    return Err(ContainedTaskRunError::Boundary(failure));
                }
            },
        };
        // Workflow #373 NAV-3a (M-373 §8.3): the registry's return-home package is recorded as
        // the `return_home` layer; a request's own binding carries no role.
        let role = configured
            .is_some()
            .then_some(actingcommand_contract::TaskEntryRecoveryRole::ReturnHome);
        let recovery_request = ContainedTaskRequest::new(binding.package_path()).map_err(|_| {
            ContainedTaskRunError::task(HostCode::ContainedTaskHomeRecoveryBindingInvalid.as_str())
        })?;
        // Workflow #357 DB-2: an entry recovery layer binds its tables at its admission.
        let recovery = match prepare_contained_task(
            instance_alias,
            &recovery_request,
            self.execution()
                .map_err(|error| ContainedTaskRunError::Boundary(RequestFailure::from(error)))?
                .vision_provider(),
            self.package_material_deadline(runtime.control.deadline())
                .map_err(ContainedTaskRunError::Boundary)?,
            &self
                .instance_templates(instance_alias)
                .map_err(|error| ContainedTaskRunError::Boundary(RequestFailure::from(error)))?,
        )
        .and_then(|recovery| {
            self.bind_run_tables(&recovery, &mut runtime.tables)?;
            Ok(recovery)
        }) {
            Ok(recovery) => recovery,
            Err(mut failure) => {
                let code = failure.error.code();
                let outcome = failure.error.outcome();
                // Workflow #336 PKG-S2 (option 丙): the refused package's `package_id`, when it
                // is known: the registry's return-home package's, or the one its refused
                // declaration read. A request's own binding names only a path.
                let package_label = configured.clone().or_else(|| {
                    failure
                        .error
                        .resource_declaration()
                        .and_then(|rejection| rejection.package_label.clone())
                });
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryRecoveryFailed {
                        package_label,
                        outcome: outcome.clone(),
                        role,
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                if let Some(rejection) = failure.error.resource_declaration().cloned() {
                    let links = runtime.links();
                    let event = self
                        .append_event(
                            EventSeverity::Warning,
                            EventSource::Runtime,
                            OriginModule::Runtime,
                            EventActor::Runtime,
                            links.clone(),
                            RuntimePayloadDraft::resource_declaration_rejected(rejection),
                        )
                        .map_err(ContainedTaskRunError::Boundary)?;
                    self.record_required_failure(&failure.error, &event, links)
                        .map_err(RequestFailure::poison_without_terminal)
                        .map_err(ContainedTaskRunError::Boundary)?;
                    failure.error.lifecycle.resource_declaration_event = Some(terminal(&event));
                    runtime
                        .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                            disposition: TaskEntryTargetDisposition::FailClosed,
                            outcome: Some(outcome.clone()),
                        })
                        .map_err(ContainedTaskRunError::Boundary)?;
                    failure.state = RuntimeReceiptState::Failed;
                    failure.task_failure = Some(TaskFailureEvidence {
                        outcome,
                        severe: false,
                    });
                    return Err(ContainedTaskRunError::Boundary(failure));
                }
                return fail_contained_task_entry(runtime, code);
            }
        };
        if let Some(package_id) = &configured {
            // Workflow #336 PKG-S4 (M-PKG D7): the registry's package is the package its registry
            // entry names by `package_id`; another one is refused as a chain layer is, and starts
            // no ladder.
            if let Err(error) = recovery
                .package_descriptor()
                .require_configured_package_id(package_id)
            {
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                        disposition: TaskEntryTargetDisposition::FailClosed,
                        outcome: Some(error.outcome()),
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                return Err(ContainedTaskRunError::Task(error));
            }
            // A configured package passes the checks of a return-home chain layer (its
            // `scheduling_outcome` without a designated operation allowed and ignored) and
            // declares no prerequisite package; a refusal, like the chain's, starts no ladder.
            if let Some(detail) = prerequisite::configured_return_home_incompatibility(
                &recovery,
                &PackageIdentity::of(prepared),
            ) {
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                        disposition: TaskEntryTargetDisposition::FailClosed,
                        outcome: Some(Outcome::new(
                            SharedCode::ContainedTaskPrerequisiteIncompatible,
                        )),
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                return Err(ContainedTaskRunError::Task(
                    actingcommand_execution_kernel::ContainedTaskError::with_detail(
                        actingcommand_contract::codes::SharedCode::ContainedTaskPrerequisiteIncompatible,
                        detail,
                    ),
                ));
            }
        } else if !recovery.is_entry_recovery_compatible() {
            // #433 RH-1: a request's own recovery package's `scheduling_outcome` is judged by the
            // configured package's rule (allowed and ignored without a designated operation); the
            // run's scheduling disposition maps its own package's only, on both paths.
            return fail_contained_task_entry(
                runtime,
                SharedCode::ContainedTaskHomeRecoveryPackageIncompatible.as_str(),
            );
        }
        // Workflow #336 L2d (R24): a configured `linear_steps` package ends on a Lab page id
        // (`<game>/step_<n>_home`), never the literal home; only the recheck below decides.
        let configured_linear = configured.is_some() && recovery.execution_mode() == "linear_steps";
        // Workflow #411 A16: a page-graph run completes only on a page it declares as its target,
        // so a recovery package none of whose declared final pages is a page of the required
        // entry cannot end on it (NAV-3b, checked again below once it ran). It is refused before
        // it runs, with no input and no `EntryRecoveryPackageAdmitted`; the failure names the
        // required entry pages, the package and, when it declares one, its final page.
        if !configured_linear {
            let terminals = recovery
                .page_ids()
                .into_iter()
                .filter(|page| {
                    recovery.terminal_holds_page(
                        &actingcommand_execution_kernel::canonical_page_anchor(
                            recovery.game(),
                            page,
                        ),
                    )
                })
                .collect::<Vec<_>>();
            if !terminals
                .iter()
                .any(|page| prepared.terminal_in_required_entry(page))
            {
                let code = HostCode::ContainedTaskHomeRecoveryTerminalOutsideEntry;
                let mut outcome = Outcome::new(code)
                    .page_ids(required_pages)
                    .package_id(recovery.package_label());
                if let [page] = terminals.as_slice() {
                    outcome = outcome.page_id(*page);
                }
                return fail_contained_task_entry_with(runtime, code, outcome);
            }
        }
        let recovery_label = recovery.package_label().to_owned();
        runtime
            .record_entry_fact(TaskSemanticFact::EntryRecoveryPackageAdmitted {
                package_label: recovery_label.clone(),
                role,
                package_version: None,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        // Workflow #373 NAV-6: the recovery package's steps follow those of the interrupt
        // layers that ran so far, and the run's own steps are now its and the package's.
        runtime.planned_steps = recovery
            .maximum_executed_steps()
            .saturating_add(prepared.maximum_executed_steps());
        runtime.begin_layer(0).ok_or_else(|| {
            ContainedTaskRunError::task(HostCode::ContainedTaskHomeRecoveryStepLimit.as_str())
        })?;
        let previous_timing = runtime.task_timing.context();
        let recovery_execution = {
            if runtime.configuration_records > 0 {
                runtime
                    .record_configuration(
                        EffectiveConfigurationFacts::EntryRecovery {
                            package_label: recovery_label.clone(),
                            timing: recovery.effective_timing(),
                        },
                        None,
                        None,
                        None,
                    )
                    .map_err(ContainedTaskRunError::Boundary)?;
            }
            // The coordinator's rulings of 12-25 on the unknown screen, item 4: a request's own
            // recovery package leads to the home page whether or not the bundle registers it; the
            // registry's return-home package is registered.
            let way_home = std::mem::replace(&mut runtime.way_home, configured.is_none());
            let mut recovery_runtime = EntryRecoveryRuntime {
                inner: &mut *runtime,
            };
            let execution = if configured.is_some() {
                recovery.run_as_prerequisite(&mut recovery_runtime)
            } else {
                recovery.run_entry_recovery(&mut recovery_runtime)
            };
            runtime.way_home = way_home;
            execution
        };
        if let Err(ContainedTaskRunError::Task(error)) = &recovery_execution {
            runtime
                .task_timing
                .task_failure(error.timing(), error.timing_check_position());
        }
        runtime.task_timing.replace_context(previous_timing);
        let nonfatal_operation = matches!(
            &recovery_execution,
            Err(ContainedTaskRunError::NonfatalOperation(_))
        );
        let recovery_outcome = match recovery_execution {
            Ok(outcome) => outcome,
            Err(ContainedTaskRunError::Task(error)) => {
                if spelled(
                    error.code().as_str(),
                    &[
                        SharedCode::ContainedTaskRecognitionFailed.code(),
                        SharedCode::ContainedTaskPageUnknown.code(),
                    ],
                ) {
                    let mut primary = RuntimeHostError::relayed_request(
                        error.code().as_str(),
                        ContractLocation::RunContainedTask.as_str(),
                        RuntimeErrorCode::BackendOperationFailed,
                    );
                    if let Some(detail) = error.detail() {
                        primary = primary.with_native_detail(detail.to_owned());
                    }
                    runtime
                        .record_geometry_triggered_recovery_failure(recovery_label, role, &primary)
                        .map_err(ContainedTaskRunError::Boundary)?;
                    return Err(ContainedTaskRunError::Task(error));
                }
                // Workflow #428 DIAG-SI: a layer's `contained_task_state_invalid` keeps its values.
                let kept = prerequisite::layer_state_values(&error);
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryRecoveryFailed {
                        package_label: Some(recovery_label),
                        outcome: prerequisite::layer_failure_outcome(&error),
                        role,
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                if let Some(outcome) = kept {
                    return fail_contained_task_entry_with(
                        runtime,
                        SharedCode::ContainedTaskStateInvalid,
                        outcome,
                    );
                }
                return fail_contained_task_entry(runtime, error.code().as_str());
            }
            Err(
                ContainedTaskRunError::Boundary(failure)
                | ContainedTaskRunError::NonfatalOperation(failure),
            ) => {
                if nonfatal_operation
                    && !failure.poison_runtime
                    && !failure.error.is_fatal()
                    && spelled(
                        failure.error.code(),
                        &[
                            SharedCode::InputBackendOperationFailed.code(),
                            DeviceSelfCheckFailure::InputBackendOpenFailed.code(),
                        ],
                    )
                {
                    runtime
                        .record_geometry_triggered_recovery_failure(
                            recovery_label,
                            role,
                            &failure.error,
                        )
                        .map_err(ContainedTaskRunError::Boundary)?;
                    return Err(ContainedTaskRunError::NonfatalOperation(failure));
                }
                let outcome = failure.error.outcome();
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryRecoveryFailed {
                        package_label: Some(recovery_label),
                        outcome: outcome.clone(),
                        role,
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                runtime
                    .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                        disposition: TaskEntryTargetDisposition::FailClosed,
                        outcome: Some(outcome),
                    })
                    .map_err(ContainedTaskRunError::Boundary)?;
                return Err(if nonfatal_operation {
                    ContainedTaskRunError::NonfatalOperation(failure)
                } else {
                    ContainedTaskRunError::Boundary(failure)
                });
            }
        };
        let Some(final_page) = recovery_outcome.final_page.clone() else {
            return fail_contained_task_entry(
                runtime,
                HostCode::ContainedTaskHomeRecoveryFinalPageMissing.as_str(),
            );
        };
        runtime
            .record_entry_fact(TaskSemanticFact::EntryRecoveryCompleted {
                package_label: recovery_label.clone(),
                final_page: final_page.clone(),
                executed_steps: recovery_outcome.executed_steps,
                role,
                package_version: None,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        // #411 B37 (A35-S4, design §2.2 "Entry extension"): a return-home layer that completed on
        // a `busy` mapping ends the run in place of the check below: the instance shows an
        // activity still in progress, so neither the recheck, a navigation nor a ladder follows.
        if let Some(outcome) = entry_busy_outcome(&recovery, &final_page) {
            return fail_contained_task_entry_with(
                runtime,
                HostCode::ContainedTaskEntryBusy,
                outcome,
            );
        }
        // Workflow #373 NAV-3b: the recovery package must end on a page of the required entry
        // (a configured `linear_steps` package is not compared, above).
        // Workflow #411 A1: the failure names the required entry pages, the page the recovery
        // package ended on and that package.
        if !configured_linear && !prepared.terminal_in_required_entry(&final_page) {
            let code = HostCode::ContainedTaskHomeRecoveryTerminalNonHome;
            return fail_contained_task_entry_with(
                runtime,
                code,
                Outcome::new(code)
                    .page_ids(required_pages)
                    .page_id(final_page)
                    .package_id(recovery_label),
            );
        }

        // Workflow #373 NAV-5 (§5.2 item 1): the recheck's last frame is the first locate's.
        runtime.retain_entry_scene = runtime.navigates();
        let post_recovery_page = prepared.recognize_required_entry(runtime);
        runtime.retain_entry_scene = false;
        let post_recovery_page = post_recovery_page?;
        let post_recovery_home = post_recovery_page.is_some();
        runtime
            .record_entry_fact(TaskSemanticFact::EntryRecognition {
                phase: TaskEntryRecognitionPhase::PostRecovery,
                required_pages,
                matched_page: post_recovery_page,
                matched: post_recovery_home,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let executed = if post_recovery_home {
            runtime.entry_scene = None;
            recovery_outcome.executed_steps
        } else if runtime.navigates() {
            // Workflow #373 NAV-5 (M-373 §4.4 ① then ②): the request's own recovery package ran
            // and the entry still does not pass; the run navigates, after a return home.
            runtime.navigate_to_entry(prepared, recovery_outcome.executed_steps, true)?
        } else {
            return fail_contained_task_entry(
                runtime,
                HostCode::ContainedTaskHomeRecoveryPersistentlyNonHome.as_str(),
            );
        };
        if executed
            .checked_add(prepared.maximum_executed_steps())
            .and_then(|maximum| maximum.checked_add(runtime.interrupt_steps))
            .is_none_or(|maximum| maximum > 1_000)
        {
            return fail_contained_task_entry(
                runtime,
                HostCode::ContainedTaskHomeRecoveryStepLimit.as_str(),
            );
        }
        runtime.begin_layer(executed).ok_or_else(|| {
            ContainedTaskRunError::task(HostCode::ContainedTaskHomeRecoveryStepLimit.as_str())
        })?;
        runtime
            .record_entry_fact(TaskSemanticFact::EntryTargetDisposition {
                disposition: TaskEntryTargetDisposition::Started,
                outcome: None,
            })
            .map_err(ContainedTaskRunError::Boundary)?;
        let mut outcome = runtime.run_main(prepared)?;
        outcome.executed_steps = runtime.layer_end(outcome.executed_steps).ok_or_else(|| {
            ContainedTaskRunError::task(HostCode::ContainedTaskHomeRecoveryStepLimit.as_str())
        })?;
        Ok(outcome)
    }

    /// Workflow #336 PKG-S2 (option 丙): the `package_id` of the package `request` names,
    /// admitted again as a run admits it, for a replay that compares it with the label its run
    /// recorded. Nothing is hashed; the package may have changed in place since.
    fn replayed_package_label(
        &self,
        instance_alias: &str,
        request: &ContainedTaskRequest,
        deadline: Instant,
    ) -> Result<String, RequestFailure> {
        self.replayed_package(instance_alias, request, deadline)
            .map(|(package_label, _)| package_label)
    }

    /// [`Self::replayed_package_label`] with the package's game (Workflow #373 NAV-3a: the game
    /// whose registry its prerequisite and return-home layers came from).
    fn replayed_package(
        &self,
        instance_alias: &str,
        request: &ContainedTaskRequest,
        deadline: Instant,
    ) -> Result<(String, String), RequestFailure> {
        prepare_contained_task(
            instance_alias,
            request,
            self.execution()?.vision_provider(),
            deadline,
            &self.instance_templates(instance_alias)?,
        )
        .map(|prepared| {
            (
                prepared.package_label().to_owned(),
                prepared.game().to_owned(),
            )
        })
    }

    fn recover_contained_task(
        &self,
        request: &RuntimeRequest,
        validated: &ValidatedRuntimeRequest<'_>,
        instance_alias: &str,
        instance_id: InstanceId,
        task_request: &ContainedTaskRequest,
    ) -> Result<Option<OperationSuccess>, RequestFailure> {
        let active = lock(&self.contained_runs, HostLocation::ReadActiveContainedRuns)?
            .contains_key(&request.request_id());
        let events = self
            .ledger
            .query(EventQuery {
                request_id: Some(request.request_id()),
                ..EventQuery::default()
            })
            .map_err(|error| ledger_read_failure(&error, HostLocation::RecoverContainedTask))?;
        if events.is_empty() {
            return if active {
                Err(contained_task_replay_denied(
                    HostCode::ContainedTaskAlreadyRunning,
                ))
            } else {
                Ok(None)
            };
        }
        if events.iter().any(|event| {
            event.links().correlation_id() != Some(&request.correlation_id())
                || event
                    .links()
                    .instance_id()
                    .is_some_and(|actual| actual != &instance_id)
        }) {
            return Err(contained_task_replay_denied(
                HostCode::ContainedTaskRequestIdentityReused,
            ));
        }
        let semantic = events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => Some((event, payload.fact())),
                _ => None,
            })
            .collect::<Vec<_>>();
        let Some((identity, lease_id)) =
            contained_task_recovery_identity(&events, HostLocation::RecoverContainedTask)?
        else {
            return Err(contained_task_replay_denied(
                HostCode::ContainedTaskPreviousAttemptIncomplete,
            ));
        };
        let packages = semantic
            .iter()
            .filter_map(|(event, fact)| match fact {
                TaskSemanticFact::PackageAdmitted {
                    package_label,
                    response_deadline_monotonic_ms,
                    ..
                } => Some((*event, package_label, *response_deadline_monotonic_ms)),
                _ => None,
            })
            .collect::<Vec<_>>();
        if packages.len() > 1 {
            return Err(contained_task_replay_denied(
                HostCode::ContainedTaskRequestPackageReused,
            ));
        }
        // Workflow #336 PKG-S2 (option 丙): a replay names the same package when the request's
        // package, admitted again, has the `package_id` the run recorded; its content may have
        // changed in place since. A replay is admitted under the request's own deadline.
        let replay_deadline = Instant::now()
            .checked_add(Duration::from_millis(task_request.response_deadline_ms()))
            .ok_or_else(|| {
                contained_task_package_failure(HostCode::ContainedTaskDeadlineOverflow)
            })?;
        let mut replayed_game = None;
        if let Some((_, recorded, _)) = packages.first() {
            let (package_label, game) =
                self.replayed_package(instance_alias, task_request, replay_deadline)?;
            if package_label != **recorded {
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskRequestPackageReused,
                ));
            }
            replayed_game = Some(game);
        }
        let recovery_packages = semantic
            .iter()
            .filter_map(|(_, fact)| match fact {
                // Workflow #373 NAV-6: an interrupt layer is no gate package; Workflow #373
                // NAV-5: nor is an edge's or a recovery chain step's package.
                TaskSemanticFact::EntryRecoveryPackageAdmitted {
                    package_label,
                    role,
                    ..
                } if !matches!(
                    role,
                    Some(
                        actingcommand_contract::TaskEntryRecoveryRole::InterruptHandler
                            | actingcommand_contract::TaskEntryRecoveryRole::NavigationHop
                            | actingcommand_contract::TaskEntryRecoveryRole::RecoveryChain
                    )
                ) =>
                {
                    Some((package_label, role.is_some()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        // Workflow #336 L2b: a prerequisite gate opens at most four distinct packages (three
        // declared and one return-home, L2c), each the request's binding or a registry package.
        // Workflow #336 PKG-S2: by `package_id`, the request's binding by its package admitted
        // again. Workflow #373 NAV-3a: a layer recorded with a role (`prerequisite`,
        // `return_home`) is a package of the standard-pack registry of the request's package's
        // game, read now; one without a role is the request's binding.
        if recovery_packages.len() > prerequisite::MAX_PREREQUISITE_DEPTH + 1
            || recovery_packages
                .iter()
                .enumerate()
                .any(|(index, (recorded, _))| {
                    recovery_packages[..index]
                        .iter()
                        .any(|(earlier, _)| earlier == recorded)
                })
        {
            return Err(contained_task_replay_denied(
                HostCode::ContainedTaskRequestRecoveryReused,
            ));
        }
        let mut binding_label = None;
        let mut registry_ids = None;
        for (recorded, registry_layer) in &recovery_packages {
            if *registry_layer {
                if registry_ids.is_none() {
                    let game = match replayed_game.take() {
                        Some(game) => game,
                        None => {
                            self.replayed_package(instance_alias, task_request, replay_deadline)?
                                .1
                        }
                    };
                    registry_ids = Some(self.peek_game_registry(&game)?.package_ids());
                }
                if registry_ids
                    .as_ref()
                    .is_some_and(|ids: &BTreeSet<String>| ids.contains(recorded.as_str()))
                {
                    continue;
                }
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskRequestRecoveryReused,
                ));
            }
            let Some(binding) = task_request.recovery() else {
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskRequestRecoveryReused,
                ));
            };
            if binding_label.is_none() {
                let binding_request =
                    ContainedTaskRequest::new(binding.package_path()).map_err(|_| {
                        contained_task_replay_denied(HostCode::ContainedTaskRequestRecoveryReused)
                    })?;
                binding_label = Some(self.replayed_package_label(
                    instance_alias,
                    &binding_request,
                    replay_deadline,
                )?);
            }
            if binding_label.as_deref() != Some(recorded.as_str()) {
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskRequestRecoveryReused,
                ));
            }
        }
        let deadline_monotonic_ms = packages.first().and_then(|(_, _, deadline)| *deadline);
        let task_id = identity.task_id;
        let run_id = identity.run_id;
        let mut terminals = semantic
            .iter()
            .filter_map(|(event, fact)| match fact {
                TaskSemanticFact::TerminalCommitted {
                    task_result,
                    final_page,
                    executed_steps,
                    outcome,
                    ..
                } => Some((
                    (*event).clone(),
                    *task_result,
                    final_page.clone(),
                    *executed_steps,
                    outcome.as_ref().map(|outcome| outcome.code().clone()),
                )),
                _ => None,
            })
            .collect::<Vec<_>>();
        if terminals.len() > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskTerminalStateInconsistent,
                    HostLocation::RecoverContainedTask,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if terminals.is_empty() {
            if active {
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskAlreadyRunning,
                ));
            }
            if packages.is_empty() {
                return Err(contained_task_replay_denied(
                    HostCode::ContainedTaskPreviousAttemptIncomplete,
                ));
            }
            let terminal_event = self.append_recovered_contained_task_terminal(
                validated,
                instance_id,
                lease_id,
                task_id,
                run_id,
            )?;
            terminals.push((
                terminal_event,
                TaskOutcome::Cancelled,
                None,
                None,
                Some(CodeStr::from(
                    HostCode::ContainedTaskRecoveredAfterRestart.code(),
                )),
            ));
        }
        let lease_disposition = if let Some(lease_id) = lease_id {
            let lease_events = self
                .ledger
                .query(EventQuery {
                    lease_id: Some(lease_id),
                    ..EventQuery::default()
                })
                .map_err(|error| {
                    ledger_read_failure(
                        &error,
                        HostLocation::QueryRecoveredContainedTaskLeaseTerminal,
                    )
                })?;
            let granted = lease_events.iter().any(|event| {
                event.event_type() == EventType::LeaseGranted
                    && event.links().instance_id() == Some(&identity.instance_id)
                    && identity.matches_links(event.links())
            });
            let lease_terminals = lease_events
                .iter()
                .filter(|event| {
                    matches!(
                        event.event_type(),
                        EventType::LeaseReleased | EventType::LeaseExpired
                    ) && event.links().lease_id() == Some(&lease_id)
                })
                .collect::<Vec<_>>();
            if lease_terminals.len() > 1 {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::fatal(
                        HostCode::ContainedTaskLeaseTerminalStateInconsistent,
                        HostLocation::RecoverContainedTask,
                        RuntimeErrorCode::RuntimeHalted,
                    ),
                ));
            }
            match lease_terminals.as_slice() {
                [event] if event.event_type() == EventType::LeaseExpired => {
                    Some(ContainedTaskLeaseTerminal::Expired)
                }
                [_] => Some(ContainedTaskLeaseTerminal::Released),
                [] if active => {
                    return Err(contained_task_replay_denied(
                        HostCode::ContainedTaskAlreadyRunning,
                    ));
                }
                [] if granted => {
                    self.append_recovered_contained_task_release(
                        validated,
                        instance_id,
                        lease_id,
                        task_id,
                        run_id,
                    )?;
                    Some(ContainedTaskLeaseTerminal::Released)
                }
                [] => None,
                _ => unreachable!("lease terminal cardinality checked above"),
            }
        } else {
            None
        };
        let [(terminal_event, outcome, final_page, executed_steps, failure_code)] =
            terminals.as_slice()
        else {
            unreachable!("terminal cardinality checked above")
        };
        match outcome {
            TaskOutcome::Success => Ok(Some(OperationSuccess {
                state: RuntimeReceiptState::Completed,
                terminal: Some(terminal(terminal_event)),
                result: RuntimeResult::ContainedTaskCompleted {
                    run_id,
                    task_id,
                    task_request_id: request.request_id(),
                    response_deadline_monotonic_ms: deadline_monotonic_ms,
                    task_result: *outcome,
                    final_page: final_page.clone(),
                    executed_steps: executed_steps.ok_or_else(|| {
                        RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                            HostCode::ContainedTaskTerminalStateInconsistent,
                            HostLocation::RecoverContainedTask,
                            RuntimeErrorCode::RuntimeHalted,
                        ))
                    })?,
                },
                failure_outcome: None,
            })),
            TaskOutcome::Cancelled => Ok(Some(OperationSuccess {
                state: RuntimeReceiptState::Cancelled,
                terminal: Some(terminal(terminal_event)),
                result: RuntimeResult::ContainedTaskCancelled {
                    run_id,
                    task_id,
                    task_request_id: request.request_id(),
                    response_deadline_monotonic_ms: deadline_monotonic_ms,
                    reason: ContainedTaskCancellationReason::from_failure_code(
                        failure_code.as_ref(),
                    ),
                    lease_terminal: lease_disposition,
                },
                failure_outcome: None,
            })),
            TaskOutcome::Failure => Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ContainedTaskRecoveredTerminalFailure,
                    HostLocation::RecoverContainedTask,
                    RuntimeErrorCode::BackendOperationFailed,
                ),
                RuntimeReceiptState::Failed,
                Some(terminal(terminal_event)),
            )),
        }
    }

    fn append_recovered_contained_task_terminal(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        lease_id: Option<LeaseId>,
        task_id: TaskId,
        run_id: RunId,
    ) -> Result<PersistedEvent, RequestFailure> {
        let links = request.contained_task_recovery_event_links(
            instance_id,
            lease_id,
            task_id,
            run_id,
            None,
        );
        let gate = lock(
            &self.fact_write_gate,
            HostLocation::RecoverContainedTaskTerminal,
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        let mut appended = Vec::with_capacity(2);
        appended.push(
            self.append_event_under_fact_gate(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links.clone(),
                TaskPayloadDraft::semantic(
                    TaskSemanticFact::Finalizing {
                        task_result: TaskOutcome::Cancelled,
                    },
                    AuditInput::new(),
                ),
            )
            .map_err(RequestFailure::poison_without_terminal)?,
        );
        let terminal_event = self
            .append_event_under_fact_gate(
                EventSeverity::Warning,
                EventSource::Runtime,
                OriginModule::Runtime,
                EventActor::Runtime,
                links,
                TaskPayloadDraft::semantic(
                    TaskSemanticFact::TerminalCommitted {
                        task_result: TaskOutcome::Cancelled,
                        final_page: None,
                        executed_steps: None,
                        outcome: Some(
                            Outcome::new(HostCode::ContainedTaskRecoveredAfterRestart)
                                .operation(HostLocation::RecoverContainedTaskTerminal),
                        ),
                        failure_severe: false,
                        scheduling_disposition: None,
                        task_timing: None,
                        external_result: None,
                    },
                    AuditInput::new(),
                ),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
        appended.push(terminal_event.clone());
        self.synchronize_fact_store_under_gate()
            .map_err(RequestFailure::poison_without_terminal)?;
        drop(gate);
        for event in &appended {
            self.observe_pipeline_event(event)
                .map_err(RequestFailure::poison_without_terminal)?;
        }
        Ok(terminal_event)
    }

    fn append_recovered_contained_task_release(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        instance_id: InstanceId,
        lease_id: LeaseId,
        task_id: TaskId,
        run_id: RunId,
    ) -> Result<PersistedEvent, RequestFailure> {
        if lock(
            &self.scheduler,
            HostLocation::VerifyRecoveredContainedTaskLease,
        )?
        .active_tokens()
        .iter()
        .any(|token| token.instance_id() == instance_id && token.lease_id() == lease_id)
        {
            return Err(RequestFailure::request(
                RuntimeHostError::request(
                    HostCode::ContainedTaskRecoveryLeaseBusy,
                    HostLocation::RecoverContainedTask,
                    RuntimeErrorCode::ContainedTaskBusy,
                ),
                RuntimeReceiptState::Denied,
                None,
            ));
        }
        let resolved = lock(
            &self.registered_instances,
            HostLocation::ReadInstanceRegistry,
        )?
        .get(&instance_id)
        .cloned()
        .ok_or_else(|| {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ContainedTaskRecoveryInstanceMissing,
                HostLocation::RecoverContainedTask,
                RuntimeErrorCode::RuntimeHalted,
            ))
        })?;
        let links = request.contained_task_recovery_event_links(
            instance_id,
            Some(lease_id),
            task_id,
            run_id,
            Some(
                self.events
                    .action_id()
                    .map_err(RequestFailure::poison_without_terminal)?,
            ),
        );
        self.append_event(
            EventSeverity::Info,
            EventSource::Scheduler,
            OriginModule::Scheduler,
            EventActor::Scheduler,
            links,
            LeasePayloadDraft::released(
                EventAction::LeaseRelease,
                EffectDisposition::NotPerformed,
                audit_endpoint(resolved.audit_endpoint()),
            ),
        )
    }

    /// Workflow #338 R3 (#343-1): at start, settles the direct contained runs first recorded
    /// since the last start that completed this settlement and never terminated:
    /// `task.terminal_intent` and `task.cancelled` (`contained_task_recovered_after_restart`) on
    /// the run's original links, then a lease release when an actual grant has no terminal. A
    /// run of the scheduler chain (one with a `policy.dispatch_intent` on its run or request)
    /// keeps the policy dispatch reconciliation, and a run of an instance this start did not
    /// register stays open. Any failure fails the start.
    ///
    /// #411 A65:
    /// - R3: the scan begins after the start event of the last start that completed this
    ///   settlement, which `host.contained_settlement` names; a start that failed after
    ///   appending its own start event recorded no such fact, so the epochs before it are
    ///   scanned again. Without the fact (an old ledger no start of this build settled, also
    ///   when its first start of this build failed before it settled) the range is the whole
    ///   ledger, never only the last two starts' epoch (Codex's counterexample on #420), and the
    ///   fact is then written. The range ends before this start's start event (the last one). A
    ///   run settled once has its terminal, so a later start whose range reaches it again leaves
    ///   it. Until 0.12.74 the range was read whole, every record of every kind, page by page;
    ///   since #485 START-1 only the runs it needs ([`Self::settle_contained_runs_between`]).
    /// - R1: every read is a ledger page; a page the writer's read budget stopped is read again
    ///   smaller ([`LedgerPages`]).
    /// - R2: a ledger failure keeps the ledger's own failure as its cause.
    ///
    /// #405 N-2: returns the anchor read before this start and this start's own, which the idle
    /// record is bound to.
    pub(super) fn settle_previous_epoch_contained_runs(&self) -> RuntimeHostResult<StartAnchors> {
        let through = self
            .ledger
            .latest_sequence()
            .map_err(|error| ledger_error_caused_by(PREVIOUS_EPOCH_SETTLEMENT_OPERATION, &error))?;
        let mut starts = Vec::new();
        for event_type in [EventType::RuntimeStarted, EventType::RuntimeTakeover] {
            starts.extend(
                LedgerPages::new(
                    &self.ledger,
                    EventQuery {
                        event_type: Some(event_type),
                        ..EventQuery::default()
                    },
                    0,
                    through,
                    RECOVERY_PAGE_EVENTS,
                )
                .read_all()
                .map_err(|error| {
                    ledger_error_caused_by(PREVIOUS_EPOCH_SETTLEMENT_OPERATION, &error)
                })?
                .iter()
                .map(PersistedEvent::sequence),
            );
        }
        let Some(current) = starts.into_iter().max() else {
            return Ok(StartAnchors::default());
        };
        let anchors = StartAnchors {
            previous: self.contained_settlement_anchor(current)?,
            current: Some(current),
        };
        // Without the anchor the scan begins at the ledger's start (sequence 0 precedes every
        // event), so no earlier start's own start event can hide an older epoch.
        let previous = anchors.previous.unwrap_or(0);
        if current.saturating_sub(previous) >= 2 {
            self.settle_contained_runs_between(previous, current)?;
            // Workflow #438 HELD-1 (register §1.322 HELD-R7, settled 1): over the same range, the
            // holds the runs since the last settled start reported and did not end, ended
            // `restarted` before the anchor below is recorded.
            self.end_task_holds_between(previous, current)?;
        }
        #[cfg(test)]
        if self.contained_settlement_unrecorded_for_test {
            return Ok(anchors);
        }
        self.record_contained_settlement(current)?;
        Ok(anchors)
    }

    /// Workflow #438 HELD-1 (register §1.322 HELD-R7; `contracts/scheduling/README.md`, "Held
    /// records", "The end", `restarted`): the `policy.planning_signal_observed` records after the
    /// event at `previous` and before the start event at `current`, read by the ledger's type
    /// index page by page; each held record among them whose end the planning-signal projection
    /// does not hold is ended `restarted` (no `held_for_ms`), observed at the start's time. A
    /// start that stops before recording its anchor leaves the anchor where it was, so the next
    /// one reads the range again and finds the ends already written. A held record that does not
    /// read back as one this build writes (a `gate_code` outside this build's held set, a value
    /// missing, or an id that is not the digest of its own task, alias and start) is left as it
    /// is, without an end, and the start goes on (register §1.327, settled by the coordinator on
    /// 11-12): no decision reads these records, another build's held set or digest may differ
    /// from this one's, and a start that failed here would fail again at every later start, the
    /// anchor staying where it was. Such records are named by their ledger sequence on one
    /// developer line, `actingd task_held unreadable` (Fail Loud), and `actingd suspended` lists
    /// each of them open, unparsed.
    fn end_task_holds_between(&self, previous: u64, current: u64) -> RuntimeHostResult<()> {
        use crate::policy_host::held::{
            HeldRecordRead, SignalView, reported_hold, restarted_end, unreadable_holds_line,
        };

        let records = LedgerPages::new(
            &self.ledger,
            EventQuery {
                event_type: Some(EventType::PolicyPlanningSignalObserved),
                from_sequence: Some(previous.saturating_add(1)),
                to_sequence: Some(current - 1),
                ..EventQuery::default()
            },
            previous,
            current - 1,
            RECOVERY_PAGE_EVENTS,
        )
        .read_all()
        .map_err(|error| ledger_error_caused_by(PREVIOUS_EPOCH_SETTLEMENT_OPERATION, &error))?;
        let mut observed_at_unix_ms = None;
        // The held records this build cannot read back, by ledger sequence.
        let mut unreadable = Vec::new();
        for event in &records {
            let EventPayload::Policy(PolicyPayload::PlanningSignalObserved(payload)) =
                event.payload()
            else {
                continue;
            };
            let hold = match reported_hold(&SignalView {
                signal_id: payload.signal_id(),
                kind: payload.kind(),
                task_id: payload.task_id(),
                alias: payload.instance_id(),
                outcome: payload.outcome(),
            }) {
                HeldRecordRead::Other => continue,
                HeldRecordRead::Held(hold) => hold,
                HeldRecordRead::Unreadable => {
                    unreadable.push(event.sequence());
                    continue;
                }
            };
            let ended = lock(self.policy()?, HostLocation::RecordPolicyPlanningSignal)?
                .planning_signal(&hold.ended_signal_id())?
                .is_some();
            if ended {
                continue;
            }
            let at = match observed_at_unix_ms {
                Some(at) => at,
                None => {
                    let at = self.clock.sample()?.unix_ms;
                    observed_at_unix_ms = Some(at);
                    at
                }
            };
            self.record_policy_planning_signal(restarted_end(&hold, at))?;
        }
        if let Some(line) = unreadable_holds_line(&unreadable) {
            println!("{line}");
        }
        Ok(())
    }

    /// The direct contained runs whose first task semantic fact lies after the event at
    /// `previous` (a start event, or 0 for the ledger's start) and before the start event at
    /// `current`, settled in the order of those facts.
    ///
    /// Workflow #485 START-1 (register §1.489, the coordinator's ruling B): the range is not read
    /// whole any more. The runs that have a record in it come from the ledger's link rows alone
    /// ([`actingcommand_ledger::GlobalLedger::run_starts_between`]); the range's semantic
    /// terminals (`task.completed`, `task.failed`, `task.cancelled`) and package admissions
    /// (`task.requested`) are read by the type index, a record or two a run. A run with one
    /// terminal and at most one package admission there is finished: it needs no settlement and
    /// its other records are not read. Every other run (no terminal, or two terminals or package
    /// admissions) is read: its records of the range by its run link, whose first semantic fact
    /// is the run's first fact and whose semantic facts must carry the run's whole identity
    /// (`contained_task_identity_missing`, as before), then exactly as before
    /// ([`Self::settle_previous_epoch_contained_run`]), in the order of the runs' first facts and
    /// once a request. On a sound ledger the runs settled, the records written and their order
    /// are those of the read of the whole range. What a finished run is no longer checked for at
    /// the start (its identity across its request's records, and that each of its semantic facts
    /// carries the whole identity) is §1.489's list.
    fn settle_contained_runs_between(&self, previous: u64, current: u64) -> RuntimeHostResult<()> {
        let through = current - 1;
        let read_failure = |error: actingcommand_ledger::GlobalLedgerError| {
            ledger_error_caused_by(PREVIOUS_EPOCH_SETTLEMENT_OPERATION, &error)
        };
        let runs = self
            .ledger
            .run_starts_between(previous, through)
            .map_err(read_failure)?;
        let mut reads = ContainedSettlementReads {
            runs: record_count(runs.len()),
            ..ContainedSettlementReads::default()
        };
        let terminals = self.semantic_facts_by_run(
            (previous, through),
            &[
                EventType::TaskCompleted,
                EventType::TaskFailed,
                EventType::TaskCancelled,
            ],
            |fact| matches!(fact, TaskSemanticFact::TerminalCommitted { .. }),
            &mut reads.records,
        )?;
        let packages = self.semantic_facts_by_run(
            (previous, through),
            &[EventType::TaskRequested],
            |fact| matches!(fact, TaskSemanticFact::PackageAdmitted { .. }),
            &mut reads.records,
        )?;
        let mut steps = Vec::new();
        for start in &runs {
            let ended = terminals.get(&start.run_id).copied().unwrap_or(0);
            let admitted = packages.get(&start.run_id).copied().unwrap_or(0);
            if ended == 1 && admitted <= 1 {
                reads.finished += 1;
                continue;
            }
            reads.read += 1;
            let events = LedgerPages::new(
                &self.ledger,
                EventQuery {
                    run_id: Some(start.run_id),
                    from_sequence: Some(previous.saturating_add(1)),
                    to_sequence: Some(through),
                    ..EventQuery::default()
                },
                previous,
                through,
                RECOVERY_PAGE_EVENTS,
            )
            .read_all()
            .map_err(read_failure)?;
            reads.records = reads.records.saturating_add(record_count(events.len()));
            let mut first = true;
            for event in events {
                if !matches!(
                    event.payload(),
                    EventPayload::Task(TaskPayload::Semantic(_))
                ) {
                    continue;
                }
                if TaskRunIdentity::from_semantic_event(event.payload(), event.links()).is_none() {
                    steps.push(SettlementStep::IdentityMissing(event.sequence()));
                    break;
                }
                if first {
                    first = false;
                    steps.push(SettlementStep::Settle(Box::new(event)));
                }
            }
        }
        steps.sort_by_key(SettlementStep::sequence);
        let identity_missing = || {
            RuntimeHostError::fatal(
                HostCode::ContainedTaskIdentityMissing,
                PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            )
        };
        let records = std::cell::Cell::new(reads.records);
        let mut requests = BTreeSet::new();
        for step in steps {
            let event = match step {
                SettlementStep::IdentityMissing(_) => return Err(identity_missing()),
                SettlementStep::Settle(event) => event,
            };
            let identity = TaskRunIdentity::from_semantic_event(event.payload(), event.links())
                .ok_or_else(identity_missing)?;
            if !requests.insert(identity.request_id) {
                continue;
            }
            self.settle_previous_epoch_contained_run(&event, &records)
                .map_err(|failure| *failure.error)?;
        }
        reads.records = records.get();
        println!("actingd contained_settlement {reads}");
        #[cfg(test)]
        {
            *lock(
                &self.contained_settlement_reads_for_test,
                PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
            )? = reads;
        }
        Ok(())
    }

    /// Workflow #485 START-1: per run, the records of `event_types` with a sequence in the range
    /// `(after, through]` whose semantic fact `kept` keeps, read by the type index page by page;
    /// the records read are added to `records`.
    fn semantic_facts_by_run(
        &self,
        (after, through): (u64, u64),
        event_types: &[EventType],
        kept: fn(&TaskSemanticFact) -> bool,
        records: &mut u64,
    ) -> RuntimeHostResult<BTreeMap<RunId, u64>> {
        let mut facts = BTreeMap::new();
        for event_type in event_types {
            let events = LedgerPages::new(
                &self.ledger,
                EventQuery {
                    event_type: Some(*event_type),
                    from_sequence: Some(after.saturating_add(1)),
                    to_sequence: Some(through),
                    ..EventQuery::default()
                },
                after,
                through,
                RECOVERY_PAGE_EVENTS,
            )
            .read_all()
            .map_err(|error| ledger_error_caused_by(PREVIOUS_EPOCH_SETTLEMENT_OPERATION, &error))?;
            *records = records.saturating_add(record_count(events.len()));
            for event in &events {
                if let EventPayload::Task(TaskPayload::Semantic(payload)) = event.payload()
                    && kept(payload.fact())
                    && let Some(run_id) = event.links().run_id()
                {
                    *facts.entry(*run_id).or_insert(0_u64) += 1;
                }
            }
        }
        Ok(facts)
    }

    /// #411 A65 (R3): the start event sequence `host.contained_settlement` names, the start
    /// that last completed this settlement; `None` without the fact. A fact that is not the
    /// Runtime's integer, or names no start before `current`, is
    /// `contained_settlement_anchor_invalid`.
    fn contained_settlement_anchor(&self, current: u64) -> RuntimeHostResult<Option<u64>> {
        let recorded = lock(&self.runtime_facts, PREVIOUS_EPOCH_SETTLEMENT_OPERATION)?
            .get(&RuntimeFactScope::Runtime, CONTAINED_SETTLEMENT_FACT_KEY)
            .cloned();
        let Some(recorded) = recorded else {
            return Ok(None);
        };
        let anchor = match &recorded.value {
            ContractFactValue::Integer(anchor) if recorded.source == OriginModule::Runtime => {
                u64::try_from(*anchor).ok()
            }
            _ => None,
        };
        anchor
            .filter(|anchor| *anchor < current)
            .map(Some)
            .ok_or_else(|| {
                RuntimeHostError::fatal(
                    HostCode::ContainedSettlementAnchorInvalid,
                    PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                )
            })
    }

    /// #411 A65 (R3): records `host.contained_settlement`, the start event sequence of this
    /// start (`current`), once its settlement has completed.
    fn record_contained_settlement(&self, current: u64) -> RuntimeHostResult<()> {
        let anchor = i64::try_from(current).map_err(|_| {
            RuntimeHostError::fatal(
                HostCode::ContainedSettlementAnchorInvalid,
                PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            )
        })?;
        let now = self.clock.sample()?.unix_ms;
        let previous = lock(&self.runtime_facts, PREVIOUS_EPOCH_SETTLEMENT_OPERATION)?
            .get(&RuntimeFactScope::Runtime, CONTAINED_SETTLEMENT_FACT_KEY)
            .map(|record| record.observed_at_unix_ms);
        let observed_at_unix_ms =
            previous.map_or(now, |previous| now.max(previous.saturating_add(1)));
        self.record_runtime_fact_with_event(RuntimeFactRecord {
            scope: RuntimeFactScope::Runtime,
            key: CONTAINED_SETTLEMENT_FACT_KEY.to_owned(),
            value: ContractFactValue::Integer(anchor),
            observed_at_unix_ms,
            source: OriginModule::Runtime,
            ttl_ms: None,
        })
        .map(|_| ())
    }

    /// The settlement of the run whose first semantic fact of the range is `first_fact`, unchanged
    /// by #485 START-1 but for `records`, which counts the records its reads return.
    fn settle_previous_epoch_contained_run(
        &self,
        first_fact: &PersistedEvent,
        records: &std::cell::Cell<u64>,
    ) -> Result<(), RequestFailure> {
        let identity_missing = || {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ContainedTaskIdentityMissing,
                PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            ))
        };
        let links = first_fact.links();
        let request_id = *links.request_id().ok_or_else(identity_missing)?;
        let correlation_id = *links.correlation_id().ok_or_else(identity_missing)?;
        let instance_id = *links.instance_id().ok_or_else(identity_missing)?;
        let task_id = *links.task_id().ok_or_else(identity_missing)?;
        let run_id = *links.run_id().ok_or_else(identity_missing)?;
        // #411 A65: each read is paged on one index (R1) and keeps the ledger's cause (R2).
        let read = |query: EventQuery| -> Result<Vec<PersistedEvent>, RequestFailure> {
            let events = self
                .ledger
                .latest_sequence()
                .and_then(|through| {
                    LedgerPages::new(&self.ledger, query, 0, through, RECOVERY_PAGE_EVENTS)
                        .read_all()
                })
                .map_err(|error| {
                    RequestFailure::poison_without_terminal(ledger_error_caused_by(
                        PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                        &error,
                    ))
                })?;
            records.set(records.get().saturating_add(record_count(events.len())));
            Ok(events)
        };
        let events = read(EventQuery {
            request_id: Some(request_id),
            ..EventQuery::default()
        })?;
        // The scheduler chain: the run of a policy dispatch keeps `reconcile_policy_dispatches`.
        let run_events = read(EventQuery {
            run_id: Some(run_id),
            ..EventQuery::default()
        })?;
        if run_events
            .iter()
            .chain(&events)
            .any(|event| event.event_type() == EventType::PolicyDispatchIntent)
        {
            return Ok(());
        }
        let (run_identity, lease_id) =
            contained_task_recovery_identity(&events, PREVIOUS_EPOCH_SETTLEMENT_OPERATION)?
                .ok_or_else(identity_missing)?;
        // Candidate discovery covers only the previous epoch. A later fact cannot move an
        // older run's first fact into that epoch.
        if events.iter().any(|event| {
            event.sequence() < first_fact.sequence()
                && TaskRunIdentity::from_semantic_event(event.payload(), event.links()).is_some()
        }) {
            return Ok(());
        }
        let packages = events
            .iter()
            .filter(|event| {
                matches!(event.payload(), EventPayload::Task(TaskPayload::Semantic(payload))
                if matches!(payload.fact(), TaskSemanticFact::PackageAdmitted { .. }))
            })
            .count();
        if packages > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskRequestPackageReused,
                    PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let terminals = events
            .iter()
            .filter(|event| {
                matches!(
                    event.payload(),
                    EventPayload::Task(TaskPayload::Semantic(payload))
                        if matches!(payload.fact(), TaskSemanticFact::TerminalCommitted { .. })
                )
            })
            .count();
        if terminals > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskTerminalStateInconsistent,
                    PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        if terminals == 1
            || !lock(
                &self.registered_instances,
                HostLocation::ReadInstanceRegistry,
            )?
            .contains_key(&instance_id)
        {
            return Ok(());
        }
        // The original request's identity, as a resubmission of it would arrive: only its
        // request, correlation and causation reach the recovery links.
        let identity_invalid = || {
            RequestFailure::poison_without_terminal(RuntimeHostError::fatal(
                HostCode::ContainedTaskRecoveryIdentityInvalid,
                PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                RuntimeErrorCode::RuntimeHalted,
            ))
        };
        let submitted_at_unix_ms = self
            .runtime_clock_sample()
            .map_err(RequestFailure::poison_without_terminal)?
            .unix_ms;
        let original = recovery_request_identity(
            request_id,
            correlation_id,
            links.causation_id(),
            submitted_at_unix_ms,
        )
        .ok_or_else(identity_invalid)?;
        let validated = original.validate().map_err(|_| identity_invalid())?;
        self.append_recovered_contained_task_terminal(
            &validated,
            instance_id,
            lease_id,
            task_id,
            run_id,
        )?;
        let Some(lease_id) = lease_id else {
            return Ok(());
        };
        let lease_events = read(EventQuery {
            lease_id: Some(lease_id),
            ..EventQuery::default()
        })?;
        let granted = lease_events.iter().any(|event| {
            event.event_type() == EventType::LeaseGranted
                && event.links().instance_id() == Some(&run_identity.instance_id)
                && run_identity.matches_links(event.links())
        });
        let lease_terminals = lease_events
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type(),
                    EventType::LeaseReleased | EventType::LeaseExpired
                ) && event.links().lease_id() == Some(&lease_id)
            })
            .count();
        match lease_terminals {
            0 if granted => {
                self.append_recovered_contained_task_release(
                    &validated,
                    instance_id,
                    lease_id,
                    task_id,
                    run_id,
                )?;
                Ok(())
            }
            0 | 1 => Ok(()),
            _ => Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskLeaseTerminalStateInconsistent,
                    PREVIOUS_EPOCH_SETTLEMENT_OPERATION,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            )),
        }
    }

    /// #411 A64 (ruling C-43): a run that reached its deadline enters its end phase before any of
    /// its end work (the diagnostic seal, the capture summary, the terminal, the close), when it
    /// still holds its lease then (the lease is registered under the run's token). Its control
    /// notes the phase first, under the scheduler's lock: the lease sweep then leaves the run's
    /// lease to the run until the end grace (`host_claims.run_end_grace_ms`, the configuration in
    /// effect) ends. Then the lease is renewed once to the end grace from now, with the renew
    /// records of a Runtime-held lease, and the run's end uses the renewed token. A refused
    /// renewal (the lease had lapsed before the end began, and the sweep had not ended it yet) is
    /// recorded by the renewal and the end goes on under the old token: a lapsed lease then costs
    /// the instance a fence, never the Runtime.
    ///
    /// A lease that had already ended when the run's end began (it lapsed during the run and the
    /// sweep expired it) is not the end's to hold: the run enters no end phase, attempts no
    /// renewal and ends as before C-43 (its terminal is refused and its settlement releases the
    /// lease; #670 final review, test (g)). Any other refusal of the lease's position is left to
    /// the terminal's own check, which ends the run with it as before. A failure that poisons (a
    /// ledger failure) ends the run as before.
    ///
    /// ISO-5a (#419, ISO-M rows A08, A11; C-43 point 3: no step of a run's end may stop the
    /// Runtime): a run that ends otherwise (`deadline_end` false: a success, another failure,
    /// a cancel) enters its end phase the same way while it holds its lease. Its lease is renewed
    /// only when it would lapse inside the end grace; a lease that outlasts the grace already
    /// covers the end, and is kept as it is.
    ///
    /// LEASE-GONE (the coordinator's ruling of 12-10, G2): whatever the run ended with, a lease the
    /// scheduler still holds for it enters the end phase, lapsed or not: the sweep leaves a running
    /// run's lapsed lease to it (G1, [`Self::run_keeps_lease`]), so a lease that lapsed in a long
    /// wait or a device step is still there, and its end goes on under it as a deadline end's does
    /// (a renewal the lapsed lease refuses is recorded by the renewal and the old token kept). G3:
    /// a lease the scheduler no longer holds (`lease_missing`, `lease_mismatch`: the sweep took it
    /// past that bound, or it was released or handed on) is not the run's any more, and is answered
    /// [`RunEndLease::Gone`] with that refusal; the run then ends without it
    /// ([`Self::end_run_without_lease`]). Any other refusal of the lease's position is left to the
    /// terminal's own check, as before.
    ///
    /// Fix round 1 (the coordinator's revision): V2, an end that is not the run's deadline and
    /// begins with its lease already lapsed enters an end phase marked so
    /// ([`RunEndPhase::lapsed_before`]): a close that meets the lapsed lease is then owed and
    /// fenced as #461 and #475 owe it, not as #411 A64's, and a failed run's hand-over of its key
    /// withholds the key until that close is made, as before G2. V3, such an end attempts no
    /// renewal (the lapsed lease refuses it every time) and goes on under the run's own token. A
    /// deadline end is unchanged. V8: a lease gone while a shutdown is asked is answered
    /// [`RunEndLease::Gone`] too: the run's end without it touches neither the device nor the
    /// lease, so a shutdown has no reason to take another path.
    fn enter_run_end_phase(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        connection_id: ConnectionId,
        control: &ContainedRunControl,
        deadline_end: bool,
    ) -> Result<RunEndLease, RequestFailure> {
        let grace_ms = self
            .run_end_grace_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        let now = self
            .monotonic_ms()
            .map_err(RequestFailure::poison_without_terminal)?;
        let grace_end = now.saturating_add(grace_ms);
        // Fix round 1 (V2, V3): an end that is not the run's deadline, its lease lapsed already
        // (the scheduler refuses a lease whose end is not after now).
        let lapsed_before = !deadline_end && token.expires_at_monotonic_ms() <= now;
        let held = {
            let scheduler = lock(&self.scheduler, HostLocation::ReadTaskLeaseConnection)?;
            match scheduler.connection_for_token(token) {
                Ok(_) => {
                    control.enter_end_phase(RunEndPhase {
                        lease_id: token.lease_id(),
                        until_monotonic_ms: grace_end,
                        lapsed_before,
                    });
                    true
                }
                Err(error @ (SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch)) => {
                    return Ok(RunEndLease::Gone(Box::new(
                        RuntimeHostError::scheduler(HostLocation::ReadTaskLeaseConnection, &error)
                            .naming_lease(token.lease_id()),
                    )));
                }
                Err(_) => false,
            }
        };
        // Workflow #437 MAPP-2a: a run on a borrowed key never renews it: a renewal mints a new
        // token, and the run the key is handed back to checks the one it holds.
        if !held
            || control.borrows_key()
            || lapsed_before
            || (!deadline_end && token.expires_at_monotonic_ms() >= grace_end)
        {
            return Ok(RunEndLease::Kept(token.clone()));
        }
        match self.renew_held_lease(request, token, connection_id, grace_ms) {
            Ok(renewed) => Ok(RunEndLease::Kept(renewed)),
            Err(failure) if failure.poison_runtime || failure.error.is_fatal() => Err(failure),
            Err(_) => Ok(RunEndLease::Kept(token.clone())),
        }
    }

    /// LEASE-GONE (the coordinator's ruling of 12-10, G3, G4): the end of the run `runtime` whose
    /// lease was gone when its end began (`gone`, the scheduler's refusal of it,
    /// [`RunEndLease::Gone`]). That lease's end has done what the device needed (the sweep's expiry,
    /// or its holder's release), and the instance may already be another holder's. So the run
    /// writes no terminal and makes no step that needs its lease (no capture summary, no reset, no
    /// release, no close, no ladder, no fence); it only closes what is its own (its diagnostic
    /// stream, aborted). It ends with `gone` (`lease_missing`, `lease_mismatch`), not severe, with
    /// what its kernel returned (`execution`) as its `prior_task` link; a policy run settles as a run
    /// without a terminal, its settlement ending the lease's record. One warning tells of it, as a
    /// breach of a run is told (`HostShared::warn_run_breach`: `contained_task_breach_contained`,
    /// the lease's code as `failure_code`, the instance's alias and the run's request): a
    /// `runtime.failed` record under the run's links, which the ledger takes from a run whose lease
    /// has ended as it takes the scheduler's refusals linked to that lease, and a line of the
    /// daemon's log. A warning the ledger refused is that refusal, the Runtime's; so is a diagnostic
    /// stream whose abort poisons. Fix round 1 (V14): the run's capture pipeline is left to its
    /// drop with the run's object: it holds its frames in memory only (its frame store writes no
    /// spill file), so nothing of it is on disk to clean.
    ///
    /// Fix round 1 (V4): a run whose kernel's failure poisons (a select record the ledger refused,
    /// at the run's deadline) ends with that failure, as the Runtime's: the lease's refusal is
    /// joined to it (`run_lease`), the run's diagnostic stream is aborted, and nothing is told; its
    /// poison stops the Runtime at the request's boundary, as before G3.
    fn end_run_without_lease(
        &self,
        runtime: &mut RuntimeContainedTask<'_>,
        execution: Result<ContainedTaskOutcome, ContainedTaskRunError<RequestFailure>>,
        gone: RuntimeHostError,
    ) -> RequestFailure {
        let prior = match execution {
            Ok(_) => None,
            Err(
                ContainedTaskRunError::Boundary(mut failure)
                | ContainedTaskRunError::NonfatalOperation(mut failure),
            ) if failure.poison_runtime => {
                *failure.error = failure
                    .error
                    .as_ref()
                    .clone()
                    .with_related_failure("run_lease", &gone);
                failure.error.lifecycle.task_timing = Some(runtime.task_timing.snapshot());
                if let Err(cleanup) = runtime.abort_diagnostic() {
                    *failure.error = failure
                        .error
                        .as_ref()
                        .clone()
                        .with_related_failure("diagnostic_cleanup", &cleanup.error);
                }
                return failure;
            }
            Err(
                ContainedTaskRunError::Boundary(failure)
                | ContainedTaskRunError::NonfatalOperation(failure),
            ) => Some(*failure.error),
            Err(ContainedTaskRunError::Task(error)) => Some(RuntimeHostError::relayed_request(
                error.code().as_str(),
                ContractLocation::RunContainedTask.as_str(),
                RuntimeErrorCode::BackendOperationFailed,
            )),
        };
        let mut error = match &prior {
            Some(prior) => gone.with_related_failure("prior_task", prior),
            None => gone,
        };
        error.lifecycle.task_timing = Some(runtime.task_timing.snapshot());
        if let Err(cleanup) = runtime.abort_diagnostic() {
            if cleanup.poison_runtime {
                return cleanup;
            }
            error = error.with_related_failure("diagnostic_cleanup", &cleanup.error);
        }
        // Workflow #531: what the run's captures measured is told of this end too.
        if let Err(refused) = runtime.record_capture_timings() {
            return refused;
        }
        if let Err(warning) = self.warn_run_breach(
            &error,
            runtime.instance_alias,
            runtime.control.request_id,
            runtime.links(),
        ) {
            return warning;
        }
        RequestFailure::request(error, RuntimeReceiptState::Failed, None)
    }

    /// Whether a policy run that ended with a failure carrying no task failure evidence commits
    /// its terminal (`task.failed`, the failure's own outcome) as a direct run's failure does
    /// (`contracts/policy-suspension.md`, "A failure without task evidence"). Not a run the host
    /// started itself (a startup package, a rung, a switch's startup run), which ends as before.
    /// Never a failure that poisons, a fatal one, a capacity refusal, one whose resources were left
    /// unconfirmed (its lease end fences the instance and settles the fence's failure), a stop's,
    /// or one whose terminal would settle with another class than the run settles with without a
    /// terminal (`Recoverable`). And only while the run's lease is current by the terminal's own
    /// check (`connection_for_token`, as `append_contained_task_terminal` reads it), the run in its
    /// end phase under that lease and no shutdown asked, so the terminal's own check cannot find
    /// the lease gone outside an end phase. A run whose lease is gone, or whose lease cannot be
    /// read so, writes no terminal, as before: its own lease end releases a lease still current,
    /// and only a lease already gone gets its release from the run's settlement. One this admits
    /// still writes none when its capture summary cannot be written for another cause than a
    /// capacity refusal, neither poisoning nor fatal (the caller keeps that failure as the run's
    /// `cleanup` link).
    fn policy_run_boundary_terminal(
        &self,
        control: &ContainedRunControl,
        token: &LeaseToken,
        failure: &RequestFailure,
        outcome: &Outcome,
        failure_severe: bool,
    ) -> Result<bool, RequestFailure> {
        if control.is_host_package()
            || failure.poison_runtime
            || failure.error.is_fatal()
            || failure.error.lifecycle.capacity.is_some()
            || failure.error.code() == SharedCode::CapacityAdmissionRefused.as_str()
            || failure.error.lifecycle.resource_quiescence == Some(ResourceQuiescence::Unconfirmed)
            || outcome.is(RuntimeErrorCode::ContainedTaskCancelled)
            || actingcommand_contract::scheduled_failure_class(outcome.code(), failure_severe)
                != actingcommand_contract::PolicyFailureClass::Recoverable
            || self.fatal.is_shutdown_requested()
        {
            return Ok(false);
        }
        if self
            .run_end_phase_of_lease(token.lease_id())
            .map_err(RequestFailure::poison_without_terminal)?
            .is_none()
        {
            return Ok(false);
        }
        Ok(
            lock(&self.scheduler, HostLocation::ReadTaskLeaseConnection)?
                .connection_for_token(token)
                .is_ok(),
        )
    }

    /// #411 A64 (ruling C-43): the control of the registered run whose end phase runs under
    /// `lease_id`.
    pub(super) fn run_end_control_of_lease(
        &self,
        lease_id: LeaseId,
    ) -> RuntimeHostResult<Option<Arc<ContainedRunControl>>> {
        Ok(
            lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
                .values()
                .find(|control| {
                    control
                        .end_phase()
                        .is_some_and(|phase| phase.lease_id == lease_id)
                })
                .cloned(),
        )
    }

    /// #411 A64 (ruling C-43): the end phase of the registered run whose end runs under
    /// `lease_id`, when that run reached its deadline while it held the lease.
    pub(super) fn run_end_phase_of_lease(
        &self,
        lease_id: LeaseId,
    ) -> RuntimeHostResult<Option<RunEndPhase>> {
        Ok(self
            .run_end_control_of_lease(lease_id)?
            .and_then(|control| control.end_phase()))
    }

    /// #411 A64 (ruling C-43): whether the lease sweep leaves the lapsed `token` to its run at
    /// `now`: the run on it is in its end phase and its end grace has not ended.
    pub(super) fn run_end_keeps_lease(
        &self,
        token: &LeaseToken,
        now: u64,
    ) -> RuntimeHostResult<bool> {
        Ok(self
            .run_end_phase_of_lease(token.lease_id())?
            .is_some_and(|phase| now < phase.until_monotonic_ms))
    }

    /// LEASE-GONE (the coordinator's ruling of 12-10, G1): whether the lease sweep leaves the
    /// lapsed `token` to its run at `now`. A run in its end phase keeps it until its end grace ends
    /// ([`Self::run_end_keeps_lease`], #411 A64, unchanged). A run still registered that executes
    /// under it ([`ContainedRunControl::note_lease`]) and has not begun its end keeps it until the
    /// run's host deadline plus the end grace (`host_claims.run_end_grace_ms`, the value A64 reads,
    /// read now): meanwhile the instance stays the run's, as while it runs, and the run reaches the
    /// device no more (its deadline, and the lapsed lease the scheduler refuses at each write, stop
    /// it). Past that bound the sweep expires the lease as any lapsed lease, with its device
    /// handling. A run with no deadline yet keeps nothing this way.
    pub(super) fn run_keeps_lease(&self, token: &LeaseToken, now: u64) -> RuntimeHostResult<bool> {
        if self.run_end_keeps_lease(token, now)? {
            return Ok(true);
        }
        let running_deadline = lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
            .values()
            .filter(|control| {
                control.lease() == Some(token.lease_id()) && control.end_phase().is_none()
            })
            .map(|control| control.deadline())
            .filter(|deadline| *deadline != 0)
            .max();
        let Some(deadline) = running_deadline else {
            return Ok(false);
        };
        Ok(now < deadline.saturating_add(self.run_end_grace_ms()?))
    }

    /// The console's live view (since 0.12.198; `contracts/live-view.md`, "The words of a view"): the
    /// host deadline, on the Runtime's monotonic clock, of the run that executes under `lease_id`
    /// ([`ContainedRunControl::note_lease`]); the latest one when a run of the host's own executes on
    /// the same key. `None` for a lease no run executes under: a Lab operation's or a client's own,
    /// whose expiry a renewal moves, and a run's before it executes.
    pub(super) fn run_deadline_of_lease(
        &self,
        lease_id: LeaseId,
    ) -> RuntimeHostResult<Option<u64>> {
        Ok(
            lock(&self.contained_runs, HostLocation::ReadActiveContainedRun)?
                .values()
                .filter(|control| control.lease() == Some(lease_id))
                .map(|control| control.deadline())
                .filter(|deadline| *deadline != 0)
                .max(),
        )
    }

    /// Registers the run `request_id` of `instance_id`: `client_cancellable` for a client's direct
    /// run, `host` for a run the host starts itself (Workflow #390 EXEC-3), marked before the run
    /// enters the registry so that no stop ever sees a host run unmarked (Workflow #429 R-6b2).
    fn begin_contained_run(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        client_cancellable: bool,
        host: bool,
    ) -> Result<ActiveContainedRun<'_>, RequestFailure> {
        let mut active = lock(&self.contained_runs, HostLocation::BeginContainedRun)?;
        if active.contains_key(&request_id) {
            return Err(contained_task_replay_denied(
                HostCode::ContainedTaskAlreadyRunning,
            ));
        }
        let control = Arc::new(ContainedRunControl::new(
            request_id,
            instance_id,
            client_cancellable,
        ));
        if host {
            control.note_host_package();
        }
        active.insert(request_id, Arc::clone(&control));
        drop(active);
        Ok(ActiveContainedRun {
            active: &self.contained_runs,
            request_id,
            control,
        })
    }

    /// Workflow #191 ps1 (b): waits until no contained run of `instance_id` is in flight. With
    /// `stop_at` (a person's pause: the drain deadline, or now for a standing pause's
    /// continuation), a run still in flight then is asked to stop at its next checkpoint
    /// (`contained_task_paused`); without it (HOLD-WAIT: a tool's hold) no run is ever asked to
    /// stop, and the drain only waits. No lease is preempted or reclaimed. Runs still in flight at
    /// `grace` end the drain short ([`PauseDrainEnd::PastGrace`], with how many). Stage (c) (ps2)
    /// drains again with the same deadlines when a run started after (b). #480 PG-2c: the drain
    /// answers how it ended ([`PauseDrainEnd`]) and its caller decides by the pause's mode (a
    /// tool's hold fails, `scheduling_pause_drain_interrupted` or
    /// `scheduling_pause_drain_incomplete`; a person's pause is kept or stands); without `grace` (a
    /// standing pause's continuation) it waits until the runs ended; with `watched`, the pause's
    /// alias and revision, it ends once a person's resume lifted that pause. #480 PG-2e: with
    /// `noted`, the pause's alias and revision (stage (b), either mode), every poll keeps what it
    /// read in the pause's way with the pause (`note_pause_drain`: `contained_run` while a run of
    /// the instance is in flight, else nothing), which the status answers.
    pub(super) fn drain_contained_runs_for_pause(
        &self,
        instance_id: InstanceId,
        stop_at: Option<Instant>,
        grace: Option<Instant>,
        watched: Option<(&str, u64)>,
        noted: Option<(&str, u64)>,
    ) -> Result<PauseDrainEnd, RequestFailure> {
        // Request identity -> (the run's control, whether this drain asked it to stop).
        let mut tracked = BTreeMap::<RequestId, (Arc<ContainedRunControl>, bool)>::new();
        let mut summary = SchedulingDrainSummary {
            finished: 0,
            cancelled: 0,
        };
        loop {
            if let Some(error) = self
                .fatal
                .current()
                .map_err(RequestFailure::poison_without_terminal)?
            {
                return Err(RequestFailure::poison_without_terminal(error));
            }
            if self.fatal.is_shutdown_requested() {
                return Ok(PauseDrainEnd::Interrupted(summary));
            }
            if let Some((alias, revision)) = watched
                && !self
                    .instance_pause_held(alias, revision)
                    .map_err(RequestFailure::poison_without_terminal)?
            {
                return Ok(PauseDrainEnd::Lifted(summary));
            }
            let active = lock(&self.contained_runs, HostLocation::ReadPausedInstanceRuns)?
                .iter()
                .filter(|(_, control)| control.instance_id == instance_id)
                .map(|(request_id, control)| (*request_id, Arc::clone(control)))
                .collect::<BTreeMap<_, _>>();
            let ended = tracked
                .iter()
                .filter(|(request_id, (control, _))| {
                    active
                        .get(request_id)
                        .is_none_or(|current| !Arc::ptr_eq(current, control))
                })
                .map(|(request_id, (_, cancelled))| (*request_id, *cancelled))
                .collect::<Vec<_>>();
            for (request_id, cancelled) in ended {
                tracked.remove(&request_id);
                let count = if cancelled {
                    &mut summary.cancelled
                } else {
                    &mut summary.finished
                };
                *count = count.checked_add(1).ok_or_else(|| {
                    pause_drain_fatal(HostCode::SchedulingPauseDrainCountOverflow)
                })?;
            }
            for (request_id, control) in active {
                tracked.entry(request_id).or_insert((control, false));
            }
            if let Some((alias, revision)) = noted {
                self.note_pause_drain(alias, revision, !tracked.is_empty())?;
            }
            if tracked.is_empty() {
                return Ok(PauseDrainEnd::Drained(summary));
            }
            let now = Instant::now();
            // HOLD-WAIT: only a person's pause asks a run to stop; a tool's hold passes no
            // `stop_at` and waits. A person's `grace` never comes before its `stop_at`, so its runs
            // are asked to stop at the poll that ends the drain past the grace, as before.
            if stop_at.is_some_and(|stop_at| now >= stop_at) {
                for (control, cancelled) in tracked.values_mut() {
                    if !*cancelled && control.request_pause_cancel() {
                        *cancelled = true;
                    }
                }
            }
            if grace.is_some_and(|grace| now >= grace) {
                return Ok(PauseDrainEnd::PastGrace(summary, tracked.len()));
            }
            thread::sleep(SCHEDULING_PAUSE_DRAIN_POLL_INTERVAL);
        }
    }

    /// Keeps a committed `task.failed` on the control of the run that is still active under
    /// `request_id`; a terminal appended for no active run (replay recovery) keeps nothing.
    fn note_failed_task_terminal(
        &self,
        request_id: RequestId,
        terminal: FailedTaskTerminal,
    ) -> RuntimeHostResult<()> {
        let control = lock(&self.contained_runs, HostLocation::NoteFailedTaskTerminal)?
            .get(&request_id)
            .cloned();
        if let Some(control) = control {
            *lock(
                &control.failed_terminal,
                HostLocation::NoteFailedTaskTerminal,
            )? = Some(terminal);
        }
        Ok(())
    }

    /// #411 B37 (A35-S1): keeps a committed terminal's busy end on the control of the run that
    /// is still active under `request_id`, as `note_failed_task_terminal` keeps a failure.
    fn note_busy_task_terminal(
        &self,
        request_id: RequestId,
        busy_end: BusyEnd,
    ) -> RuntimeHostResult<()> {
        let control = lock(
            &self.contained_runs,
            HostLocation::AppendContainedTaskTerminal,
        )?
        .get(&request_id)
        .cloned();
        if let Some(control) = control {
            control.note_busy_end(busy_end);
        }
        Ok(())
    }

    pub(super) fn append_contained_task_terminal(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        mut draft: ContainedTaskTerminalDraft,
    ) -> Result<PersistedEvent, RequestFailure> {
        let task_timing = draft.task_timing.clone();
        let result = (|| {
            let links = self
                .events
                .request_links(
                    request,
                    Some(token.instance_id()),
                    Some(token.lease_id()),
                    None,
                )
                .with_task_id(draft.task_id)
                .with_run_id(draft.run_id);
            // The task's lease is still current when its terminal is written. Workflow #191 H: the
            // device session stays with the instance; the lease end closes one that must close.
            // #411 A64 (ruling C-43): a run in its end phase whose lease the sweep expired after its
            // end grace still commits its terminal, which carries `lease_expired` (naming the
            // lease) beside the run's own failure; its instance is fenced once the terminal is
            // committed (below), never the Runtime.
            let end_phase = self
                .run_end_phase_of_lease(token.lease_id())
                .map_err(RequestFailure::poison_without_terminal)?;
            let task_connection = lock(&self.scheduler, HostLocation::ReadTaskLeaseConnection)?
                .connection_for_token(token);
            let lapsed = match task_connection {
                Ok(_) => None,
                Err(SchedulerError::LeaseMissing | SchedulerError::LeaseMismatch)
                    if end_phase.is_some() && !self.fatal.is_shutdown_requested() =>
                {
                    Some(
                        RuntimeHostError::scheduler(
                            HostLocation::ReadTaskLeaseConnection,
                            &SchedulerError::LeaseExpired,
                        )
                        .naming_lease(token.lease_id()),
                    )
                }
                Err(error) => {
                    return Err(RequestFailure::poison_without_terminal(
                        RuntimeHostError::scheduler(HostLocation::ReadTaskLeaseConnection, &error),
                    ));
                }
            };
            if let Some(lapse) = &lapsed {
                draft.failure = draft
                    .failure
                    .take()
                    .map(|failure| failure.joined(CauseRelation::Related, lapse.outcome()));
            }
            #[cfg(test)]
            self.consume_contained_task_checkpoint_for_test(
                ContainedTaskCheckpointPoint::BeforeTerminalAppend,
                ContainedTaskCheckpointIdentity::new(
                    request.request_id(),
                    token.instance_id(),
                    token.lease_id(),
                ),
            )
            .map_err(RequestFailure::poison_without_terminal)?;
            // Workflow #335 S5b: a successful terminal that took resource readings first runs the
            // live pool check, the terminal checks and the publication (stages 0-2); then this
            // original flow runs again in full (stage 3). Every other terminal runs it alone.
            // Workflow #522 BOOK-B2: while books are in use, the records the publication wrote of
            // each key are kept for the run's book (`trails`), in memory only; BOOK-B3: and the
            // readings it compares.
            let mut trails = self
                .book_use
                .since()
                .map(|_| crate::resource_booking::RunTrails::default());
            let reading_failure = match draft.resource_readings.take() {
                Some(readings) if draft.outcome == TaskOutcome::Success => self
                    .publish_contained_task_resource_readings(
                        request,
                        token,
                        &links,
                        &mut draft,
                        readings,
                        trails.as_mut(),
                    )?,
                _ => None,
            };
            // MAINT-HOLD (H9): whether the run is one of the instance's own startup package, read
            // before the update's clear below takes what tells it.
            let own_startup = draft
                .update_clear_alias
                .as_ref()
                .is_some_and(|clear| clear.startup);
            // UPD-1 (design §3.3): a store update package's successful run (its readings, if
            // any, published) clears its instance's `health.application.update_required` before
            // its terminal, and so does (#503 UPD-START) a successful run of the instance's own
            // startup package; a store refusal fails the run instead.
            let reading_failure = match reading_failure {
                Some(failure) => Some(failure),
                None => self.clear_application_update_before_terminal(&mut draft)?,
            };
            // MAINT-HOLD (H9): a successful run the host did not start itself, and no run of the
            // instance's own startup package, sets the instance's
            // `health.application.maintenance` back to 0; a store refusal fails the run instead.
            let reading_failure = match reading_failure {
                Some(failure) => Some(failure),
                None => {
                    self.clear_maintenance_before_terminal(request, token, &mut draft, own_startup)?
                }
            };
            // Workflow #522 BOOK-B2: what the run noted for its book, and what its book reads
            // besides, taken before the gate; nothing while books are not in use.
            let run_book = trails.and_then(|trails| {
                self.run_book_before_gate(request.request_id(), token.instance_id(), trails)
            });
            let gate = lock(
                &self.fact_write_gate,
                HostLocation::AppendContainedTaskTerminal,
            )
            .map_err(RequestFailure::poison_without_terminal)?;
            let (summary_committed, requested_summary, projection) =
                match self.check_contained_task_terminal(request, token, &draft, &links)? {
                    ContainedTaskTerminalCheck::AlreadyCommitted(rejected) => {
                        drop(gate);
                        return Err(self.contained_task_terminal_already_committed(&rejected));
                    }
                    ContainedTaskTerminalCheck::Open {
                        summary_committed,
                        requested_summary,
                        projection,
                    } => (summary_committed, requested_summary, projection),
                };
            let (scheduling_disposition, projection_failure) = match projection {
                Ok(disposition) => (disposition, None),
                // A rejected projection still owes the run a terminal fact: commit it as failed.
                Err(failure) if failure.error.code().starts_with("contained_task_outcome_") => {
                    draft.outcome = TaskOutcome::Failure;
                    draft.final_page = None;
                    draft.failure = Some(failure.error.outcome());
                    draft.failure_severe = failure.poison_runtime;
                    (None, Some(failure))
                }
                Err(failure) => return Err(failure),
            };
            // Workflow #522 BOOK-B2 (`contracts/resource-readings.md`, "Bookings"): the run's book,
            // in this hold of the gate and before its terminal: a success books on the outcome
            // its terminal selects, every other end stops what the run may have changed. What the
            // write met is recorded once the gate is released; nothing of it changes the terminal.
            // BOOK-B3 ("Reconciliation"): the readings it published are compared in the same
            // write, and a drift is told under the run's links after its terminal.
            let succeeded_on = scheduling_disposition
                .as_ref()
                .filter(|_| draft.outcome == TaskOutcome::Success)
                .map(|disposition| disposition.outcome_key().to_owned());
            // BOOK-B4b, the chain's head: a run that completed a designated effect did what its
            // package is for, so it did more than go to the page.
            let only_went = draft.outcome == TaskOutcome::Success
                && scheduling_disposition.as_ref().is_none_or(|disposition| {
                    disposition.effect().condition()
                        == actingcommand_contract::SchedulingEffectCondition::NoDesignatedEffect
                });
            // #411 B37 (A35-S1, design §2.2): a successful terminal on a mapping its package marks
            // `busy` is noted on the run's control once it is committed. Workflow #522 BOOK-RB: and it
            // reads no key back for the book: what still goes on may take more of it.
            let busy_end = scheduling_disposition.as_ref().and_then(|disposition| {
                busy_end_of(
                    draft.scheduling_outcome.as_ref(),
                    disposition,
                    draft.final_page.as_deref(),
                )
            });
            let book_notes = self
                .book_run_under_gate(
                    run_book,
                    draft.run_id.transport(),
                    only_went,
                    succeeded_on.as_deref(),
                    busy_end.is_some(),
                )
                .map(|notes| notes.on_run(&links));
            let mut appended = Vec::with_capacity(3);
            if !summary_committed && let Some(summary) = requested_summary {
                appended.push(
                    self.append_event_under_fact_gate(
                        EventSeverity::Info,
                        EventSource::Runtime,
                        OriginModule::CapturePipeline,
                        EventActor::Runtime,
                        links.clone(),
                        CapturePayloadDraft::summary_committed(summary, AuditInput::new()),
                    )
                    .map_err(RequestFailure::poison_without_terminal)?,
                );
            }
            if !draft.intent_already_recorded {
                appended.push(
                    self.append_event_under_fact_gate(
                        EventSeverity::Info,
                        EventSource::Runtime,
                        OriginModule::Runtime,
                        EventActor::Runtime,
                        links.clone(),
                        TaskPayloadDraft::semantic(
                            TaskSemanticFact::Finalizing {
                                task_result: draft.outcome,
                            },
                            AuditInput::new(),
                        ),
                    )
                    .map_err(RequestFailure::poison_without_terminal)?,
                );
            }
            // Ledger revision 3 (model N2): a terminal's severity is its outcome's category; a
            // successful terminal carries no outcome, a failed or cancelled one must.
            let severity = match (draft.outcome, &draft.failure) {
                (TaskOutcome::Success, None) => EventSeverity::Info,
                (TaskOutcome::Failure | TaskOutcome::Cancelled, Some(failure)) => {
                    EventSeverity::from_category(failure.category())
                }
                _ => {
                    return Err(RequestFailure::poison_without_terminal(
                        RuntimeHostError::fatal(
                            HostCode::ContainedTaskTerminalSeverityInvalid,
                            HostLocation::AppendContainedTaskTerminal,
                            RuntimeErrorCode::RuntimeHalted,
                        ),
                    ));
                }
            };
            #[cfg(test)]
            if draft.scheduling_outcome.is_some()
                && self
                    .scheduling_terminal_append_failures
                    .swap(0, Ordering::AcqRel)
                    != 0
            {
                return Err(RequestFailure::poison_without_terminal(
                    RuntimeHostError::fatal(
                        crate::codes::test_spellings::TestCode::SchedulingTerminalAppendInjectedFailure,
                        crate::codes::HostLocation::AppendContainedTaskTerminal,
                        RuntimeErrorCode::RuntimeHalted,
                    ),
                ));
            }
            let fence_links = lapsed.as_ref().map(|_| links.clone());
            let terminal_event = self
                .append_event_under_fact_gate(
                    severity,
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                    links,
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::TerminalCommitted {
                            task_result: draft.outcome,
                            final_page: draft.final_page,
                            executed_steps: draft.executed_steps,
                            outcome: draft.failure.clone(),
                            failure_severe: draft.failure_severe,
                            scheduling_disposition,
                            task_timing: draft.task_timing,
                            // Ledger revision 14 (Workflow #501 L-1, LD4; S4): only a failed or
                            // cancelled terminal of a run that ended in an external step whose
                            // program did not exit by itself carries its result.
                            external_result: draft
                                .external_result
                                .filter(|_| draft.outcome != TaskOutcome::Success),
                        },
                        AuditInput::new(),
                    ),
                )
                .map_err(RequestFailure::poison_without_terminal)?;
            appended.push(terminal_event.clone());
            self.synchronize_fact_store_under_gate()
                .map_err(RequestFailure::poison_without_terminal)?;
            drop(gate);
            // Workflow #522 BOOK-B4b-4a: the run has its terminal and its book is written beside it.
            self.note_run_terminal(request.request_id());
            for event in &appended {
                self.observe_pipeline_event(event)
                    .map_err(RequestFailure::poison_without_terminal)?;
            }
            // Workflow #522 BOOK-B2: what the run's book met, its warnings, after its terminal.
            if let Some(notes) = book_notes {
                self.record_book_notes(notes);
            }
            // #411 A64 (ruling C-43): the lapsed lease of the run's end fences its instance (the
            // Workflow #403 instance path); one already fenced by the sweep's expiry stays as it is.
            // Workflow #437 G1 fix round 1: the lease lapsed and its close was refused; no close
            // left the session in doubt, so the fence is a refused close's and holds no device of a
            // group of several (the close that follows, if unconfirmed, does).
            if let (Some(mut lapse), Some(fence_links)) = (lapsed, fence_links) {
                lapse.lifecycle.instance_id = Some(token.instance_id());
                lapse.lifecycle.resource_quiescence = Some(ResourceQuiescence::Unconfirmed);
                match self
                    .settle_refused_close(&lapse, Some(token.instance_id()), fence_links)
                    .map_err(RequestFailure::poison_without_terminal)?
                {
                    UnconfirmedResources::Fenced(_) => {}
                    UnconfirmedResources::Confirmed | UnconfirmedResources::Retained => {
                        return Err(RequestFailure::poison_without_terminal(lapse));
                    }
                }
            }
            if draft.outcome == TaskOutcome::Failure
                && let Some(failure) = &draft.failure
            {
                self.note_failed_task_terminal(
                    request.request_id(),
                    FailedTaskTerminal {
                        task_id: draft.task_id,
                        run_id: draft.run_id,
                        // Coordinator ruling 7 (acceptance H-L6): an unregistered relayed
                        // spelling triggers the ladder by its `raw_code`.
                        failure_code: actingcommand_contract::scheduled_failure_code_str(failure),
                    },
                )
                .map_err(RequestFailure::poison_without_terminal)?;
            }
            if let Some(busy_end) = busy_end {
                self.note_busy_task_terminal(request.request_id(), busy_end)
                    .map_err(RequestFailure::poison_without_terminal)?;
            }
            if let Some(mut failure) = projection_failure {
                failure.terminal = Some(terminal(&terminal_event));
                return Err(failure);
            }
            if let Some(mut failure) = reading_failure {
                failure.terminal = Some(terminal(&terminal_event));
                return Err(failure);
            }
            // Workflow #490 ENTRY-A (`entry_blocks.rs`): a run on the instance that succeeded (a
            // scheduled run, a client's or the Lab's, a startup package, a rung's) ends the
            // instance's entry block, before its lease ends and wakes the evaluation; fix round 3
            // (rulings 3 and 5): one that is not the Runtime's own run lets a run in there.
            if draft.outcome == TaskOutcome::Success {
                let host_run = lock(
                    &self.contained_runs,
                    HostLocation::AppendContainedTaskTerminal,
                )?
                .get(&request.request_id())
                .is_some_and(|control| control.is_host_package());
                self.note_entry_success(token.instance_id(), !host_run)
                    .map_err(RequestFailure::poison_without_terminal)?;
                // SWITCH-ALERT (0.12.147): a scheduled or a direct run that succeeded ends the
                // instance's series of failed switches; the host's own runs end none.
                if !host_run {
                    self.end_switch_failing(token.instance_id())
                        .map_err(RequestFailure::poison_without_terminal)?;
                }
            }
            Ok(terminal_event)
        })();
        result.map_err(|mut failure: RequestFailure| {
            if failure.error.lifecycle.task_timing.is_none() {
                failure.error.lifecycle.task_timing = task_timing;
            }
            failure
        })
    }

    /// The terminal checks, under the fact write gate the caller holds: the run's chain, an
    /// already committed terminal (its rejection is appended here), the capture summary and
    /// the settlement projection.
    fn check_contained_task_terminal(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        draft: &ContainedTaskTerminalDraft,
        links: &EventLinksDraft,
    ) -> Result<ContainedTaskTerminalCheck, RequestFailure> {
        // LN-5 (#422, LEAN-L §3.3): the run's chain is read from the store page by page at the
        // head; a long run's records are never one command. Incident 12-27
        // (`contracts/ledger-observer.md` §9.1): the run ended and its terminal cannot be written
        // without it, so it waits for a busy writer, as the terminal's append does under the same
        // gate.
        let chain_events = {
            let _waits = self.ledger.waive_reply_limit_on_this_thread();
            crate::recovery_read::read_through_head(
                &self.ledger,
                &EventQuery {
                    instance_id: Some(token.instance_id()),
                    correlation_id: Some(request.correlation_id()),
                    task_id: Some(*draft.task_id.transport()),
                    run_id: Some(*draft.run_id.transport()),
                    lease_id: Some(token.lease_id()),
                    ..EventQuery::default()
                },
            )
        }
        .map_err(|_| {
            RequestFailure::poison_without_terminal(ledger_error(
                HostLocation::CheckContainedTaskTerminal,
            ))
        })?;
        let terminals = chain_events
            .iter()
            .filter_map(|event| match event.payload() {
                EventPayload::Task(TaskPayload::Semantic(payload)) => match payload.fact() {
                    TaskSemanticFact::TerminalCommitted { task_result, .. } => Some(*task_result),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>();
        if let [committed_outcome] = terminals.as_slice() {
            let rejected = self
                .append_event_under_fact_gate(
                    EventSeverity::Error,
                    EventSource::Runtime,
                    OriginModule::Runtime,
                    EventActor::Runtime,
                    links.clone(),
                    TaskPayloadDraft::semantic(
                        TaskSemanticFact::TerminalRejected {
                            committed_outcome: *committed_outcome,
                            attempted_outcome: draft.outcome,
                            outcome: Outcome::new(HostCode::TerminalAlreadyCommitted)
                                .operation(HostLocation::AppendContainedTaskTerminal),
                        },
                        AuditInput::new(),
                    ),
                )
                .map_err(RequestFailure::poison_without_terminal)?;
            self.synchronize_fact_store_under_gate()
                .map_err(RequestFailure::poison_without_terminal)?;
            return Ok(ContainedTaskTerminalCheck::AlreadyCommitted(Box::new(
                rejected,
            )));
        }
        if terminals.len() > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::ContainedTaskTerminalStateInconsistent,
                    HostLocation::AppendContainedTaskTerminal,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let existing_summary_events = chain_events
            .iter()
            .filter(|event| event.event_type() == EventType::CaptureSummaryCommitted)
            .collect::<Vec<_>>();
        if existing_summary_events.len() > 1 {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::CaptureSummaryStateInconsistent,
                    HostLocation::AppendContainedTaskTerminal,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let existing_summary = existing_summary_events
            .first()
            .map(|event| {
                if event.origin().source() != EventSource::Runtime
                    || event.origin().module() != OriginModule::CapturePipeline
                    || event.origin().actor() != EventActor::Runtime
                {
                    return Err(RequestFailure::poison_without_terminal(
                        RuntimeHostError::fatal(
                            HostCode::CaptureSummaryStateConflict,
                            HostLocation::AppendContainedTaskTerminal,
                            RuntimeErrorCode::RuntimeHalted,
                        ),
                    ));
                }
                let EventPayload::Capture(CapturePayload::SummaryCommitted(payload)) =
                    event.payload()
                else {
                    return Err(RequestFailure::poison_without_terminal(
                        RuntimeHostError::fatal(
                            HostCode::CaptureSummaryStateInconsistent,
                            HostLocation::AppendContainedTaskTerminal,
                            RuntimeErrorCode::RuntimeHalted,
                        ),
                    ));
                };
                Ok(payload.summary())
            })
            .transpose()?;
        let requested_summary = draft
            .capture_summary
            .as_ref()
            .map(capture_summary_record)
            .transpose()
            .map_err(|error| {
                RequestFailure::poison_without_terminal(RuntimeHostError::relayed_fatal(
                    error.code(),
                    HostLocation::AppendContainedTaskTerminal.as_str(),
                    RuntimeErrorCode::RuntimeHalted,
                ))
            })?;
        if let (Some(existing), Some(requested)) = (existing_summary, requested_summary.as_ref())
            && existing != requested
        {
            return Err(RequestFailure::poison_without_terminal(
                RuntimeHostError::fatal(
                    HostCode::CaptureSummaryStateConflict,
                    HostLocation::AppendContainedTaskTerminal,
                    RuntimeErrorCode::RuntimeHalted,
                ),
            ));
        }
        let projection = select_scheduling_disposition(
            &chain_events,
            draft.outcome,
            draft.final_page.as_deref(),
            draft.executed_steps,
            draft.own_executed_steps,
            draft.scheduling_outcome.as_ref(),
            draft.selected_scheduling_outcome.as_deref(),
            &draft.designated_effect_caps,
        );
        Ok(ContainedTaskTerminalCheck::Open {
            summary_committed: existing_summary.is_some(),
            requested_summary,
            projection,
        })
    }

    /// Answers a terminal attempt after its run's terminal was committed, once the fact write
    /// gate is released: the appended rejection is observed and the attempt is denied.
    fn contained_task_terminal_already_committed(
        &self,
        rejected: &PersistedEvent,
    ) -> RequestFailure {
        if let Err(error) = self.observe_pipeline_event(rejected) {
            return RequestFailure::poison_without_terminal(error);
        }
        RequestFailure::request(
            RuntimeHostError::request(
                HostCode::ContainedTaskTerminalAlreadyCommitted,
                HostLocation::AppendContainedTaskTerminal,
                RuntimeErrorCode::InvalidRequest,
            ),
            RuntimeReceiptState::Denied,
            Some(terminal(rejected)),
        )
    }

    /// Workflow #335 S5b, stages 1-2 of a successful terminal that took resource readings; the
    /// caller then runs the original terminal flow (stage 3). Workflow #384 D2-S3: the run's
    /// adjustment plan, when it has one, decides which records it publishes and which records
    /// from before the run it drops. Workflow #390 POOL-1: no stage 0 any more; a reading of the
    /// key a `ledger_fact` pool observes is published like any other and resets the pool's base.
    ///
    /// - Stage 1, under the fact write gate, then released: the terminal checks. An already
    ///   committed terminal is answered as before and a refused settlement projection is left
    ///   to the original rewrite; neither publishes.
    /// - Stage 2, no lock held: first each planned drop of a record from before the run, one
    ///   `fact.invalidated` each (`HostShared::invalidate_adjusted_fact`); then each record,
    ///   its own observation through `publish_facts` (Runtime origin, system links), in
    ///   publication order: the readings with the Ordinary purpose, an adjustment write with
    ///   the `ResourceAdjustment` purpose, which refuses it when its base was replaced. A
    ///   non-fatal refusal stops there (earlier records stay published) and refuses the
    ///   readings (`contained_task_resource_reading_rejected`, detail `<id>:<fact store code>`);
    ///   a fatal one, already marked, poisons the Runtime.
    ///
    /// A refusal rewrites the draft to that failure and returns it, to be answered after the
    /// failure terminal. RUN-SCOPE (0.12.149; P5 H5): so does a breach of the run's own account
    /// met here (the publication's own index of the run's frames, readings and lists, an
    /// identifier of the run with no text, [`run_breach`]): the terminal is written failed with the
    /// breach's code, not severe, and the breach is told once (`HostShared::warn_run_breach`).
    fn publish_contained_task_resource_readings(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        links: &EventLinksDraft,
        draft: &mut ContainedTaskTerminalDraft,
        readings: ContainedTaskResourceReadings,
        trails: Option<&mut crate::resource_booking::RunTrails>,
    ) -> Result<Option<RequestFailure>, RequestFailure> {
        let instance_alias = readings.instance_alias.clone();
        match self
            .publish_resource_readings_in_order(request, token, links, draft, readings, trails)
        {
            Err(failure) if is_run_breach(&failure) => {
                self.warn_run_breach(
                    &failure.error,
                    &instance_alias,
                    request.request_id(),
                    links.clone(),
                )?;
                draft.outcome = TaskOutcome::Failure;
                draft.final_page = None;
                draft.failure = Some(failure.error.outcome());
                draft.failure_severe = false;
                draft.scheduling_outcome = None;
                draft.selected_scheduling_outcome = None;
                Ok(Some(failure))
            }
            published => published,
        }
    }

    /// [`Self::publish_contained_task_resource_readings`] before a breach of the run is taken.
    /// Workflow #522 BOOK-B2 (the coordinator's rulings of 12-20, rulings 1 and 5): every record
    /// is published as before, an adjustment's write too; with `trails` (books in use), each
    /// reading and each adjustment write published is noted for the run's book, in memory only.
    /// BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): before the first record is
    /// published, the keys the run reads whose row is in force, with the record each first record
    /// replaces (`HostShared::book_reconciliation_bases`): nothing more is read where no such row
    /// is in force, and no record is published otherwise than without it.
    fn publish_resource_readings_in_order(
        &self,
        request: &ValidatedRuntimeRequest<'_>,
        token: &LeaseToken,
        links: &EventLinksDraft,
        draft: &mut ContainedTaskTerminalDraft,
        readings: ContainedTaskResourceReadings,
        mut trails: Option<&mut crate::resource_booking::RunTrails>,
    ) -> Result<Option<RequestFailure>, RequestFailure> {
        // The records to publish: the plan's, or every reading in the order of its frame's
        // capture time (Workflow #384 D2-S2).
        let publications = match &readings.adjustments {
            Some(plan) => plan.publications.clone(),
            None => {
                let mut frames = (0..readings.frames.len()).collect::<Vec<_>>();
                frames.sort_by_key(|frame| readings.frames[*frame].captured_at);
                frames
                    .into_iter()
                    .flat_map(|frame| {
                        (0..readings.frames[frame].readings.len())
                            .map(move |reading| PlannedPublication::Reading { frame, reading })
                    })
                    .collect()
            }
        };
        let gate = lock(
            &self.fact_write_gate,
            HostLocation::AppendContainedTaskTerminal,
        )
        .map_err(RequestFailure::poison_without_terminal)?;
        match self.check_contained_task_terminal(request, token, draft, links)? {
            ContainedTaskTerminalCheck::AlreadyCommitted(rejected) => {
                drop(gate);
                return Err(self.contained_task_terminal_already_committed(&rejected));
            }
            ContainedTaskTerminalCheck::Open {
                projection: Ok(_), ..
            } => {}
            ContainedTaskTerminalCheck::Open {
                projection: Err(failure),
                ..
            } => {
                return if failure.error.code().starts_with("contained_task_outcome_") {
                    Ok(None)
                } else {
                    Err(failure)
                };
            }
        }
        drop(gate);
        let run_text = resource_reading_identifier_text(draft.run_id.transport())?;
        // Every record must fit a fact record before any is published: each reading's record,
        // and each adjustment write's value and lifetime (its snapshot names its base, which a
        // run record before it receives only when published).
        let mut reading_records = Vec::with_capacity(publications.len());
        for publication in &publications {
            match publication {
                PlannedPublication::Reading { frame, reading } => {
                    let (Some(joined), Some(value)) = (
                        readings.frames.get(*frame),
                        readings
                            .frames
                            .get(*frame)
                            .and_then(|joined| joined.readings.get(*reading)),
                    ) else {
                        return Err(resource_reading_breach(
                            HostCode::ContainedTaskResourceReadingFrameMissing,
                        ));
                    };
                    let frame_text = resource_reading_identifier_text(joined.frame_id.transport())?;
                    let Some(record) = resource_reading_fact_record(
                        &readings,
                        value,
                        reading_unix_ms(joined.captured_at)?,
                        &run_text,
                        &frame_text,
                    ) else {
                        return Ok(Some(refuse_resource_reading(
                            draft,
                            &value.declaration.id,
                            HostCode::FactObservationInvalid.as_str(),
                        )));
                    };
                    reading_records.push(Some((value.declaration.id.as_str(), record)));
                }
                PlannedPublication::Adjustment(adjustment) => {
                    if resource_adjustment_fact_record(&readings, adjustment, "", "", "").is_none()
                    {
                        return Ok(Some(refuse_resource_reading(
                            draft,
                            &adjustment.adjustment_id,
                            HostCode::FactObservationInvalid.as_str(),
                        )));
                    }
                    reading_records.push(None);
                }
            }
        }
        // Workflow #428 S168-4 (`contracts/resource-readings.md`, "List readings", "Publication"):
        // each list read whole is one record, which must fit a fact record (and its observation
        // the observation bound) before anything is published.
        let mut list_records = Vec::with_capacity(readings.lists.len());
        for joined in &readings.lists {
            let operation_id = joined.declaration.operation_id.as_str();
            let frame_text = resource_reading_identifier_text(joined.frame_id.transport())?;
            let observed_at_unix_ms = reading_unix_ms(joined.captured_at)?;
            let record = list_reading_fact_record(
                ListRecordWriter::of(&readings),
                joined,
                observed_at_unix_ms,
                &run_text,
                &frame_text,
            )
            .filter(|record| {
                actingcommand_contract::FactObservation {
                    records: vec![record.clone()],
                }
                .validate()
                .is_ok()
            });
            let Some(record) = record else {
                return Ok(Some(refuse_resource_reading(
                    draft,
                    operation_id,
                    HostCode::FactObservationInvalid.as_str(),
                )));
            };
            // Workflow #482 K1-L (`contracts/resource-readings.md`, "How many were passed over"):
            // a list whose reading declares `passed_over_fact_key` carries the count of positions
            // it passed over beside it, a record that must fit as the list's does.
            let count = joined
                .declaration
                .passed_over_fact_key
                .as_deref()
                .map(|key| {
                    list_passed_over_fact_record(
                        &record,
                        &joined.declaration,
                        key,
                        &run_text,
                        &frame_text,
                    )
                    .filter(|count| {
                        actingcommand_contract::FactObservation {
                            records: vec![count.clone()],
                        }
                        .validate()
                        .is_ok()
                    })
                });
            // `None`: no count is declared; `Some(None)`: one the fact record cannot hold.
            let count = match count {
                None => None,
                Some(Some(count)) => Some(count),
                Some(None) => {
                    return Ok(Some(refuse_resource_reading(
                        draft,
                        operation_id,
                        HostCode::FactObservationInvalid.as_str(),
                    )));
                }
            };
            list_records.push(Some((operation_id, observed_at_unix_ms, record, count)));
        }
        // The publication order: the planned records in their order, each list after every
        // record observed no later than the frame its end check passed on (so after the readings
        // of the same frame), the lists among themselves in the order of those frames.
        let mut planned_times = Vec::with_capacity(publications.len());
        for publication in &publications {
            planned_times.push(match publication {
                PlannedPublication::Reading { frame, .. } => {
                    let joined = readings.frames.get(*frame).ok_or_else(|| {
                        resource_reading_breach(HostCode::ContainedTaskResourceReadingFrameMissing)
                    })?;
                    reading_unix_ms(joined.captured_at)?
                }
                PlannedPublication::Adjustment(adjustment) => adjustment.observed_at_unix_ms,
            });
        }
        let mut lists = (0..list_records.len()).collect::<Vec<_>>();
        lists.sort_by_key(|list| {
            list_records[*list]
                .as_ref()
                .map_or(0, |(_, observed_at_unix_ms, _, _)| *observed_at_unix_ms)
        });
        let list_time = |list: usize| {
            list_records[list]
                .as_ref()
                .map_or(0, |(_, observed_at_unix_ms, _, _)| *observed_at_unix_ms)
        };
        let mut order = Vec::with_capacity(publications.len() + lists.len());
        let mut pending_lists = lists.into_iter().peekable();
        for (position, time) in planned_times.iter().enumerate() {
            while let Some(list) = pending_lists.next_if(|list| list_time(*list) < *time) {
                order.push(PublicationStep::List(list));
            }
            order.push(PublicationStep::Planned(position));
        }
        order.extend(pending_lists.map(PublicationStep::List));
        let fact_scope = FactScope::Instance {
            instance_id: readings.instance_alias.clone(),
        };
        // Workflow #384 D2-S3 (D2 model §3.6): the records from before the run that a confirmed
        // change, read by nothing, made stale.
        for invalidation in readings
            .adjustments
            .iter()
            .flat_map(|plan| &plan.invalidations)
        {
            match self.invalidate_adjusted_fact(
                &fact_scope,
                &invalidation.fact_key,
                invalidation.base_sequence,
                invalidation.step_sequence,
            ) {
                Ok(()) => {}
                Err(error) if error.is_fatal() => {
                    return Err(RequestFailure::poison_without_terminal(error));
                }
                Err(error) => {
                    return Ok(Some(refuse_stored_resource_reading(
                        draft,
                        &invalidation.adjustment_id,
                        &error,
                    )));
                }
            }
        }
        // Workflow #522 BOOK-B3 (the coordinator's rulings of 12-20 on B3, ruling 20): with
        // `trails`, the keys this run reads whose row is in force, each with the record its first
        // record replaces, read once before the first record is published.
        if let Some(trails) = trails.as_deref_mut() {
            let read_keys = publications
                .iter()
                .filter_map(|publication| match publication {
                    PlannedPublication::Reading { frame, reading } => readings
                        .frames
                        .get(*frame)
                        .and_then(|joined| joined.readings.get(*reading))
                        .map(|value| value.fact_key.clone()),
                    PlannedPublication::Adjustment(_) => None,
                })
                .collect::<BTreeSet<_>>();
            trails.in_force = self.book_reconciliation_bases(&readings.instance_alias, &read_keys);
        }
        // Workflow #384 D2-S2 (model §3.5): each reading is observed when its frame was captured;
        // D2-S3: an adjustment write when its operation was confirmed, adjusting the record it
        // names, which must still be the key's record.
        // Workflow #428 S168-4: a list is its own single-record observation, the prefix's one
        // entry (`FactPublicationPurpose::ListReading`); a refusal stops publishing as a
        // reading's does.
        let mut published: Vec<Option<(u64, EventId)>> = Vec::with_capacity(publications.len());
        for step in order {
            let position = match step {
                PublicationStep::Planned(position) => position,
                PublicationStep::List(list) => {
                    let Some((operation_id, _, record, count)) = list_records[list].take() else {
                        return Err(resource_reading_breach(
                            HostCode::ContainedTaskResourceReadingFrameMissing,
                        ));
                    };
                    // Workflow #482 K1-L (`contracts/resource-readings.md`, "How many were passed
                    // over"): the count goes just before its list, its own observation of the
                    // Runtime's ordinary kind, so a refused count publishes no list; a refusal
                    // fails the run as the list's own would.
                    if let Some(count) = count {
                        match self.publish_facts(
                            actingcommand_contract::FactObservation {
                                records: vec![count],
                            },
                            None,
                            FactPublicationPurpose::Ordinary,
                        ) {
                            Ok(_) => {}
                            Err(error) if error.is_fatal() => {
                                return Err(RequestFailure::poison_without_terminal(error));
                            }
                            Err(error) => {
                                return Ok(Some(refuse_stored_resource_reading(
                                    draft,
                                    operation_id,
                                    &error,
                                )));
                            }
                        }
                    }
                    // #455 RR3e ruling 2 (register §1.560): a scheduled run notes its task as the
                    // list's reader for this record before it is published; fix round 1 (ruling
                    // 5): a refused publication puts back the note the list had.
                    match self
                        .publish_run_list_reading(*draft.run_id.transport(), record)
                        .map_err(RequestFailure::poison_without_terminal)?
                    {
                        Ok(()) => {}
                        Err(error) if error.is_fatal() => {
                            return Err(RequestFailure::poison_without_terminal(error));
                        }
                        Err(error) => {
                            return Ok(Some(refuse_stored_resource_reading(
                                draft,
                                operation_id,
                                &error,
                            )));
                        }
                    }
                    continue;
                }
            };
            let (Some(publication), Some(reading_record)) = (
                publications.get(position),
                reading_records.get_mut(position).map(Option::take),
            ) else {
                return Err(resource_reading_breach(
                    HostCode::ContainedTaskResourceReadingFrameMissing,
                ));
            };
            // Workflow #522 BOOK-B2: with `trails`, what the record's key's trail notes of it once
            // the store took it.
            let (id, record, purpose, note) = match (publication, reading_record) {
                (_, Some((id, record))) => {
                    let note = trails
                        .is_some()
                        .then(|| crate::resource_booking::TrailNote::reading(&record));
                    (id, Some(record), FactPublicationPurpose::Ordinary, note)
                }
                (PlannedPublication::Adjustment(adjustment), None) => {
                    let Some(frame_id) = readings.confirmation_frames.get(adjustment.confirmation)
                    else {
                        return Err(resource_reading_breach(
                            HostCode::ContainedTaskResourceReadingFrameMissing,
                        ));
                    };
                    let base = match adjustment.base {
                        PlannedBase::PreRun { sequence, event_id } => Some((sequence, event_id)),
                        PlannedBase::Run(position) => published.get(position).copied().flatten(),
                    };
                    let Some((base_sequence, base_event)) = base else {
                        return Ok(Some(refuse_resource_reading(
                            draft,
                            &adjustment.adjustment_id,
                            HostCode::FactObservationVersionConflict.as_str(),
                        )));
                    };
                    let frame_text = resource_reading_identifier_text(frame_id.transport())?;
                    let base_text = resource_reading_identifier_text(&base_event)?;
                    // Rulings 1 and 5: the write goes to the key as before, and its change, the
                    // amount the screen showed, is noted for the key's row in force beside it.
                    let note =
                        trails
                            .is_some()
                            .then(|| crate::resource_booking::TrailNote::Adjustment {
                                fact_key: adjustment.fact_key.clone(),
                                pre_run: matches!(adjustment.base, PlannedBase::PreRun { .. })
                                    .then(|| base_text.clone()),
                                change: crate::resource_booking::BookChange {
                                    at_unix_ms: adjustment.observed_at_unix_ms,
                                    direction: adjustment.direction,
                                    amount: adjustment.amount,
                                },
                            });
                    (
                        adjustment.adjustment_id.as_str(),
                        resource_adjustment_fact_record(
                            &readings,
                            adjustment,
                            &run_text,
                            &frame_text,
                            &base_text,
                        ),
                        FactPublicationPurpose::ResourceAdjustment { base_sequence },
                        note,
                    )
                }
                (PlannedPublication::Reading { .. }, None) => {
                    return Err(resource_reading_breach(
                        HostCode::ContainedTaskResourceReadingFrameMissing,
                    ));
                }
            };
            let Some(record) = record else {
                return Ok(Some(refuse_resource_reading(
                    draft,
                    id,
                    HostCode::FactObservationInvalid.as_str(),
                )));
            };
            match self.publish_facts(
                actingcommand_contract::FactObservation {
                    records: vec![record],
                },
                None,
                purpose,
            ) {
                Ok(fact) => {
                    if let (Some(trails), Some(note)) = (trails.as_deref_mut(), note) {
                        // An event with no text rests on nothing the book knows: the key's row
                        // stops at the run's end.
                        note.note(
                            trails,
                            super::resource_book::book_identifier_text(&fact.event_id)
                                .unwrap_or_default(),
                        );
                    }
                    published.push(Some((fact.sequence, fact.event_id)));
                }
                Err(error) if error.is_fatal() => {
                    return Err(RequestFailure::poison_without_terminal(error));
                }
                Err(error) => {
                    return Ok(Some(refuse_stored_resource_reading(draft, id, &error)));
                }
            }
        }
        Ok(None)
    }

    /// #455 RR3e ruling 2 (register §1.560; `contracts/scheduling/README.md`, "The list's
    /// reader"): before the run `run_id` publishes the list `record`, a scheduled run (one whose
    /// settlement is still to come, [`Self::entry_settling_dispatch`]) notes its dispatch's task, in
    /// memory, as the list's reader while the list's record in force is this one. A run that is no
    /// scheduled run (a client's or the Lab's) notes nothing, so a list it publishes has no reader.
    /// Fix round 1 (ruling 5): what the note replaced, `None` when nothing was noted.
    fn note_scheduled_list_reader(
        &self,
        run_id: RunId,
        record: &FactRecord,
    ) -> RuntimeHostResult<Option<crate::policy_host::ListReaderNote>> {
        let Some(decision_id) = self.entry_settling_dispatch(run_id)? else {
            return Ok(None);
        };
        let FactScope::Instance { instance_id } = &record.scope else {
            return Ok(None);
        };
        Ok(
            lock(self.policy()?, HostLocation::AppendContainedTaskTerminal)?.note_list_reader(
                &decision_id,
                instance_id,
                &record.key,
                &record.source_snapshot_id,
            ),
        )
    }

    /// #455 RR3e ruling 2 and fix round 1 (register §1.560, ruling 5): the run `run_id` publishes
    /// the list `record` it read, with the list reading's purpose. A scheduled run notes its task as
    /// the list's reader before ([`Self::note_scheduled_list_reader`]); a publication the store
    /// refuses puts back the note the list had before it, so the record still in force keeps its
    /// reader. A fatal refusal halts the Runtime and is answered as before. The outer result fails
    /// only when the note cannot be made or put back; the inner one is the publication's.
    pub(super) fn publish_run_list_reading(
        &self,
        run_id: RunId,
        record: FactRecord,
    ) -> RuntimeHostResult<RuntimeHostResult<()>> {
        let noted = self.note_scheduled_list_reader(run_id, &record)?;
        let published = self
            .publish_facts(
                actingcommand_contract::FactObservation {
                    records: vec![record],
                },
                None,
                FactPublicationPurpose::ListReading,
            )
            .map(|_| ());
        if let (Err(error), Some(note)) = (&published, noted)
            && !error.is_fatal()
        {
            lock(self.policy()?, HostLocation::AppendContainedTaskTerminal)?
                .restore_list_reader(note);
        }
        Ok(published)
    }
}

/// #407 PERF-READ, test only: a run tracked as running whose preparation measured its main
/// package at `bytes`, as a running run's control is, so the performance status counts it; and
/// its end.
#[cfg(test)]
impl HostShared {
    pub(super) fn track_running_package_for_test(
        &self,
        request_id: RequestId,
        instance_id: InstanceId,
        bytes: u64,
    ) -> RuntimeHostResult<()> {
        let control = Arc::new(ContainedRunControl::new(request_id, instance_id, false));
        control.note_package_load(PackageLoad {
            elapsed_ms: 1,
            bytes,
            content_hash: None,
        });
        lock(&self.contained_runs, HostLocation::ReadActiveContainedRuns)?
            .insert(request_id, control);
        Ok(())
    }

    pub(super) fn untrack_running_package_for_test(
        &self,
        request_id: RequestId,
    ) -> RuntimeHostResult<()> {
        lock(&self.contained_runs, HostLocation::ReadActiveContainedRuns)?.remove(&request_id);
        Ok(())
    }
}

/// #455 RR3e, test only (register §1.560): a scheduled run whose settlement is still to come
/// publishes a list as its run's end publishes one it read.
#[cfg(test)]
impl RuntimeHost {
    /// The scheduled run of `context` publishes the list `record`: it is registered as a run whose
    /// settlement is to come, as the scheduled path registers it when it starts
    /// (`register_scheduled_resolution`), and the record is published by the call the run's end
    /// makes ([`HostShared::publish_run_list_reading`]: its task noted as the list's reader for the
    /// record, the record published with the list reading's purpose, and, fix round 1, the note put
    /// back when the publication is refused); the publication's own refusal is answered.
    pub(crate) fn publish_scheduled_list_reading_for_test(
        &self,
        context: &PolicyRunContext,
        record: FactRecord,
    ) -> RuntimeHostResult<()> {
        let shared = self.shared_ref(HostLocation::AppendContainedTaskTerminal)?;
        shared.entry_settlement_pending(
            context.run_id(),
            context.decision_id(),
            context.lease_token().instance_id(),
        )?;
        shared.publish_run_list_reading(context.run_id(), record)?
    }
}

/// Workflow #457, test only: the fix turned off and on again.
#[cfg(test)]
impl RuntimeHost {
    /// While `off`, a direct run that returns from its terminal step with a failure keeps its
    /// lease until its client's connection closes or the lease expires, as before the fix; `false`
    /// gives it back before the answer again (`HostShared::execute_contained_task_with_lease`).
    pub(crate) fn direct_run_terminal_release_off_for_test(
        &self,
        off: bool,
    ) -> RuntimeHostResult<()> {
        let location =
            crate::codes::test_spellings::TestLocation::DirectRunTerminalReleaseOffForTest;
        self.shared_ref(location)?
            .direct_run_terminal_release_off_for_test
            .store(off, Ordering::Release);
        Ok(())
    }

    /// Workflow #513 B1-3a (the coordinator's ruling 86): a contained run of `instance_id`
    /// registered as in flight while `held`, as a direct run is from its admission to its end
    /// (nothing of it runs), and taken out again.
    pub(crate) fn hold_contained_run_for_test(
        &self,
        instance_id: InstanceId,
        held: bool,
    ) -> RuntimeHostResult<()> {
        let at = HostLocation::BeginContainedRun;
        let shared = self.shared_ref(at)?;
        let mut active = lock(&shared.contained_runs, at)?;
        if held {
            let request_id = *shared
                .events
                .issuer()
                .mint_request_id()
                .map_err(|_| runtime_identifier_error())?
                .transport();
            active.insert(
                request_id,
                Arc::new(ContainedRunControl::new(request_id, instance_id, false)),
            );
        } else {
            active.retain(|_, control| control.instance_id != instance_id);
        }
        Ok(())
    }
}
